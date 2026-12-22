use super::*;

/// A small Italian dictionary: «albero» (also «alberi», «l'albero»), «notte», «città».
const AFF: &str = "SET UTF-8\nTRY aeioulnrstcdmpbgfvhzqà\nPFX L Y 1\nPFX L 0 l' .\nSFX S Y 1\nSFX S o i o\n";
/// The word list (with affix flags) matching [`AFF`].
const DIC: &str = "6\nalbero/LS\nnotte\nghiaione\ncittà\nperché\npo'\n";

/// A `Speller` with the small built-in Italian dictionary installed for tests.
fn speller(dir: &Path) -> Speller {
    let s = Speller::new(dir.join("app")).with_system_dirs(vec![dir.join("sistema")]);
    s.install("it_IT", AFF.as_bytes(), DIC.as_bytes()).unwrap();
    s
}

/// The misspelled slices of `text` as strings (test helper).
///
/// Checks `text` for `user` in Italian and decodes the UTF-16 miss ranges back to strings.
fn misses(s: &Speller, user: Uuid, text: &str) -> Vec<String> {
    let c = s.check(user, "it", &[text.to_owned()]);
    let units: Vec<u16> = text.encode_utf16().collect();
    c.misses[0].iter().map(|m| String::from_utf16(&units[m.start..m.end]).unwrap()).collect()
}

/// Each language maps to valid dictionary names, and the catalogue has none invalid.
#[test]
fn nomi_dei_dizionari_per_le_lingue() {
    assert_eq!(candidates("it"), ["it_IT", "it"]);
    assert_eq!(candidates("en-GB"), ["en_GB", "en_US", "en"]);
    assert_eq!(candidates("en"), ["en_US", "en_GB", "en"]);
    assert_eq!(candidates("en-AU"), ["en_AU", "en_US", "en_GB", "en"]);
    assert_eq!(candidates("sr-Latn-RS"), ["sr_RS", "sr"]);
    assert_eq!(candidates("es-419"), ["es_419", "es_ES", "es"]);
    assert!(candidates("").is_empty() && candidates("1234").is_empty() && candidates("it it").is_empty());
    assert!(valid_name("it_IT") && valid_name("sr-Latn") && !valid_name("../it") && !valid_name("a b"));
    // Il catalogo: nomi validi e senza doppioni.
    let mut names: Vec<&str> = LIBREOFFICE.iter().map(|d| d.name).collect();
    assert!(names.iter().all(|n| valid_name(n)));
    names.sort();
    names.dedup();
    assert_eq!(names.len(), LIBREOFFICE.len());
}

/// Missed words and suggestions across apostrophes, capitals, hyphens, quotes,
/// the personal dictionary and missing dictionaries.
#[test]
fn parole_sbagliate_e_suggerimenti() {
    let tmp = tempfile::tempdir().unwrap();
    let s = speller(tmp.path());
    let me = Uuid::now_v7();
    assert_eq!(misses(&s, me, "Il ghiaione e l'albero di notte"), ["Il", "e", "di"]);
    // Apostrofo tipografico, maiuscola a inizio frase, apostrofo finale, trattino, virgolette.
    assert_eq!(misses(&s, me, "L’albero, po' città-notte 'notte'"), Vec::<String>::new());
    assert_eq!(misses(&s, me, "alberi albera citta perche"), ["albera", "citta", "perche"]);
    let sug = s.suggest("it", "citta", 5);
    assert!(sug.contains(&"città".to_owned()), "{sug:?}");
    assert_eq!(s.suggest("it", "l’alberro", 3).first().map(String::as_str), Some("l’albero"));
    // Senza dizionario per la lingua: niente da segnare, e si dice.
    let c = s.check(me, "fr", &["n'importe quoi".into()]);
    assert_eq!((c.dictionary, c.misses), (None, vec![vec![]]));
    assert_eq!(s.check(me, "it-CH", &["notte".into()]).dictionary.as_deref(), Some("it_IT"));
}

/// Personal words are per-user, survive a restart, and are removed on request.
#[test]
fn dizionario_personale() {
    let tmp = tempfile::tempdir().unwrap();
    let s = speller(tmp.path());
    let (me, altro) = (Uuid::now_v7(), Uuid::now_v7());
    s.set_word(me, "Grigna", true).unwrap();
    s.set_word(me, "rifugista", true).unwrap();
    assert_eq!(misses(&s, me, "la Grigna e il rifugista Rifugista grigna"), ["la", "e", "il", "grigna"]);
    assert_eq!(misses(&s, altro, "Grigna"), ["Grigna"], "le parole sono di chi le aggiunge");
    // Restano dopo un riavvio; si tolgono.
    let s2 = Speller::new(tmp.path().join("app")).with_system_dirs(vec![]);
    assert!(s2.personal(me).contains("Grigna"));
    s2.set_word(me, "Grigna", false).unwrap();
    assert_eq!(*s2.personal(me), BTreeSet::from(["rifugista".to_owned()]));
    assert!(s2.set_word(me, "due parole", true).is_err());
    assert!(s2.set_word(me, "  ", true).is_err());
}

/// System dictionaries are read (ISO-8859-1 included), the app dictionary wins over the
/// system one, and uninstall falls back to it.
#[test]
fn dizionari_dell_app_e_del_sistema() {
    let tmp = tempfile::tempdir().unwrap();
    let sistema = tmp.path().join("sistema");
    std::fs::create_dir_all(&sistema).unwrap();
    // Nel sistema un dizionario tedesco in ISO-8859-1 («Straße»).
    let aff = b"SET ISO8859-1\nTRY esianrtolcdugmphbyfvkwz\n".to_vec();
    let mut dic = b"2\nStra".to_vec();
    dic.push(0xDF);
    dic.extend_from_slice(b"e\nNacht\n");
    std::fs::write(sistema.join("de_DE.aff"), aff).unwrap();
    std::fs::write(sistema.join("de_DE.dic"), dic).unwrap();
    // E un italiano diverso da quello dell'app: vale quello dell'app.
    std::fs::write(sistema.join("it_IT.aff"), "SET UTF-8\n").unwrap();
    std::fs::write(sistema.join("it_IT.dic"), "1\nsoltanto\n").unwrap();
    let s = speller(tmp.path());
    let me = Uuid::now_v7();
    let c = s.check(me, "de", &["Straße bei Nacht".into()]);
    assert_eq!(c.dictionary.as_deref(), Some("de_DE"));
    assert_eq!(c.misses[0], [Miss { start: 7, end: 10 }]);
    assert_eq!(s.dictionary("de").unwrap().source, Source::System);
    assert_eq!(misses(&s, me, "notte soltanto"), ["soltanto"]);
    assert_eq!(
        s.available(),
        [Available { name: "it_IT".into(), source: Source::App }, Available { name: "de_DE".into(), source: Source::System }]
    );
    // Nomi con cartelle no; togliere il dizionario dell'app fa usare quello del sistema.
    assert!(s.install("../fuori", AFF.as_bytes(), DIC.as_bytes()).is_err());
    s.uninstall("it_IT").unwrap();
    assert_eq!(misses(&s, me, "notte soltanto"), ["notte"]);
}

/// With the real Italian dictionary, if installed (`/usr/share/hunspell/it_IT`).
#[test]
fn italiano_vero_se_installato() {
    let dir = Path::new("/usr/share/hunspell");
    if !dir.join("it_IT.dic").is_file() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let s = Speller::new(tmp.path()).with_system_dirs(vec![dir.into()]);
    let me = Uuid::nil();
    let c = s.check(me, "it", &["Il ghiaione si mose di notte, l'albero dell'erba: un po' più su, nel rifuggio.".into()]);
    let text: Vec<u16> = "Il ghiaione si mose di notte, l'albero dell'erba: un po' più su, nel rifuggio.".encode_utf16().collect();
    let bad: Vec<String> = c.misses[0].iter().map(|m| String::from_utf16(&text[m.start..m.end]).unwrap()).collect();
    assert_eq!(bad, ["mose", "rifuggio"]);
}
