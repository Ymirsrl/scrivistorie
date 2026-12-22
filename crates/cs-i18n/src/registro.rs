//! Il registro delle lingue: le due incorporate (`it`, `en`) più i pacchetti caricati mentre
//! il programma gira. Un pacchetto con l'etichetta di una lingua incorporata la sovrappone
//! (vince il messaggio del pacchetto, altrimenti quello incorporato); `togli` ripristina
//! l'incorporata. La catena di ripiego di un messaggio: la lingua aggiunta, poi l'inglese
//! (con il suo pacchetto, se c'è), poi l'italiano, poi l'identificativo stesso. Per una lingua
//! che non è registrata si passa subito all'italiano.
//!
//! Di un pacchetto si tengono solo i messaggi che l'italiano incorporato ha e che usano
//! argomenti presenti anche nel messaggio italiano ([`analizza`]): gli altri si scartano uno
//! per uno, con un avviso.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{LazyLock, Mutex, RwLock};

use fluent_bundle::{FluentArgs, FluentResource};
use fluent_syntax::ast;
use serde::{Deserialize, Serialize};
use unic_langid::LanguageIdentifier;

use crate::{Bundle, DEFAULT_LANG, SOURCES, UI_LANGS};

/// Il verso di scrittura di una lingua.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direzione {
    Ltr,
    Rtl,
}

/// I dati di un pacchetto di lingua registrato.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfoPacchetto {
    pub versione: u64,
    pub ufficiale: bool,
    /// Percentuale (0–100) dei messaggi italiani che il pacchetto traduce.
    pub completezza: u8,
    /// Messaggi scartati e altri problemi, in italiano leggibile.
    pub avvisi: Vec<String>,
}

/// Una lingua disponibile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Lingua {
    pub tag: &'static str,
    /// Il nome scritto nella lingua stessa.
    pub nome: String,
    pub direzione: Direzione,
    /// `true` per `it` ed `en` (anche quando un pacchetto le sovrappone).
    pub incorporata: bool,
    pub pacchetto: Option<InfoPacchetto>,
}

/// Un pacchetto registrato.
struct Voce {
    tag: &'static str,
    nome: String,
    direzione: Direzione,
    info: InfoPacchetto,
    bundle: Bundle,
    /// `interfaccia.ftl` e `web.ftl` (messaggi validi), per la pagina.
    frontend: String,
}

/// I pacchetti registrati, uno per etichetta.
static REGISTRO: RwLock<Vec<Voce>> = RwLock::new(Vec::new());

/// Cresce a ogni cambio del registro ([`registra`], [`togli`]): chi tiene in cache testi
/// tradotti (gli schemi tradotti di `cs-core`) la confronta per sapere se rifarli.
static GENERAZIONE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Il numero del registro attuale: cambia quando un pacchetto si aggiunge, si sostituisce o si toglie.
pub fn generazione() -> u64 {
    GENERAZIONE.load(std::sync::atomic::Ordering::Acquire)
}

/// Segna che il registro è cambiato (vedi [`generazione`]).
fn cambiato() {
    GENERAZIONE.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

/// Il registro in lettura, anche se un altro thread è andato in panico tenendolo.
fn registro() -> std::sync::RwLockReadGuard<'static, Vec<Voce>> {
    REGISTRO.read().unwrap_or_else(|e| e.into_inner())
}

/// L'etichetta `'static` di `tag`: quella incorporata, o una creata una volta sola.
fn interna(tag: &str) -> &'static str {
    if let Some((l, _)) = UI_LANGS.iter().find(|(l, _)| *l == tag) {
        return l;
    }
    /// Le etichette già create: non si liberano mai, ma ognuna si crea una volta sola.
    static ETICHETTE: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut v = ETICHETTE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = v.iter().find(|t| **t == tag) {
        return t;
    }
    let t: &'static str = Box::leak(tag.to_owned().into_boxed_str());
    v.push(t);
    t
}

/// L'etichetta BCP 47 in forma canonica (`pt_br` → `pt-BR`, `sr-latn` → `sr-Latn`), o `None`
/// se non è un'etichetta di lingua valida.
pub fn normalizza_tag(tag: &str) -> Option<String> {
    let t = tag.trim().replace('_', "-");
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    t.parse::<LanguageIdentifier>().ok().map(|id| id.to_string())
}

/// Le lingue disponibili: prima `it` ed `en`, poi le altre per etichetta.
pub fn lingue() -> Vec<Lingua> {
    let reg = registro();
    let mut out: Vec<Lingua> = UI_LANGS
        .iter()
        .map(|(tag, nome)| Lingua {
            tag,
            nome: (*nome).to_owned(),
            direzione: Direzione::Ltr,
            incorporata: true,
            pacchetto: reg.iter().find(|v| v.tag == *tag).map(|v| v.info.clone()),
        })
        .collect();
    let mut altre: Vec<&Voce> = reg.iter().filter(|v| !UI_LANGS.iter().any(|(l, _)| *l == v.tag)).collect();
    altre.sort_by_key(|v| v.tag);
    out.extend(altre.into_iter().map(|v| Lingua {
        tag: v.tag,
        nome: v.nome.clone(),
        direzione: v.direzione,
        incorporata: false,
        pacchetto: Some(v.info.clone()),
    }));
    out
}

/// Le etichette disponibili, nell'ordine di [`lingue`], senza copiare nomi e dati dei pacchetti.
fn etichette() -> Vec<&'static str> {
    let reg = registro();
    let mut altre: Vec<&'static str> = reg.iter().map(|v| v.tag).filter(|t| !UI_LANGS.iter().any(|(l, _)| l == t)).collect();
    altre.sort();
    UI_LANGS.iter().map(|(l, _)| *l).chain(altre).collect()
}

/// `tag` è proprio una delle lingue disponibili (etichetta identica): lo stesso che
/// `known(tag) == Some(tag)`, ma senza allocare. È il controllo di [`crate::current`], che
/// gira a ogni messaggio tradotto.
pub(crate) fn disponibile(tag: &str) -> bool {
    UI_LANGS.iter().any(|(l, _)| *l == tag) || registro().iter().any(|v| v.tag == tag)
}

/// Il verso di scrittura della lingua `tag` (`Ltr` per le incorporate e per quelle che non ci
/// sono), senza copiare il registro: per l'attributo `dir` delle pagine.
pub fn direzione(tag: &str) -> Direzione {
    if UI_LANGS.iter().any(|(l, _)| *l == tag) {
        return Direzione::Ltr;
    }
    registro().iter().find(|v| v.tag == tag).map_or(Direzione::Ltr, |v| v.direzione)
}

/// Una lingua disponibile che corrisponde a `tag`, se c'è: prima l'etichetta uguale
/// (maiuscole a parte), poi la stessa lingua di base (`pt-PT` → `pt-BR`), preferendo quella
/// senza regione e poi l'ordine alfabetico. `en-GB`, `en_US` ed `en` danno `en`.
pub fn known(tag: &str) -> Option<&'static str> {
    let n = normalizza_tag(tag).unwrap_or_else(|| tag.trim().replace('_', "-"));
    if n.is_empty() {
        return None;
    }
    let base = |t: &str| t.split('-').next().unwrap_or("").to_ascii_lowercase();
    let tutte = etichette();
    if let Some(t) = tutte.iter().find(|t| t.eq_ignore_ascii_case(&n)) {
        return Some(t);
    }
    let b = base(&n);
    let mut stessa: Vec<&'static str> = tutte.into_iter().filter(|t| base(t) == b).collect();
    stessa.sort();
    stessa.iter().find(|t| !t.contains('-')).or(stessa.first()).copied()
}

/// Come [`crate::choose`], ma per il server: se una lingua è stata chiesta (cookie o
/// `Accept-Language`) e nessuna è disponibile, l'inglese; se non è stata chiesta nulla,
/// la lingua predefinita.
pub fn choose_server(cookie: Option<&str>, accept_language: Option<&str>) -> &'static str {
    if let Some(l) = crate::scegli(cookie, accept_language) {
        return l;
    }
    let chiesta = cookie.is_some_and(|c| !c.trim().is_empty())
        || accept_language.is_some_and(|h| h.split(',').any(|p| !p.split(';').next().unwrap_or("").trim().is_empty()));
    if chiesta { "en" } else { DEFAULT_LANG }
}

/// I testi del pacchetto `tag` per la pagina (`interfaccia.ftl` e `web.ftl`, solo messaggi
/// validi); `None` se non c'è un pacchetto con quell'etichetta.
pub fn testi_frontend(tag: &str) -> Option<String> {
    let tag = normalizza_tag(tag)?;
    registro().iter().find(|v| v.tag == tag).map(|v| v.frontend.clone())
}

/// Toglie il pacchetto `tag`; per `it` ed `en` restano gli incorporati.
pub fn togli(tag: &str) {
    let tag = normalizza_tag(tag).unwrap_or_else(|| tag.to_owned());
    REGISTRO.write().unwrap_or_else(|e| e.into_inner()).retain(|v| v.tag != tag);
    cambiato();
}

/// Registra (o sostituisce, a parità di etichetta) un pacchetto. `file` sono i `.ftl` già letti
/// (nome, testo). La completezza e gli avvisi sono ricalcolati da [`analizza`]: quelli di `info`
/// si sovrascrivono (la completezza) o si completano (gli avvisi).
pub fn registra(tag: &str, nome: &str, direzione: Direzione, mut info: InfoPacchetto, file: &[(String, String)]) -> Result<(), String> {
    let tag = normalizza_tag(tag).ok_or_else(|| format!("etichetta di lingua non valida: «{tag}»"))?;
    let nome = nome.trim();
    if nome.is_empty() {
        return Err("il nome della lingua è vuoto".to_owned());
    }
    let el = elabora(file);
    info.completezza = el.completezza;
    info.avvisi.extend(el.avvisi);
    let id: LanguageIdentifier = tag.parse().map_err(|_| format!("etichetta di lingua non valida: «{tag}»"))?;
    let mut bundle = Bundle::new_concurrent(vec![id]);
    // Senza i segni di isolamento Unicode intorno agli argomenti.
    bundle.set_use_isolating(false);
    let mut frontend = String::new();
    for (nome_file, src) in &el.file {
        if matches!(nome_file.as_str(), "interfaccia.ftl" | "web.ftl") {
            frontend.push_str(src);
            frontend.push('\n');
        }
        if let Ok(res) = FluentResource::try_new(src.clone()) {
            if let Err(errs) = bundle.add_resource(res) {
                tracing::warn!("{tag}/{nome_file}: {} messaggi ripetuti", errs.len());
            }
        }
    }
    let voce = Voce { tag: interna(&tag), nome: nome.to_owned(), direzione, info, bundle, frontend };
    let mut reg = REGISTRO.write().unwrap_or_else(|e| e.into_inner());
    reg.retain(|v| v.tag != voce.tag);
    reg.push(voce);
    drop(reg);
    cambiato();
    Ok(())
}

/// Un messaggio nella catena di ripiego di `lang` (vedi la documentazione del modulo).
pub(crate) fn cerca(lang: &str, msg_id: &str, attr: Option<&str>, args: Option<&FluentArgs>) -> Option<String> {
    let reg = registro();
    let pacchetto = |t: &str| reg.iter().find(|v| v.tag == t).map(|v| &v.bundle);
    let incorporata = |t: &str| crate::BUNDLES.iter().find(|(l, _)| *l == t).map(|(_, b)| b);
    let mut catena: Vec<&Bundle> = Vec::with_capacity(6);
    if lang != DEFAULT_LANG {
        catena.extend(pacchetto(lang));
        catena.extend(incorporata(lang));
        if lang != "en" && pacchetto(lang).is_some() {
            catena.extend(pacchetto("en"));
            catena.extend(incorporata("en"));
        }
    }
    catena.extend(pacchetto(DEFAULT_LANG));
    catena.extend(incorporata(DEFAULT_LANG));
    for b in catena {
        let Some(msg) = b.get_message(msg_id) else { continue };
        let pattern = match attr {
            Some(a) => msg.get_attribute(a).map(|a| a.value()),
            None => msg.value(),
        };
        if let Some(p) = pattern {
            let mut errs = Vec::new();
            return Some(b.format_pattern(p, args, &mut errs).into_owned());
        }
    }
    None
}

// ── Controllo dei pacchetti ─────────────────────────────────────────────────────────────

/// Aggiunge a `out` gli argomenti (`$x`) usati da un testo.
fn argomenti_pattern(p: &ast::Pattern<&str>, out: &mut BTreeSet<String>) {
    for e in &p.elements {
        if let ast::PatternElement::Placeable { expression } = e {
            argomenti_espressione(expression, out);
        }
    }
}

/// Aggiunge a `out` gli argomenti di un'espressione: di una scelta, anche quelli di ogni variante.
fn argomenti_espressione(e: &ast::Expression<&str>, out: &mut BTreeSet<String>) {
    match e {
        ast::Expression::Select { selector, variants } => {
            argomenti_inline(selector, out);
            for v in variants {
                argomenti_pattern(&v.value, out);
            }
        }
        ast::Expression::Inline(i) => argomenti_inline(i, out),
    }
}

/// Aggiunge a `out` gli argomenti di un'espressione semplice (una variabile, o ciò che contiene).
fn argomenti_inline(i: &ast::InlineExpression<&str>, out: &mut BTreeSet<String>) {
    match i {
        ast::InlineExpression::VariableReference { id } => {
            out.insert(id.name.to_owned());
        }
        ast::InlineExpression::FunctionReference { arguments, .. } => argomenti_chiamata(arguments, out),
        ast::InlineExpression::TermReference { arguments: Some(a), .. } => argomenti_chiamata(a, out),
        ast::InlineExpression::Placeable { expression } => argomenti_espressione(expression, out),
        _ => {}
    }
}

/// Aggiunge a `out` gli argomenti passati a una funzione o a un termine, per posizione e per nome.
fn argomenti_chiamata(a: &ast::CallArguments<&str>, out: &mut BTreeSet<String>) {
    for p in &a.positional {
        argomenti_inline(p, out);
    }
    for n in &a.named {
        argomenti_inline(&n.value, out);
    }
}

/// Gli argomenti (variabili `$x`) di un messaggio, valore e attributi insieme.
fn argomenti_messaggio(m: &ast::Message<&str>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Some(v) = &m.value {
        argomenti_pattern(v, &mut out);
    }
    for a in &m.attributes {
        argomenti_pattern(&a.value, &mut out);
    }
    out
}

/// Gli argomenti di ogni messaggio dell'italiano incorporato.
static ITALIANO: LazyLock<HashMap<String, BTreeSet<String>>> = LazyLock::new(|| {
    let mut out = HashMap::new();
    for (_, src) in SOURCES.iter().find(|(l, _)| *l == DEFAULT_LANG).map(|(_, f)| *f).unwrap_or_default() {
        let (Ok(res) | Err((res, _))) = FluentResource::try_new((*src).to_owned());
        for e in res.entries() {
            if let ast::Entry::Message(m) = e {
                out.insert(m.id.name.to_owned(), argomenti_messaggio(m));
            }
        }
    }
    out
});

/// Divide un sorgente Fluent nelle sue voci: una riga che comincia con una lettera, un `-` o un
/// `#` apre una voce nuova; le altre (rientrate, vuote, una `}` in prima colonna) continuano
/// quella precedente.
fn voci(src: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for riga in src.split_inclusive('\n') {
        let continua = !riga.starts_with(|c: char| c.is_ascii_alphabetic() || c == '-' || c == '#');
        match out.last_mut() {
            Some(ultima) if continua => ultima.push_str(riga),
            _ => out.push(riga.to_owned()),
        }
    }
    out
}

/// I file di un pacchetto dopo i controlli di [`elabora`].
struct Elaborato {
    completezza: u8,
    avvisi: Vec<String>,
    /// I file ridotti ai messaggi validi.
    file: Vec<(String, String)>,
}

/// Controlla i `.ftl` di un pacchetto voce per voce e tiene i messaggi validi (il primo, se uno è
/// ripetuto) e i termini. Le voci con errori di sintassi o con argomenti estranei si scartano con
/// un avviso; i messaggi che l'italiano incorporato non ha, senza.
fn elabora(file: &[(String, String)]) -> Elaborato {
    let mut avvisi = Vec::new();
    let mut tradotti: HashSet<String> = HashSet::new();
    let mut tenuti = Vec::new();
    for (nome, src) in file {
        let mut tenuto = String::new();
        for voce in voci(src) {
            let prima = voce.lines().next().unwrap_or("").trim().to_owned();
            let res = match FluentResource::try_new(voce.clone()) {
                Ok(res) => res,
                Err(_) => {
                    avvisi.push(format!("{nome}: sintassi non valida in «{prima}», voce scartata"));
                    continue;
                }
            };
            for e in res.entries() {
                match e {
                    ast::Entry::Message(m) => {
                        let Some(it) = ITALIANO.get(m.id.name) else { continue };
                        let usati = argomenti_messaggio(m);
                        let estranei: Vec<&String> = usati.difference(it).collect();
                        if !estranei.is_empty() {
                            let elenco: Vec<String> = estranei.iter().map(|a| format!("${a}")).collect();
                            avvisi.push(format!("{}: argomenti che il messaggio italiano non ha ({}), messaggio scartato", m.id.name, elenco.join(", ")));
                        } else if tradotti.insert(m.id.name.to_owned()) {
                            tenuto.push_str(&voce);
                            if !voce.ends_with('\n') {
                                tenuto.push('\n');
                            }
                        }
                    }
                    ast::Entry::Term(_) => {
                        tenuto.push_str(&voce);
                        if !voce.ends_with('\n') {
                            tenuto.push('\n');
                        }
                    }
                    _ => {}
                }
            }
        }
        tenuti.push((nome.clone(), tenuto));
    }
    let totale = ITALIANO.len().max(1);
    let completezza = ((tradotti.len() * 100 + totale / 2) / totale).min(100) as u8;
    Elaborato { completezza, avvisi, file: tenuti }
}

/// Controlla i `.ftl` di un pacchetto (nome del file, testo): la completezza (0–100, quota dei
/// messaggi dell'italiano incorporato che il pacchetto traduce) e un avviso per ogni voce
/// scartata, per la sintassi o perché usa argomenti che il messaggio italiano incorporato non
/// ha. I messaggi che l'italiano incorporato non ha, e quelli ripetuti dopo il primo, si
/// ignorano senza avviso. Non tocca il registro.
pub fn analizza(file: &[(String, String)]) -> (u8, Vec<String>) {
    let el = elabora(file);
    (el.completezza, el.avvisi)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{choose, tr_in};
    use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

    /// Isolamento tra le prove: chi sovrappone `it` o `en` prende l'accesso esclusivo, chi legge
    /// i loro testi (anche in `lib.rs` e `html.rs`) quello condiviso.
    pub(crate) static ISOLA: RwLock<()> = RwLock::new(());

    /// L'accesso condiviso a [`ISOLA`].
    pub(crate) fn lettura() -> RwLockReadGuard<'static, ()> {
        ISOLA.read().unwrap_or_else(|e| e.into_inner())
    }

    /// L'accesso esclusivo a [`ISOLA`].
    fn esclusiva() -> RwLockWriteGuard<'static, ()> {
        ISOLA.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Toglie la lingua alla fine della prova, anche se un'asserzione fallisce.
    struct Pulisci(&'static [&'static str]);
    impl Drop for Pulisci {
        fn drop(&mut self) {
            for t in self.0 {
                togli(t);
            }
        }
    }

    /// Un pacchetto con il solo `web.ftl`.
    fn ftl(src: &str) -> Vec<(String, String)> {
        vec![("web.ftl".to_owned(), src.to_owned())]
    }

    /// I dati di un pacchetto qualunque, per le prove.
    fn info() -> InfoPacchetto {
        InfoPacchetto { versione: 1, ufficiale: false, completezza: 0, avvisi: vec![] }
    }

    #[test]
    fn lingua_registrata_compare_e_si_sceglie() {
        let _g = lettura();
        let _p = Pulisci(&["nl"]);
        registra("nl", "Nederlands", Direzione::Ltr, info(), &ftl("lang-ui = Taal\n")).unwrap();
        assert_eq!(known("nl-BE"), Some("nl"));
        assert!(lingue().iter().any(|l| l.tag == "nl" && l.nome == "Nederlands" && !l.incorporata));
        assert_eq!(tr_in("nl", "lang-ui", None), "Taal");
        togli("nl");
    }

    #[test]
    fn ripiego_lingua_poi_inglese_poi_italiano() {
        let _g = esclusiva();
        let _p = Pulisci(&["sv", "en"]);
        registra("en", "English", Direzione::Ltr, info(), &ftl("lang-ui = EN-PACCHETTO\n")).unwrap();
        registra("sv", "Svenska", Direzione::Ltr, info(), &ftl("words-count = { $n } ord\n")).unwrap();
        // Manca nel pacchetto sv: viene dall'inglese (sovrapposto), non dall'italiano.
        assert_eq!(tr_in("sv", "lang-ui", None), "EN-PACCHETTO");
        // Manca ovunque tranne nell'inglese incorporato.
        assert_eq!(tr_in("sv", "month-1", None), tr_in("en", "month-1", None));
        assert_ne!(tr_in("sv", "month-1", None), tr_in("it", "month-1", None));
        togli("sv");
        togli("en");
        assert_eq!(tr_in("en", "lang-ui", None), "Interface language");
    }

    #[test]
    fn pacchetto_it_si_sovrappone() {
        let _g = esclusiva();
        let _p = Pulisci(&["it"]);
        let incorporato = tr_in("it", "setup-lead", None);
        registra("it", "Italiano", Direzione::Ltr, info(), &ftl("export-package-note = NUOVO\n")).unwrap();
        assert_eq!(tr_in("it", "export-package-note", None), "NUOVO");
        assert_eq!(tr_in("it", "setup-lead", None), incorporato, "il resto resta incorporato");
        let it = lingue().into_iter().find(|l| l.tag == "it").unwrap();
        assert!(it.incorporata && it.pacchetto.is_some());
        togli("it");
        assert_ne!(tr_in("it", "export-package-note", None), "NUOVO");
        let it = lingue().into_iter().find(|l| l.tag == "it").unwrap();
        assert!(it.incorporata && it.pacchetto.is_none());
    }

    #[test]
    fn togliere_una_lingua_non_lascia_senza_testi() {
        let _g = lettura();
        let _p = Pulisci(&["es"]);
        registra("es", "Español", Direzione::Ltr, info(), &ftl("lang-ui = Idioma\n")).unwrap();
        assert_eq!(tr_in("es", "lang-ui", None), "Idioma");
        togli("es");
        assert_eq!(tr_in("es", "lang-ui", None), tr_in("it", "lang-ui", None));
        assert_eq!(known("es"), None);
        assert!(lingue().iter().all(|l| l.tag != "es"));
    }

    #[test]
    fn regione_e_lingua_base() {
        let _g = lettura();
        let _p = Pulisci(&["pt", "pt-BR"]);
        registra("pt-BR", "Português (Brasil)", Direzione::Ltr, info(), &ftl("lang-ui = Idioma\n")).unwrap();
        assert_eq!(known("pt-PT"), Some("pt-BR"));
        assert_eq!(known("pt_br"), Some("pt-BR"));
        registra("pt", "Português", Direzione::Ltr, info(), &ftl("lang-ui = Idioma\n")).unwrap();
        assert_eq!(known("pt-PT"), Some("pt"));
        assert_eq!(known("pt-BR"), Some("pt-BR"), "il tag esatto vince");
        togli("pt");
        togli("pt-BR");
        assert_eq!(known("pt-PT"), None);
        // Gli incorporati continuano a riconoscere le regioni.
        assert_eq!(known("en-GB"), Some("en"));
        assert_eq!(known("it_CH"), Some("it"));
    }

    #[test]
    fn tag_normalizzati() {
        assert_eq!(normalizza_tag("PT_br").as_deref(), Some("pt-BR"));
        assert_eq!(normalizza_tag("sr-latn").as_deref(), Some("sr-Latn"));
        assert_eq!(normalizza_tag("x y"), None);
        assert_eq!(normalizza_tag(""), None);
        assert!(registra("x y", "Boh", Direzione::Ltr, info(), &[]).is_err());
    }

    #[test]
    fn il_server_risponde_in_inglese() {
        let _g = lettura();
        let _p = Pulisci(&["da"]);
        assert_eq!(choose_server(None, Some("ja")), "en");
        assert_eq!(choose_server(None, None), choose(None, None));
        registra("da", "Dansk", Direzione::Ltr, info(), &ftl("lang-ui = Sprog\n")).unwrap();
        assert_eq!(choose_server(None, Some("da-DK,ja;q=0.5")), "da");
        assert_eq!(choose_server(Some("da"), None), "da");
        assert_eq!(choose_server(Some("ja"), None), "en");
        togli("da");
    }

    #[test]
    fn argomenti_non_validi_si_scartano_uno_per_uno() {
        let _g = lettura();
        let _p = Pulisci(&["fi"]);
        // `words-count` in italiano ha solo $n: $nuovo non c'è, il messaggio si scarta.
        let src = "words-count = { $nuovo } parole\nlang-ui = Sprog\nnon-esiste-in-italiano = x\n";
        let (completezza, avvisi) = analizza(&ftl(src));
        assert_eq!(avvisi.len(), 1, "{avvisi:?}");
        assert!(avvisi[0].contains("words-count"));
        assert!(completezza < 100);
        registra("fi", "Suomi", Direzione::Ltr, info(), &ftl(src)).unwrap();
        // Scartato: cade sull'italiano (nessun en sovrapposto: è l'incorporato che risponde).
        assert_eq!(tr_in("fi", "words-count", None), tr_in("en", "words-count", None));
        assert_eq!(tr_in("fi", "lang-ui", None), "Sprog");
        assert_eq!(tr_in("fi", "non-esiste-in-italiano", None), "non-esiste-in-italiano");
        let l = lingue().into_iter().find(|l| l.tag == "fi").unwrap();
        let p = l.pacchetto.unwrap();
        assert_eq!(p.avvisi.len(), 1);
        assert_eq!(p.completezza, completezza);
        togli("fi");
    }

    #[test]
    fn testi_per_la_pagina() {
        let _g = lettura();
        let _p = Pulisci(&["is"]);
        let file = vec![
            ("interfaccia.ftl".to_owned(), "lang-ui = Kieli\n".to_owned()),
            ("web.ftl".to_owned(), "words-count = { $n } sanaa\n".to_owned()),
            ("server.ftl".to_owned(), "store-locked-space = Lukittu\n".to_owned()),
        ];
        registra("is", "Íslenska", Direzione::Ltr, info(), &file).unwrap();
        let t = testi_frontend("is").unwrap();
        assert!(t.contains("lang-ui = Kieli") && t.contains("words-count"));
        assert!(!t.contains("Lukittu"));
        assert_eq!(testi_frontend("nessuna"), None);
        togli("is");
    }
}
