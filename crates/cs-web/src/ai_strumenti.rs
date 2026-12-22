//! The AI tools executed by the server, always with the permissions of the one using the AI:
//! - reading (phase 11.2): `leggi`, `albero`, `cerca`, `collegati`, `schema`, within the
//!   scope the user allows in the message ([`AmbitoLettura`]);
//! - writing (phase 11.3): `commenta`, `proponi_modifica`, `proponi_campo` and
//!   `proponi_oggetto` become real comments and suggestions, together with the model and the
//!   dialogue they come from.
//!
//! See `cs_ai::strumenti`.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use cs_ai::codec::{self, leggi_oggetto, Intestazione, Registro, VoceRegistro};
use cs_ai::esecuzione::Contesto;
use cs_ai::strumenti::{
    argomenti, ArgCampo, ArgCommenta, ArgEtichetta, ArgLettura, ArgOggetto, ArgProponi, ALBERO, CERCA, COLLEGATI, COMMENTA, ETICHETTA,
    LEGGI, LEGGONO,
    PROPONI_CAMPO, PROPONI_MODIFICA, PROPONI_OGGETTO, SCHEMA, SCRIVONO,
};
use cs_ai::{AmbitoLettura, Azioni, Contributo, Esecutore, Etichetta, Record, RisultatoStrumento};
use cs_core::{Actor, Core, NewComment, NewProposal, ProposalKind, ViaAi};
use cs_model::{plain_text, Block, BlockKind, Segment};
use serde_json::Value;
use uuid::Uuid;

/// The executor of the AI tools: holds the core, the actor and the current scope, so every
/// tool runs with the permissions of the one using the AI.
pub(crate) struct EsecutoreAi {
    /// The core service the tools read and write through.
    pub core: Arc<Core>,
    /// Who is using the AI.
    pub actor: Actor,
    /// The current space.
    pub space: Uuid,
    /// The short ids read from the model (also filled during the reply, with `leggi` and the
    /// listings).
    pub registro: Mutex<Registro>,
    /// Which actions the user allowed in this message.
    pub azioni: Azioni,
    /// For the «collegati» and «genitore» scopes: the documents that can be read.
    pub vicini: HashSet<Uuid>,
    /// «Apply now» (quick actions): the proposals are accepted as soon as they are made, if
    /// the one using the AI can change the text; otherwise they stay as proposals.
    pub applica: bool,
    /// How the tool was called (model and dialogue), recorded on the created items.
    pub via: ViaAi,
    /// To save in the dialogue the comments and suggestions created.
    pub ctx: Contesto,
    /// The consents to use the AI in the encrypted spaces.
    pub archivio: Arc<cs_ai::Archivio>,
}

/// A tool result reporting an error, with the message as summary.
///
/// Builds a [`RisultatoStrumento`] with `errore: true`, a "Errore: …" content and the
/// message as the summary shown in the dialogue, so both the model and the user see the failure.
fn errore(msg: impl Into<String>) -> RisultatoStrumento {
    let m = msg.into();
    RisultatoStrumento { contenuto: format!("Errore: {m}"), errore: true, riassunto: m }
}

/// The character range of the quoted words in the block, when they occur exactly once.
///
/// Returns `(start, end)` as character offsets in the plain text of the block; `None` when
/// the block has references (which skew the offsets), the citation is empty or appears more
/// than once, or the block is not a paragraph or heading.
fn intervallo(b: &Block, citazione: &str) -> Option<(i64, i64)> {
    let content = match &b.kind {
        BlockKind::Paragraph { content } | BlockKind::Heading { content, .. } => content,
        _ => return None,
    };
    // Con riferimenti nel blocco i conteggi del testo non corrispondono: niente intervallo.
    if content.iter().any(|s| !matches!(s, Segment::Text(_))) {
        return None;
    }
    let testo = plain_text(content);
    let c = citazione.trim();
    if c.is_empty() || testo.matches(c).count() != 1 {
        return None;
    }
    let start = testo.find(c)?;
    let da = testo[..start].chars().count() as i64;
    Some((da, da + c.chars().count() as i64))
}

/// The categories and the most used tags, for the prompt when the AI may assign them.
///
/// Returns the category paths (from `cs_core::visible_categories` via the UI paths) and up
/// to 60 of the most used tags, formatted as a prompt fragment for the `etichetta` tool.
pub(crate) fn etichette_per_ai(core: &Core, actor: &Actor) -> String {
    let mut s = String::from("\n\nCategorie disponibili (per `etichetta`, con il percorso):");
    for (_, p, _) in core.visible_categories(actor).map(|c| crate::ui::category_paths(&c)).unwrap_or_default() {
        s.push_str(&format!("\n- {p}"));
    }
    let tags: Vec<String> = core.tags(actor).unwrap_or_default().into_iter().take(60).map(|t| t.tag).collect();
    if !tags.is_empty() {
        s.push_str(&format!("\n\nTag già usati: {}.", tags.join(", ")));
    }
    s
}

/// A field value as a line for the model.
///
/// A string is passed as is, an array is joined with ", " (recursively), any other value is
/// rendered with its JSON serialization.
pub(crate) fn valore_testo(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(valore_testo).collect::<Vec<_>>().join(", "),
        v => v.to_string(),
    }
}

/// The space types for the prompt, when the AI can propose: key, name and fields.
///
/// Lists the creatable types (hidden, deprecated and the comment type excluded), each with
/// its label and the field keys (the title field marked) and whether it has a body text, as
/// a prompt fragment for `proponi_oggetto` and `proponi_campo`.
pub(crate) fn tipi_per_ai(schema: &cs_core::Schema) -> String {
    let mut s = String::from("\n\nTipi di elementi dello spazio (per `proponi_oggetto` e `proponi_campo`):");
    for t in schema.types().iter().filter(|t| !t.hidden && !t.deprecated && t.key != cs_model::COMMENT_TYPE) {
        let campi: Vec<String> = t.fields.iter().map(|f| if f.key == t.title_field { format!("{} (titolo)", f.key) } else { f.key.clone() }).collect();
        s.push_str(&format!("\n- {} («{}»): campi {}{}", t.key, t.label, campi.join(", "), if t.body { "; ha un testo" } else { "" }));
    }
    s
}

/// The header lines of an object for the model: type, title and filled-in fields, by key.
///
/// Fills the [`Intestazione`] with the type label, the title and
/// the non-empty fields of the schema (the title field excluded, empty values and nulls
/// skipped).
pub(crate) fn intestazione(core: &Core, space: Uuid, o: &cs_model::Object) -> Intestazione {
    let schema = core.schema_for(space);
    let td = schema.type_def(&o.type_key);
    let campi = o
        .fields
        .iter()
        .filter(|(k, _)| td.is_some_and(|t| t.field(k).is_some() && **k != t.title_field))
        .filter(|(_, val)| !val.is_null() && val.as_str() != Some(""))
        .map(|(k, val)| (k.clone(), valore_testo(val)))
        .collect();
    Intestazione { tipo: schema.type_label(&o.type_key).to_string(), titolo: o.title(), campi }
}

/// A link of a document: the other document and how it is linked.
pub(crate) struct Collegamento {
    /// The id of the other document.
    pub id: Uuid,
    /// Its title.
    pub titolo: String,
    /// How the link goes (relation name or a text mention).
    pub come: String,
}

/// The documents linked to an object (relations and text references, both ways), in the same
/// space and readable by the user.
///
/// Collects the outbound relations with a readable destination, the text references of the
/// object, the inbound relations and the mentions of the object in other texts; deduplicates
/// (id + "come") and returns the [`Collegamento`] list.
pub(crate) fn collegamenti(core: &Core, actor: &Actor, space: Uuid, id: Uuid) -> cs_core::Result<Vec<Collegamento>> {
    let mut out: Vec<Collegamento> = Vec::new();
    let mut add = |id: Uuid, titolo: String, come: String| {
        if !out.iter().any(|c| c.id == id && c.come == come) {
            out.push(Collegamento { id, titolo, come });
        }
    };
    for r in core.outgoing(actor, space, id)? {
        if let Some(t) = r.dst_title {
            if core.get_object(actor, space, r.dst).is_ok() {
                add(r.dst, t, format!("relazione «{}»", r.rel));
            }
        }
    }
    let o = core.get_object(actor, space, id)?.object;
    for r in o.refs() {
        if let Ok(x) = core.resolve(actor, space, r.target) {
            if x.object != id {
                add(x.object, x.title, "citato nel testo".into());
            }
        }
    }
    let b = core.backlinks(actor, space, id)?;
    for r in b.relations {
        add(r.src, r.src_title, format!("lo indica nella relazione «{}»", r.rel));
    }
    for m in b.mentions {
        if m.src_object != id {
            add(m.src_object, m.src_title, "lo cita nel testo".into());
        }
    }
    Ok(out)
}

/// The documents readable with the «collegati» or «genitore» scope: those of the message,
/// their linked ones and, with «genitore», those with the same parent and their children.
///
/// Always starts from the anchors themselves; with `Collegati` or higher adds the linked
/// documents of each anchor, and with `Genitore` also the siblings (same parent) and their
/// children. Failures to read are silently ignored.
pub(crate) fn vicini(core: &Core, actor: &Actor, space: Uuid, ancore: &[Uuid], ambito: AmbitoLettura) -> HashSet<Uuid> {
    let mut v: HashSet<Uuid> = ancore.iter().copied().collect();
    if ambito < AmbitoLettura::Collegati {
        return v;
    }
    for a in ancore {
        if let Ok(c) = collegamenti(core, actor, space, *a) {
            v.extend(c.into_iter().map(|c| c.id));
        }
        if ambito >= AmbitoLettura::Genitore {
            let genitore = core.parent_of(actor, space, *a).ok().flatten();
            for p in [genitore, Some(*a)] {
                if p.is_none() && genitore.is_some() {
                    continue;
                }
                if let Ok(figli) = core.tree(actor, space, p) {
                    v.extend(figli.into_iter().map(|n| n.info.id));
                }
            }
        }
    }
    v
}

impl EsecutoreAi {
    /// The short-id registry, mutex-guarded.
    ///
    /// Locks the shared [`Registro`], taking the guard out of the poisoned state if a panic
    /// ever happened while it was held.
    fn reg(&self) -> MutexGuard<'_, Registro> {
        self.registro.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Saves the new registry entries into the dialogue (the ids stay valid in later messages).
    ///
    /// Writes a `Registro` record via the dialogue context; a failing save is only logged
    /// (the tool keeps working).
    fn salva_voci(&self, voci: Vec<VoceRegistro>) {
        if voci.is_empty() {
            return;
        }
        if let Err(e) = self.ctx.salva(Record::Registro { voci }) {
            tracing::warn!("id letti dall'AI non salvati nel dialogo: {e}");
        }
    }

    /// The space and id of a read object, when the scope allows reading it.
    ///
    /// Resolves a short id from the registry (trimming brackets), defaults the space to the
    /// current one and refuses with a [`RisultatoStrumento`] error when the object is unknown
    /// or outside the allowed scope.
    fn leggibile(&self, breve: &str) -> Result<(Uuid, Uuid), RisultatoStrumento> {
        let breve = breve.trim().trim_matches(['[', ']']);
        let (id, spazio) = {
            let r = self.reg();
            let id = r.oggetto(breve).ok_or_else(|| errore(format!("l'oggetto {breve} non esiste: usa gli id «o…» del testo o degli elenchi")))?;
            (id, r.spazio_di(id).unwrap_or(self.space))
        };
        if !self.consentito(spazio, id) {
            return Err(errore(format!(
                "{breve} è fuori da ciò che l'utente ti permette di leggere ({})",
                cs_ai::strumenti::descrivi_ambito(self.azioni.lettura)
            )));
        }
        Ok((spazio, id))
    }

    /// Whether the AI may read this object in this space under the current scope.
    ///
    /// Refused for spaces that cannot be exported (they must not reach a model), for
    /// encrypted spaces that are not open or where the user did not consent to the AI, and
    /// whenever the scope (`Nessuno`, `Collegati`/`Genitore` with the object outside
    /// `vicini`, `Spazio` from another space) does not allow it; `Tutti` allows everywhere.
    fn consentito(&self, spazio: Uuid, id: Uuid) -> bool {
        // Uno spazio ricevuto senza il permesso di esportare non va a un modello (fase 10.8).
        if !self.core.can_export(spazio) {
            return false;
        }
        // Uno spazio cifrato si legge solo se è aperto e se l'utente ha acconsentito a usare
        // l'AI lì (`docs/cifratura.md`).
        if self.core.is_encrypted_space(spazio) && !(self.core.is_space_unlocked(spazio) && self.archivio.consenso(spazio)) {
            return false;
        }
        match self.azioni.lettura {
            AmbitoLettura::Nessuno => false,
            AmbitoLettura::Collegati | AmbitoLettura::Genitore => spazio == self.space && self.vicini.contains(&id),
            AmbitoLettura::Spazio => spazio == self.space,
            AmbitoLettura::Tutti => true,
        }
    }

    /// A listing row for an object, registering its short id.
    ///
    /// Formats `- {breve} · {tipo} · «{titolo}»{extra}`; `fuori` (a space different from the
    /// current one) is recorded with the short id, so it resolves to the right space. The new registry entries are
    /// appended to `voci` for the caller to persist.
    fn riga(&self, spazio: Uuid, id: Uuid, tipo: &str, titolo: &str, extra: &str, voci: &mut Vec<VoceRegistro>) -> String {
        let fuori = (spazio != self.space).then_some(spazio);
        let breve = self.reg().registra_oggetto(id, fuori, voci);
        let tipo = self.core.schema_for(spazio).type_label(tipo).to_string();
        format!("- {breve} · {tipo} · «{titolo}»{extra}")
    }

    /// The `leggi` tool: returns the object text within the allowed scope.
    ///
    /// Resolves and checks the object via [`leggibile`](Self::leggibile), encodes it with the
    /// codec (registering the short ids), appends a note when the document comes from another
    /// space and summarizes with the "web-ha-letto" message.
    fn leggi(&self, a: ArgLettura) -> RisultatoStrumento {
        let Some(o) = a.oggetto else { return errore("manca l'oggetto") };
        let (spazio, id) = match self.leggibile(&o) {
            Ok(x) => x,
            Err(e) => return e,
        };
        let v = match self.core.get_object(&self.actor, spazio, id) {
            Ok(v) => v,
            Err(e) => return errore(format!("non si legge: {e}")),
        };
        let int = intestazione(&self.core, spazio, &v.object);
        let l = leggi_oggetto(&mut self.reg(), &v.object, &int);
        self.salva_voci(l.voci);
        let mut testo = l.testo;
        if spazio != self.space {
            testo.push_str("\n(Documento di un altro spazio: si può solo leggere.)");
        }
        RisultatoStrumento { contenuto: testo, errore: false, riassunto: cs_i18n::tr!("web-ha-letto", v0 = v.object.title()) }
    }

    /// The `albero` tool: lists the children of an object or the first level of a space.
    ///
    /// With an object: its children (within the allowed scope). With a `spazio` (only for the
    /// `Tutti` scope): the first level of that space. Without arguments it lists the spaces
    /// first (for `Tutti`) and then the first level of the current space, registering the
    /// short ids.
    fn albero(&self, a: ArgLettura) -> RisultatoStrumento {
        let mut voci = Vec::new();
        let mut righe = Vec::new();
        let (spazio, genitore, nome) = if let Some(o) = &a.oggetto {
            match self.leggibile(o) {
                Ok((s, id)) => (s, Some(id), format!("Figli di {}", o.trim())),
                Err(e) => return e,
            }
        } else if let Some(s) = &a.spazio {
            if self.azioni.lettura != AmbitoLettura::Tutti {
                return errore("puoi leggere solo questo spazio");
            }
            match self.reg().spazio(s.trim()) {
                Some(id) => (id, None, format!("Primo livello di {}", s.trim())),
                None => return errore(format!("lo spazio {s} non esiste: usa gli id «s…» di `albero` senza argomenti")),
            }
        } else {
            if self.azioni.lettura == AmbitoLettura::Tutti {
                righe.push("Spazi:".to_string());
                for sp in self.core.list_spaces(&self.actor).unwrap_or_default() {
                    if sp.kind == cs_core::SpaceKind::Trash {
                        continue;
                    }
                    let b = self.reg().registra_spazio(sp.id, &mut voci);
                    let questo = if sp.id == self.space { " (questo)" } else { "" };
                    righe.push(format!("- {b} · «{}»{questo}", sp.name));
                }
                righe.push(String::new());
            }
            (self.space, None, "Primo livello di questo spazio".into())
        };
        let nodi = match self.core.tree(&self.actor, spazio, genitore) {
            Ok(n) => n,
            Err(e) => return errore(format!("elenco non disponibile: {e}")),
        };
        righe.push(format!("{nome}:"));
        let mut fuori = 0;
        for n in nodi {
            if !self.consentito(spazio, n.info.id) {
                fuori += 1;
                continue;
            }
            let extra = if n.has_children { " (ha figli)" } else { "" };
            righe.push(self.riga(spazio, n.info.id, &n.info.type_key, &n.info.title, extra, &mut voci));
        }
        if fuori > 0 {
            righe.push(format!("(altri {fuori} fuori da ciò che puoi leggere)"));
        }
        self.salva_voci(voci);
        RisultatoStrumento { contenuto: righe.join("\n"), errore: false, riassunto: cs_i18n::tr!("web-ha-guardato-elenco-documenti") }
    }

    /// The `cerca` tool: searches an object text in the readable scope.
    ///
    /// Searches the current space by default, a named space or "all" spaces (only for the
    /// `Tutti` scope), up to 40 hits; lists the first 20 readable, deduplicated results with
    /// their snippets, registering the short ids, and counts them in the summary.
    fn cerca(&self, a: ArgLettura) -> RisultatoStrumento {
        let Some(testo) = a.testo.filter(|t| !t.trim().is_empty()) else { return errore("manca il testo da cercare") };
        let spazi: Vec<Uuid> = match a.spazio.as_deref().map(str::trim) {
            None | Some("") => vec![self.space],
            Some(_) if self.azioni.lettura != AmbitoLettura::Tutti => return errore("puoi cercare solo in questo spazio"),
            Some("tutti") => self
                .core
                .list_spaces(&self.actor)
                .unwrap_or_default()
                .into_iter()
                .filter(|s| s.kind != cs_core::SpaceKind::Trash)
                .map(|s| s.id)
                .collect(),
            Some(s) => match self.reg().spazio(s) {
                Some(id) => vec![id],
                None => return errore(format!("lo spazio {s} non esiste: usa gli id «s…» di `albero` senza argomenti")),
            },
        };
        let mut voci = Vec::new();
        let mut righe = Vec::new();
        let mut visti = HashSet::new();
        for sp in spazi {
            for h in self.core.search(&self.actor, sp, testo.trim(), 40).unwrap_or_default() {
                // Un documento una volta sola (il titolo e il testo possono trovarsi entrambi).
                if !self.consentito(sp, h.object) || righe.len() >= 20 || !visti.insert(h.object) {
                    continue;
                }
                let estratto = h.snippet.replace("**", "").replace('\n', " ");
                let extra = if estratto.trim().is_empty() { String::new() } else { format!(": …{}…", estratto.trim()) };
                righe.push(self.riga(sp, h.object, &h.type_key, &h.title, &extra, &mut voci));
            }
        }
        self.salva_voci(voci);
        let n = righe.len();
        let contenuto = if righe.is_empty() { format!("Niente per «{}» in ciò che puoi leggere.", testo.trim()) } else { righe.join("\n") };
        RisultatoStrumento { contenuto, errore: false, riassunto: cs_i18n::tr!("web-ha-cercato-risultati", v0 = testo.trim(), n = n) }
    }

    /// The `collegati` tool: lists the documents linked to an object.
    ///
    /// Collects the linked documents of the object via [`collegamenti`], listing only those
    /// within the allowed scope ("nessuno" and a note on the hidden count otherwise) and
    /// registering the short ids.
    fn collegati(&self, a: ArgLettura) -> RisultatoStrumento {
        let Some(o) = a.oggetto else { return errore("manca l'oggetto") };
        let (spazio, id) = match self.leggibile(&o) {
            Ok(x) => x,
            Err(e) => return e,
        };
        let c = match collegamenti(&self.core, &self.actor, spazio, id) {
            Ok(c) => c,
            Err(e) => return errore(format!("collegamenti non disponibili: {e}")),
        };
        let mut voci = Vec::new();
        let mut righe = vec![format!("Collegati a {}:", o.trim())];
        let mut fuori = 0;
        for x in c {
            if !self.consentito(spazio, x.id) {
                fuori += 1;
                continue;
            }
            let tipo = self.core.get_object(&self.actor, spazio, x.id).map(|v| v.object.type_key).unwrap_or_default();
            righe.push(self.riga(spazio, x.id, &tipo, &x.titolo, &format!(" ({})", x.come), &mut voci));
        }
        if righe.len() == 1 {
            righe.push("(nessuno)".into());
        }
        if fuori > 0 {
            righe.push(format!("(altri {fuori} fuori da ciò che puoi leggere)"));
        }
        self.salva_voci(voci);
        RisultatoStrumento { contenuto: righe.join("\n"), errore: false, riassunto: cs_i18n::tr!("web-ha-guardato-collegamenti", v0 = o.trim()) }
    }

    /// Tags and categories on an object, applied right away; the dialogue shows an undo card.
    ///
    /// Reads the current tags and categories, resolves each requested category (by full
    /// path, or by a unique name), applies the category operations and the tag changes
    /// immediately and records an `etichette` contribution in the dialogue for the undo card.
    fn etichetta(&self, a: ArgEtichetta) -> RisultatoStrumento {
        let (breve, oggetto) = match self.oggetto_letto(&a.oggetto) {
            Ok(x) => x,
            Err(e) => return e,
        };
        let o = match self.core.get_object(&self.actor, self.space, oggetto) {
            Ok(v) => v.object,
            Err(e) => return errore(format!("{breve}: {e}")),
        };
        let percorsi = match self.core.visible_categories(&self.actor) {
            Ok(c) => crate::ui::category_paths(&c),
            Err(e) => return errore(format!("categorie non disponibili: {e}")),
        };
        // Una categoria per percorso intero o, se il nome è unico, per nome.
        let trova = |s: &str| -> Result<(Uuid, String), String> {
            let k = s.trim().replace(" > ", " › ").replace('>', "›").to_lowercase();
            if let Some(p) = percorsi.iter().find(|p| p.1.to_lowercase() == k) {
                return Ok((p.0, p.1.clone()));
            }
            let per_nome: Vec<_> = percorsi.iter().filter(|p| p.1.rsplit(" › ").next().unwrap_or_default().to_lowercase() == k).collect();
            match per_nome.as_slice() {
                [p] => Ok((p.0, p.1.clone())),
                [] => Err(format!("la categoria «{}» non esiste: usa quelle dell'elenco", s.trim())),
                _ => Err(format!("«{}» è ambigua: scrivi il percorso intero", s.trim())),
            }
        };
        // I tag sono quelli personali di chi usa l'AI.
        let attuali = match self.core.object_tags(&self.actor, self.space, oggetto) {
            Ok(t) => t,
            Err(e) => return errore(format!("{breve}: {e}")),
        };
        let mut ops = Vec::new();
        let mut etichette: Vec<Etichetta> = Vec::new();
        let (mut piu, mut meno) = (Vec::new(), Vec::new());
        let ha_tag = |t: &str| attuali.iter().any(|x| cs_model::tag_key(x) == cs_model::tag_key(t));
        for t in &a.aggiungi_tag {
            if let Some(t) = cs_model::normalize_tag(t) {
                if !ha_tag(&t) && !etichette.iter().any(|e| e.tag.as_deref().is_some_and(|x| cs_model::tag_key(x) == cs_model::tag_key(&t))) {
                    piu.push(t.clone());
                    etichette.push(Etichetta { aggiunta: true, tag: Some(t.clone()), categoria: None, nome: t });
                }
            }
        }
        for t in &a.togli_tag {
            if let Some(x) = attuali.iter().find(|x| cs_model::normalize_tag(t).is_some_and(|t| cs_model::tag_key(x) == cs_model::tag_key(&t))) {
                meno.push(x.clone());
                etichette.push(Etichetta { aggiunta: false, tag: Some(x.clone()), categoria: None, nome: x.clone() });
            }
        }
        for (lista, aggiunta) in [(&a.aggiungi_categorie, true), (&a.togli_categorie, false)] {
            for s in lista {
                let (id, nome) = match trova(s) {
                    Ok(x) => x,
                    Err(e) => return errore(e),
                };
                if o.categorie.contains(&id) != aggiunta && !etichette.iter().any(|e| e.categoria == Some(id)) {
                    ops.push(if aggiunta { cs_core::Op::AddCategory { category: id } } else { cs_core::Op::RemoveCategory { category: id } });
                    etichette.push(Etichetta { aggiunta, tag: None, categoria: Some(id), nome });
                }
            }
        }
        let titolo = o.title();
        if etichette.is_empty() {
            return RisultatoStrumento { contenuto: "Niente da cambiare.".into(), errore: false, riassunto: cs_i18n::tr!("web-niente-cambiare", titolo = titolo) };
        }
        if !ops.is_empty() {
            if let Err(e) = self.core.apply_ops(&self.actor, self.space, oggetto, ops) {
                return errore(format!("categorie non cambiate: {e}"));
            }
        }
        if !piu.is_empty() || !meno.is_empty() {
            if let Err(e) = self.core.change_tags(&self.actor, self.space, oggetto, &piu, &meno) {
                return errore(format!("tag non cambiati: {e}"));
            }
        }
        let descr: Vec<String> = etichette
            .iter()
            .map(|e| format!("{}{}{}", if e.aggiunta { "+" } else { "−" }, if e.tag.is_some() { "#" } else { "" }, e.nome))
            .collect();
        let contributo = Contributo { run: self.ctx.run, genere: "etichette".into(), oggetto, titolo: titolo.clone(), ids: Vec::new(), blocchi: Vec::new(), etichette };
        if let Err(e) = self.ctx.salva(Record::Contributo { contributo }) {
            tracing::warn!("etichette dell'AI non annotate nel dialogo: {e}");
        }
        RisultatoStrumento {
            contenuto: format!("Fatto: {}.", descr.join(", ")),
            errore: false,
            riassunto: cs_i18n::tr!("web-ha-cambiato-tag-categorie", titolo = titolo, v1 = descr.join(", ")),
        }
    }

    /// The title of an object, or empty when it cannot be read.
    ///
    /// Used to build the contributions; a failed read yields an empty string, never an error.
    fn titolo(&self, oggetto: Uuid) -> String {
        self.core.get_object(&self.actor, self.space, oggetto).map(|v| v.object.title()).unwrap_or_default()
    }

    /// Resolves a short id to an object of this space, read-only (others are refused).
    ///
    /// Objects of another space are refused (they can only be read, not modified); unknown
    /// short ids get an explanatory error telling to reuse the ids of the text read.
    fn oggetto_letto(&self, breve: &str) -> Result<(String, Uuid), RisultatoStrumento> {
        let breve = breve.trim().trim_matches(['[', ']']).to_string();
        let r = self.reg();
        match r.oggetto(&breve) {
            Some(id) if r.spazio_di(id).is_some() => Err(errore(format!("{breve} è in un altro spazio: si può solo leggere"))),
            Some(id) => Ok((breve, id)),
            None => Err(errore(format!("l'oggetto {breve} non esiste: usa gli id «o…» del testo letto"))),
        }
    }

    /// «Apply now» (quick actions): only when the user may change the text (and, for a new
    /// element, create it); when something fails (the text changed meanwhile, missing
    /// permission) the proposals stay for review. Returns the changed or created objects.
    ///
    /// Accepts each suggestion in order; at the first failure it logs and returns `None`,
    /// leaving that proposal and the following ones for review (those already accepted stay
    /// applied).
    fn applica_subito(&self, oggetto: Uuid, ids: &[Uuid]) -> Option<Vec<Uuid>> {
        if !self.applica || ids.is_empty() || !self.core.can_edit_text(&self.actor, self.space, oggetto) {
            return None;
        }
        let mut fatti = Vec::new();
        for sid in ids {
            match self.core.accept_suggestion(&self.actor, self.space, *sid, None, None, false) {
                Ok(v) => fatti.push(v.object.id),
                Err(e) => {
                    tracing::info!("proposta dell'AI non applicata, resta da rivedere: {e}");
                    return None;
                }
            }
        }
        Some(fatti)
    }

    /// Saves the created proposals into the dialogue and answers the model. `nuovo`: proposals
    /// for new elements (when applied, the contribution reports the created ids).
    ///
    /// Tries to apply the proposals right away when "apply now" is on; the contribution
    /// genre is `creati` (new elements applied), `applicate` (edits applied) or `proposte`
    /// (left for the author), and the answer tells the model what happened.
    fn proposte_create(&self, oggetto: Uuid, ids: Vec<Uuid>, blocchi: Vec<String>, cosa: &str, nuovo: bool) -> RisultatoStrumento {
        let titolo = self.titolo(oggetto);
        let fatti = self.applica_subito(oggetto, &ids);
        let (genere, ids) = match fatti {
            Some(creati) if nuovo => ("creati", creati),
            Some(_) => ("applicate", ids),
            None => ("proposte", ids),
        };
        let creati = if nuovo { ids.iter().map(|id| self.titolo(*id)).collect::<Vec<_>>().join(", ") } else { String::new() };
        let contributo = Contributo { run: self.ctx.run, genere: genere.into(), oggetto, titolo: titolo.clone(), ids, blocchi, etichette: Vec::new() };
        if let Err(e) = self.ctx.salva(Record::Contributo { contributo }) {
            tracing::warn!("proposte dell'AI non annotate nel dialogo: {e}");
        }
        if genere == "creati" {
            return RisultatoStrumento {
                contenuto: format!("Elemento creato: «{creati}», dentro «{titolo}»."),
                errore: false,
                riassunto: cs_i18n::tr!("web-ha-creato-dentro", creati = creati, titolo = titolo),
            };
        }
        if genere == "applicate" {
            return RisultatoStrumento {
                contenuto: format!("Modifica applicata ({cosa})."),
                errore: false,
                riassunto: cs_i18n::tr!("web-ha-cambiato", cosa = cosa, titolo = titolo),
            };
        }
        RisultatoStrumento {
            contenuto: format!("Proposta creata ({cosa}): l'autore la accetterà o la rifiuterà."),
            errore: false,
            riassunto: cs_i18n::tr!("web-ha-proposto", cosa = cosa, titolo = titolo),
        }
    }

    /// The `proponi_campo` tool: proposes a new value for a field.
    ///
    /// Parses the arguments, resolves the object of this space, builds a `Campo` proposal
    /// and sends it via [`suggest_via`](cs_core::Core::suggest_via) recording this AI; see
    /// [`proposte_create`](Self::proposte_create).
    fn proponi_campo(&self, args: Value) -> RisultatoStrumento {
        let a: ArgCampo = match argomenti(PROPONI_CAMPO, args) {
            Ok(a) => a,
            Err(e) => return errore(e),
        };
        let (_, oggetto) = match self.oggetto_letto(&a.oggetto) {
            Ok(x) => x,
            Err(e) => return e,
        };
        let campo = a.campo.trim().to_string();
        let p = NewProposal { azione: ProposalKind::Campo, campo: Some(campo.clone()), valore: Some(a.valore), ..Default::default() };
        match self.core.suggest_via(&self.actor, self.space, oggetto, vec![p], Some(&self.via)) {
            Ok(ids) => self.proposte_create(oggetto, ids, Vec::new(), &format!("il campo «{campo}»"), false),
            Err(e) => errore(format!("proposta non creata: {e}")),
        }
    }

    /// The `proponi_oggetto` tool: proposes a new element in a document.
    ///
    /// Parses the arguments, resolves the object, decodes the new blocks from the codec,
    /// chooses the parent ("inside" the object or where it sits) and sends an `Oggetto`
    /// proposal via [`suggest_via`](cs_core::Core::suggest_via); see
    /// [`proposte_create`](Self::proposte_create) with `nuovo: true`.
    fn proponi_oggetto(&self, args: Value) -> RisultatoStrumento {
        let a: ArgOggetto = match argomenti(PROPONI_OGGETTO, args) {
            Ok(a) => a,
            Err(e) => return errore(e),
        };
        let (_, oggetto) = match self.oggetto_letto(&a.oggetto) {
            Ok(x) => x,
            Err(e) => return e,
        };
        let nuovi = match codec::blocchi_nuovi(&self.reg(), &a.testo) {
            Ok(b) => b,
            Err(e) => return errore(e.0),
        };
        let genitore = match a.posizione.as_deref() {
            Some("dentro") => Some(oggetto),
            _ => match self.core.parent_of(&self.actor, self.space, oggetto) {
                Ok(p) => p,
                Err(e) => return errore(format!("proposta non creata: {e}")),
            },
        };
        let tipo = a.tipo.trim().to_string();
        let p = NewProposal {
            azione: ProposalKind::Oggetto,
            tipo: Some(tipo.clone()),
            campi: a.campi.into_iter().collect(),
            nuovi,
            genitore,
            ..Default::default()
        };
        match self.core.suggest_via(&self.actor, self.space, oggetto, vec![p], Some(&self.via)) {
            Ok(ids) => self.proposte_create(oggetto, ids, Vec::new(), &format!("un elemento nuovo ({tipo})"), true),
            Err(e) => errore(format!("proposta non creata: {e}")),
        }
    }

    /// The `commenta` tool: adds a comment (anchored to a citation when possible).
    ///
    /// Resolves a block short id (refusing blocks of other spaces), computes the character
    /// range of an optional citation in the block, creates the comment via
    /// [`create_comment_via`](cs_core::Core::create_comment_via) recording this AI and
    /// stores a "commenti" contribution in the dialogue.
    fn commenta(&self, args: Value) -> RisultatoStrumento {
        let a: ArgCommenta = match argomenti(COMMENTA, args) {
            Ok(a) => a,
            Err(e) => return errore(e),
        };
        let breve = a.blocco.trim().trim_matches(['[', ']']).to_string();
        let trovato = {
            let r = self.reg();
            r.blocco(&breve).map(|(o, b)| (o, b.clone(), r.spazio_di(o).is_some()))
        };
        let Some((oggetto, blocco, fuori)) = trovato else {
            return errore(format!("il blocco {breve} non esiste: usa gli id tra parentesi quadre del testo letto"));
        };
        if fuori {
            return errore(format!("{breve} è in un documento di un altro spazio: si può solo leggere"));
        }
        let blocco = &blocco;
        if a.testo.trim().is_empty() {
            return errore("il commento è vuoto");
        }
        let range = a.citazione.as_deref().and_then(|c| intervallo(blocco, c));
        let req = NewComment {
            blocco: blocco.id,
            da: range.map(|r| r.0),
            a: range.map(|r| r.1),
            citazione: a.citazione.clone().filter(|c| !c.trim().is_empty()),
            in_risposta_a: None,
            body: vec![Block::paragraph(vec![Segment::text(a.testo.trim())])],
        };
        let c = match self.core.create_comment_via(&self.actor, self.space, req, Some(&self.via)) {
            Ok(c) => c,
            Err(e) => return errore(format!("commento non creato: {e}")),
        };
        let titolo = self.titolo(oggetto);
        let contributo = Contributo {
            run: self.ctx.run,
            genere: "commenti".into(),
            oggetto,
            titolo: titolo.clone(),
            ids: vec![c.object.id],
            blocchi: vec![breve.clone()],
            etichette: Vec::new(),
        };
        if let Err(e) = self.ctx.salva(Record::Contributo { contributo }) {
            tracing::warn!("commento dell'AI non annotato nel dialogo: {e}");
        }
        RisultatoStrumento {
            contenuto: format!("Commento aggiunto a {breve}."),
            errore: false,
            riassunto: cs_i18n::tr!("web-ha-commentato", breve = breve, titolo = titolo),
        }
    }

    /// The `proponi` tool: proposes text changes (edits, inserts, deletions) to a document.
    ///
    /// Parses the arguments (deriving the object from the first named block when it is
    /// absent), decodes the proposals with the codec, sends them via
    /// [`suggest_via`](cs_core::Core::suggest_via) and stores the contribution; with "apply
    /// now" on, the edits are applied right away. A stale text is answered with a hint to
    /// re-read it.
    fn proponi(&self, args: Value) -> RisultatoStrumento {
        let a: ArgProponi = match argomenti(PROPONI_MODIFICA, args) {
            Ok(a) => a,
            Err(e) => return errore(e),
        };
        // Senza oggetto (formato fisso): quello del primo blocco nominato.
        let oggetto = if a.oggetto.trim().is_empty() {
            let primo = a.modifiche.iter().find_map(|m| match m {
                codec::ModificaAi::Modifica { blocco, .. } | codec::ModificaAi::Elimina { blocco } => Some(blocco.clone()),
                codec::ModificaAi::Inserisci { dopo, .. } => dopo.clone(),
            });
            let breve = primo.and_then(|b| {
                let r = self.reg();
                let o = r.blocco(b.trim().trim_matches(['[', ']'])).map(|(o, _)| o)?;
                r.breve(o).map(str::to_string)
            });
            match breve {
                Some(b) => b,
                None => return errore("manca l'oggetto della proposta: indica un blocco letto (o \"inserisci inizio o1\")"),
            }
        } else {
            a.oggetto.trim().to_string()
        };
        let p = match codec::proposte(&self.reg(), &oggetto, &a.modifiche) {
            Ok(p) => p,
            Err(e) => return errore(e.0),
        };
        let note = if p.note.is_empty() { String::new() } else { format!(" Note: {}", p.note.join("; ")) };
        if p.proposte.is_empty() {
            return RisultatoStrumento {
                contenuto: format!("Nessuna proposta creata.{note}"),
                errore: false,
                riassunto: "nessuna modifica da proporre".into(),
            };
        }
        let n = p.proposte.len();
        let ids = match self.core.suggest_via(&self.actor, self.space, p.oggetto, p.proposte, Some(&self.via)) {
            Ok(ids) => ids,
            Err(e) => return errore(format!("proposte non create: {e}. Rileggi il testo se è cambiato.")),
        };
        let blocchi: Vec<String> = a
            .modifiche
            .iter()
            .filter_map(|m| match m {
                codec::ModificaAi::Modifica { blocco, .. } | codec::ModificaAi::Elimina { blocco } => Some(blocco.clone()),
                codec::ModificaAi::Inserisci { dopo, .. } => dopo.clone().filter(|d| d != "inizio"),
            })
            .collect();
        let titolo = self.titolo(p.oggetto);
        let applicate = self.applica_subito(p.oggetto, &ids).is_some();
        let genere = if applicate { "applicate" } else { "proposte" };
        let contributo =
            Contributo { run: self.ctx.run, genere: genere.into(), oggetto: p.oggetto, titolo: titolo.clone(), ids, blocchi, etichette: Vec::new() };
        if let Err(e) = self.ctx.salva(Record::Contributo { contributo }) {
            tracing::warn!("proposte dell'AI non annotate nel dialogo: {e}");
        }
        if applicate {
            let quante = if n == 1 { cs_i18n::tr!("web-1-modifica-applicata") } else { cs_i18n::tr!("web-modifiche-applicate", n = n) };
            return RisultatoStrumento { contenuto: format!("{quante}.{note}"), errore: false, riassunto: cs_i18n::tr!("web-testo", quante = quante, titolo = titolo) };
        }
        let quante = if n == 1 { cs_i18n::tr!("web-1-proposta-creata") } else { cs_i18n::tr!("web-proposte-create", n = n) };
        RisultatoStrumento {
            contenuto: format!("{quante}: l'autore le accetterà o le rifiuterà.{note}"),
            errore: false,
            riassunto: cs_i18n::tr!("web-testo", quante = quante, titolo = titolo),
        }
    }
}

#[async_trait]
impl Esecutore for EsecutoreAi {
    /// Dispatches a named tool, checking the permissions of the current scope.
    ///
    /// `async` because the trait requires it; the work runs synchronously in
    /// `block_in_place` (the core writes to disk, so the thread is given to blocking work).
    /// Reading tools only run under a reading scope, writing tools under the matching
    /// permissions; tools the user did not allow are answered with an explanatory error.
    async fn esegui(&self, nome: &str, argomenti: Value) -> RisultatoStrumento {
        // Il nucleo scrive su disco: si lascia il thread al lavoro bloccante.
        let lettura = |f: fn(&Self, ArgLettura) -> RisultatoStrumento, args: Value| match cs_ai::strumenti::argomenti::<ArgLettura>(nome, args) {
            Ok(a) => f(self, a),
            Err(e) => errore(e),
        };
        let legge = self.azioni.lettura != AmbitoLettura::Nessuno;
        tokio::task::block_in_place(|| match nome {
            LEGGI if legge => lettura(Self::leggi, argomenti),
            ALBERO if legge => lettura(Self::albero, argomenti),
            CERCA if legge => lettura(Self::cerca, argomenti),
            COLLEGATI if legge => lettura(Self::collegati, argomenti),
            SCHEMA if legge => RisultatoStrumento {
                contenuto: tipi_per_ai(&self.core.schema_for(self.space)),
                errore: false,
                riassunto: cs_i18n::tr!("web-ha-letto-tipi-dello-spazio"),
            },
            n if LEGGONO.contains(&n) => errore("l'utente non ti permette di leggere altri documenti in questo messaggio"),
            ETICHETTA if self.azioni.etichette => match cs_ai::strumenti::argomenti::<ArgEtichetta>(nome, argomenti) {
                Ok(a) => self.etichetta(a),
                Err(e) => errore(e),
            },
            COMMENTA if self.azioni.commenti => self.commenta(argomenti),
            PROPONI_MODIFICA if self.azioni.modifiche => self.proponi(argomenti),
            PROPONI_CAMPO if self.azioni.modifiche => self.proponi_campo(argomenti),
            PROPONI_OGGETTO if self.azioni.modifiche => self.proponi_oggetto(argomenti),
            n if SCRIVONO.contains(&n) => errore(format!("l'utente non ha permesso {nome} in questo messaggio")),
            _ => errore(format!("lo strumento {nome} non esiste")),
        })
    }
}
