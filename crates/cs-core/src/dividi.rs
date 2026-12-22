//! Dividing a document into children (6 dicembre 2026): «Dividi…» in the object menu. Every
//! piece of the text between two breaks (a heading of one level, or the scene break) becomes
//! a child with a copy of that text; the parent keeps its text, with one range-deletion
//! proposal per child, to accept after comparing. The rules of the split are
//! [`cs_model::split_body`].

use cs_model::{plain_text, split_body, Block, Marker, Split, Uuid};
use serde::Serialize;

use crate::{Actor, Core, CoreError, NewObject, NewProposal, ProposalKind, Result};

/// What «Dividi…» would do, for the dialog.
#[derive(Debug, Clone, Serialize)]
pub struct SplitPreview {
    /// The breaks present in the text (`Marker::as_str`) with how many there are.
    pub marcatori: Vec<(String, usize)>,
    /// The chosen break (the given one, or the default).
    pub marcatore: Option<String>,
    /// The blocks before the first break, which stay in the parent.
    pub prima: usize,
    /// The pieces: title (already «Scena N» for scenes) and words.
    pub pezzi: Vec<(String, usize)>,
    /// The types proposed for the children (key, label), the default first.
    pub tipi: Vec<(String, String)>,
}

/// What «Dividi…» did.
#[derive(Debug, Clone, Serialize)]
pub struct SplitOutcome {
    /// The children created, in the order of the text.
    pub figli: Vec<Uuid>,
    /// The range-deletion proposals in the parent, one per child.
    pub proposte: Vec<Uuid>,
}

impl Core {
    /// The preview of a split of `id` at `marker` (`None`: the highest heading level present,
    /// otherwise the scene break). Nothing is written.
    pub fn split_preview(&self, actor: &Actor, space: Uuid, id: Uuid, marker: Option<Marker>) -> Result<SplitPreview> {
        let doc = self.get_object(actor, space, id)?.object;
        let body = doc.body.unwrap_or_default();
        let found = Marker::found(&body);
        let schema = self.schema_for(space);
        let tipi = self.child_types(space, &doc.type_key).into_iter().map(|k| (schema.type_label(&k).to_owned(), k)).map(|(l, k)| (k, l)).collect();
        let marker = marker.or_else(|| found.first().map(|(m, _)| *m));
        let split = marker.and_then(|m| split_body(&body, m));
        let pezzi = split
            .as_ref()
            .map(|s| titles(s).into_iter().zip(&s.pieces).map(|(t, p)| (t, words(&p.blocks))).collect())
            .unwrap_or_default();
        Ok(SplitPreview {
            marcatori: found.iter().map(|(m, n)| (m.as_str(), *n)).collect(),
            marcatore: marker.map(|m| m.as_str()),
            prima: split.as_ref().map_or(body.len(), |s| s.before.len()),
            pezzi,
            tipi,
        })
    }

    /// Divides `id` at `marker` into children of type `type_key`, with range-deletion
    /// proposals in the parent. All or nothing: on an error the children already created go
    /// to the trash.
    pub fn split_object(&self, actor: &Actor, space: Uuid, id: Uuid, marker: Marker, type_key: &str) -> Result<SplitOutcome> {
        self.authorize_text(actor, space, id)?;
        let schema = self.schema_for(space);
        if !schema.type_def(type_key).is_some_and(|t| t.body && !t.hidden) {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-tipo-figli-non-valido", tipo = type_key)));
        }
        let title_field = schema.title_field(type_key).to_owned();
        let body = self.get_object(actor, space, id)?.object.body.unwrap_or_default();
        let split = split_body(&body, marker).ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-nessuno-stacco")))?;
        let titoli = titles(&split);
        let mut figli = Vec::new();
        let result = (|| {
            for (title, piece) in titoli.iter().cloned().zip(&split.pieces) {
                let req = NewObject {
                    type_key: type_key.to_owned(),
                    parent: Some(id),
                    position: None,
                    fields: [(title_field.clone(), serde_json::Value::String(title))].into(),
                    body: Some(piece.blocks.iter().map(crate::unione::fresh_copy).collect()),
                    has_body: true,
                };
                figli.push(self.create_object(actor, space, req)?.object.id);
            }
            let proposals = split
                .pieces
                .iter()
                .zip(&figli)
                .zip(&titoli)
                .map(|((p, f), titolo)| {
                    // L'istantanea: i blocchi come i figli li hanno copiati. Se il testo cambia nel
                    // frattempo, accettare chiede conferma; se non è più di seguito, `suggest`
                    // rifiuta tutte le proposte e i figli vanno nel cestino.
                    let range: Vec<Block> = std::iter::once(&p.marker).chain(&p.blocks).cloned().collect();
                    NewProposal {
                        azione: ProposalKind::Eliminazione,
                        blocchi: range.iter().map(|b| b.id).collect(),
                        copiati_in: Some(*f),
                        prime: range,
                        etichetta: Some(titolo.clone()),
                        ..Default::default()
                    }
                })
                .collect();
            self.suggest(actor, space, id, proposals)
        })();
        match result {
            Ok(proposte) => Ok(SplitOutcome { figli, proposte }),
            Err(e) => {
                // O tutto o niente: i figli già creati vanno nel cestino.
                let mut rimasti = 0;
                for f in &figli {
                    if let Err(e2) = self.trash_object(actor, space, *f) {
                        tracing::warn!(%space, figlio = %f, "divisione non riuscita, il figlio non va nel cestino: {e2}");
                        rimasti += 1;
                    }
                }
                // Se nemmeno il cestino riesce (lo spazio non si può più scrivere), lo si dice:
                // nell'albero restano dei figli da eliminare a mano.
                if rimasti > 0 {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-divisione-figli-rimasti", errore = e.to_string(), n = rimasti)));
                }
                Err(e)
            }
        }
    }

    /// The types proposed for the children of a `parent_type`: those the schema provides for
    /// it that have a text; without any, all the creatable types with a text.
    fn child_types(&self, space: Uuid, parent_type: &str) -> Vec<String> {
        let schema = self.schema_for(space);
        let with_body = |k: &&str| schema.type_def(k).is_some_and(|t| t.body && !t.hidden);
        let mut out: Vec<String> = schema.children_of(parent_type).into_iter().filter(with_body).map(str::to_owned).collect();
        if out.is_empty() {
            out = schema.creatable().map(|t| t.key.as_str()).filter(with_body).map(str::to_owned).collect();
        }
        out
    }
}

/// The titles of the pieces: the heading's text, or «Scena N» for scene breaks (and for an
/// empty heading).
fn titles(s: &Split) -> Vec<String> {
    s.pieces
        .iter()
        .enumerate()
        .map(|(i, p)| match &p.title {
            Some(t) if !t.is_empty() => t.clone(),
            _ => cs_i18n::tr!("core-scena-n", n = i + 1),
        })
        .collect()
}

/// The words in some blocks.
fn words(blocks: &[Block]) -> usize {
    let mut n = 0;
    for b in blocks {
        b.walk(&mut |_, c| n += plain_text(c.unwrap_or_default()).split_whitespace().count());
    }
    n
}
