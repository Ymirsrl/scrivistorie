use serde_json::json;

use crate::*;

/// A deterministic UUID with the given last digits, for the test fixtures.
///
/// Always uses the fixed prefix `01a1c000-0000-7000-8000-`, so ids are stable across fixtures
/// while still parsing as version-7 UUIDs.
fn uid(n: u32) -> String {
    format!("01a1c000-0000-7000-8000-{n:012x}")
}

/// The built-in core schema loads without warnings and with all the reserved types.
#[test]
fn il_nucleo_e_valido_e_completo() {
    let s = Schema::core();
    assert!(s.warnings().is_empty());
    let keys: Vec<&str> = s.types().iter().map(|t| t.key.as_str()).collect();
    for k in ["appunto", "progetto", "libro", "capitolo", "scena", "racconto", "articolo", "personaggio", "luogo", "oggetto", "commento"] {
        assert!(keys.contains(&k), "manca il tipo {k}");
    }
    assert_eq!(s.title_field("personaggio"), "nome");
    assert_eq!(s.title_field("oggetto"), "nome");
    assert_eq!(s.title_field("libro"), "titolo");
    assert_eq!(s.title_field("sconosciuto"), "titolo");
    assert_eq!(s.type_label("scena"), "Scena");
    assert_eq!(s.type_label("fazione"), "fazione");
    assert!(s.type_def("commento").unwrap().hidden);
    assert!(!s.creatable().any(|t| t.key == "commento"));
    // Figli proposti: i tipi delle relazioni strutturali, poi gli appunti.
    assert_eq!(s.children_of("libro"), ["capitolo", "racconto", "appunto"]);
    assert_eq!(s.children_of("luogo"), ["luogo", "appunto"]);
    assert_eq!(s.structural_between("libro", "capitolo").unwrap().key, "libro_capitolo");
    assert!(s.structural_between("progetto", "capitolo").is_none());
    // Relazioni trasversali: tutte molti a molti.
    let from_scena: Vec<&str> = s.relations_from("scena").map(|r| r.key.as_str()).collect();
    assert_eq!(from_scena, ["personaggi", "luogo", "oggetti", "collegamento"]);
    let to_oggetto: Vec<&str> = s.relations_to("oggetto").map(|r| r.inverse_label.as_str()).collect();
    assert_eq!(to_oggetto, ["Compare in", "Appartiene a", "Collegamenti"]);
    assert!(s.relations().iter().filter(|r| !r.structural).all(|r| r.cardinality == Cardinality::Many && r.inverse_cardinality == Cardinality::Many));
    // Gli id sono tutti diversi (lo garantisce il caricamento) e le chiavi del nucleo riservate.
    assert!(s.is_reserved("scena") && s.is_reserved("personaggi") && s.is_reserved("timeline"));
    assert!(!s.is_reserved("fazione"));
}

/// Keys derived from labels are ASCII, unique and under the length limit.
#[test]
fn chiavi_dal_nome() {
    let none = |_: &str| false;
    assert_eq!(key_from_label("Data di nascita", none), "data_di_nascita");
    assert_eq!(key_from_label("Città", none), "citta");
    assert_eq!(key_from_label("L'arma preferita!", none), "l_arma_preferita");
    assert_eq!(key_from_label("  ", none), "campo");
    assert_eq!(key_from_label("1984", none), "c_1984");
    assert_eq!(key_from_label("Motto", |k| k == "motto" || k == "motto_2"), "motto_3");
    let long = key_from_label(&"parola ".repeat(20), none);
    assert!(long.len() <= 40 && is_valid_user_key(&long), "{long}");
    assert!(is_valid_user_key("data_di_nascita"));
    assert!(!is_valid_user_key("Data") && !is_valid_user_key("1a") && !is_valid_user_key("a-b"));
    let s = Schema::core();
    assert_eq!(s.new_type_key("Scena"), "scena_2", "le chiavi del nucleo sono riservate");
    assert_eq!(s.new_field_key("personaggio", "Nome"), "nome_2");
    assert_eq!(s.new_field_key("personaggio", "Motto"), "motto");
}

/// A user-defined "fazione" type with three fields, as JSON.
///
/// A text `nome`, a text `motto` and a select `allineamento` with two options; used as the
/// "good" user file in the load tests.
fn fazione() -> String {
    json!({
        "format": 1, "id": uid(1), "key": "fazione", "label": "Fazione", "plural": "Fazioni",
        "fields": [
            { "id": uid(2), "key": "nome", "label": "Nome", "kind": "text" },
            { "id": uid(3), "key": "motto", "label": "Motto", "kind": "text" },
            { "id": uid(4), "key": "allineamento", "label": "Allineamento", "kind": "select",
              "options": [ { "id": uid(5), "key": "buona", "label": "Buona" }, { "id": uid(6), "key": "malvagia", "label": "Malvagia" } ] }
        ]
    })
    .to_string()
}

/// User types, extensions and relations load regardless of file order.
#[test]
fn schema_utente_tipi_estensioni_relazioni() {
    let membri = json!({ "format": 1, "id": uid(10), "key": "membri", "label": "Membri", "inverse_label": "Fa parte di",
                         "from": ["fazione"], "to": ["personaggio"] })
    .to_string();
    let ext = json!({ "format": 1, "id": uid(11), "extends": "personaggio",
                      "fields": [ { "id": uid(12), "key": "data_di_nascita", "label": "Data di nascita", "kind": "date" } ] })
    .to_string();
    let f = fazione();
    // L'ordine dei file non conta: la relazione e l'estensione possono venire prima del tipo.
    let files = [
        ("relations/a.json", membri.as_str()),
        ("types/0.json", ext.as_str()),
        (&*format!("types/{}.json", uid(1)), f.as_str()),
    ];
    let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (*a, *b)).collect();
    let s = Schema::load(&[], &files);
    let fz = s.type_def("fazione").expect("tipo dell'utente");
    assert_eq!((fz.level, fz.title_field.as_str(), fz.plural.as_str()), (Level::User, "nome", "Fazioni"));
    assert_eq!(fz.field("allineamento").unwrap().kind.options().len(), 2);
    let p = s.type_def("personaggio").unwrap();
    let last = p.fields.last().unwrap();
    assert_eq!((last.key.as_str(), last.level), ("data_di_nascita", Level::User));
    assert_eq!(s.relation("membri").unwrap().level, Level::User);
    // Avvisi: solo per i file con il nome che non è l'id.
    let msgs: Vec<String> = s.warnings().iter().map(|w| format!("{}: {}", w.source, w.message)).collect();
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(msgs[0].starts_with("types/0.json"));
}

/// Bad user files are skipped one by one; good ones still load.
#[test]
fn file_utente_sbagliati_saltati_uno_per_uno() {
    let bad = [
        ("types/a.json", "{ non è json".to_owned()),
        ("types/b.json", json!({"format": 1, "id": uid(20), "key": "scena", "label": "Mia scena", "fields": [{"id": uid(21), "key": "t", "label": "T", "kind": "text"}]}).to_string()),
        ("types/c.json", json!({"format": 1, "id": uid(22), "key": "Mio-Tipo", "label": "X", "fields": [{"id": uid(23), "key": "t", "label": "T", "kind": "text"}]}).to_string()),
        ("types/d.json", json!({"format": 1, "id": uid(24), "extends": "fantasma", "fields": []}).to_string()),
        ("types/e.json", json!({"format": 1, "id": uid(25), "extends": "scena", "fields": [{"id": uid(26), "key": "titolo", "label": "Titolo", "kind": "text"}]}).to_string()),
        ("types/f.json", json!({"format": 1, "id": uid(27), "extends": "scena", "label": "Sequenza"}).to_string()),
        ("types/g.json", json!({"format": 1, "id": uid(28), "key": "vuoto", "label": "Vuoto", "fields": [{"id": uid(29), "key": "n", "label": "N", "kind": "number"}]}).to_string()),
        ("types/h.json", json!({"format": 2, "id": uid(30), "key": "futuro", "label": "Futuro"}).to_string()),
        ("relations/i.json", json!({"format": 1, "id": uid(31), "key": "verso", "label": "Verso", "inverse_label": "Da", "from": ["scena"], "to": ["fantasma"]}).to_string()),
        ("relations/j.json", json!({"format": 1, "id": uid(32), "key": "amici", "label": "Amici", "inverse_label": "Amici", "from": ["personaggio"], "to": ["luogo"], "symmetric": true}).to_string()),
        // Un id già usato da un altro file.
        ("types/k.json", json!({"format": 1, "id": uid(20), "key": "doppio", "label": "Doppio", "fields": [{"id": uid(33), "key": "t", "label": "T", "kind": "text"}]}).to_string()),
    ];
    let good = fazione();
    let mut files: Vec<(&str, &str)> = bad.iter().map(|(n, t)| (*n, t.as_str())).collect();
    let good_name = format!("types/{}.json", uid(1));
    files.push((&good_name, &good));
    let s = Schema::load(&[], &files);
    assert!(s.type_def("fazione").is_some(), "il file buono si carica comunque");
    let skipped: Vec<&str> = s.warnings().iter().map(|w| w.source.as_str()).collect();
    assert_eq!(skipped, ["types/a.json", "types/b.json", "types/c.json", "types/g.json", "types/h.json", "types/k.json", "types/d.json", "types/e.json", "types/f.json", "relations/i.json", "relations/j.json"], "{:#?}", s.warnings());
    assert_eq!(s.type_def("scena").unwrap().label, "Scena");
    // L'id 20 non è stato preso da b.json (rifiutato), quindi k.json si carica (con l'avviso
    // sul nome del file, che non è il suo id).
    assert!(s.type_def("doppio").is_some());
    assert!(s.warnings().iter().any(|w| w.source == "types/k.json" && w.message.contains("dovrebbe chiamarsi")));
}

/// A standard package with the given version, types and relations, as JSON.
///
/// Wraps the pieces in the usual `format: 1` package shape, with `version` at the top and the
/// given `types` and `relations` arrays next to it.
fn package(version: u64, types: serde_json::Value, relations: serde_json::Value) -> String {
    json!({ "format": 1, "version": version, "types": types, "relations": relations }).to_string()
}

/// A standard package is checked; reserved keys, overridden fields and reserved lists are rejected.
#[test]
fn pacchetto_standard_e_contratto() {
    let ok = package(
        3,
        json!([
            { "format": 1, "id": uid(40), "label": "Evento", "plural": "Eventi",
              "fields": [ { "id": uid(41), "label": "Titolo", "kind": "text" } ] },
            { "format": 1, "id": uid(42), "extends": "scena", "label": "Sequenza", "field_labels": { "titolo": "Intestazione" },
              "fields": [ { "id": uid(43), "label": "Meteo", "kind": "text" } ] }
        ]),
        json!([]),
    );
    let s = Schema::load(&[("pacchetto.json", &ok)], &[]);
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
    assert_eq!(s.standard_version(), Some(3));
    // Nel pacchetto la chiave è l'id.
    let ev = s.type_def(&uid(40)).unwrap();
    assert_eq!((ev.level, ev.title_field.as_str()), (Level::Standard, uid(41).as_str()));
    let sc = s.type_def("scena").unwrap();
    assert_eq!((sc.label.as_str(), sc.field("titolo").unwrap().label.as_str()), ("Sequenza", "Intestazione"));
    assert_eq!(sc.fields.last().unwrap().key, uid(43));
    assert!(check_standard(&ok).is_ok());

    // Un pacchetto che usa una chiave del nucleo si rifiuta tutto, e si usa il precedente.
    let bad = package(4, json!([{ "format": 1, "id": uid(50), "key": "scena", "label": "Scena bis", "fields": [{ "id": uid(51), "label": "T", "kind": "text" }] }]), json!([]));
    let errors = check_standard(&bad).unwrap_err();
    assert!(errors[0].contains("riservata"), "{errors:?}");
    let s = Schema::load(&[("pacchetto.json", &bad), ("pacchetto.precedente.json", &ok)], &[]);
    assert_eq!(s.standard_version(), Some(3));
    assert_eq!(s.warnings().len(), 1);
    assert_eq!(s.warnings()[0].source, "pacchetto.json");
    // Una relazione di chiave `collegamento` (riservata al nucleo): rifiutata, tutto o niente.
    let rel = package(6, json!([]), json!([{ "format": 1, "id": uid(70), "key": "collegamento", "label": "Mio", "inverse_label": "Mio", "from": [], "to": [] }]));
    let errors = check_standard(&rel).unwrap_err();
    assert!(errors[0].contains("riservata"), "{errors:?}");
    // Un'estensione che ridefinisce un campo del nucleo: rifiutata.
    let clash = package(5, json!([{ "format": 1, "id": uid(60), "extends": "personaggio", "fields": [{ "id": uid(61), "key": "nome", "label": "Nome", "kind": "number" }] }]), json!([]));
    assert!(check_standard(&clash).is_err());
    // Le chiavi riservate sono solo del nucleo.
    let reserve = json!({ "format": 1, "version": 1, "reserved": ["x"], "types": [], "relations": [] }).to_string();
    assert!(check_standard(&reserve).is_err());
}

/// Loading from a schema directory picks up user files, the standard package and the previous one.
#[test]
fn caricamento_dalla_cartella() {
    let dir = tempfile::tempdir().unwrap();
    let user = uuid::Uuid::nil();
    let types = dir.path().join(format!("schema/users/{user}/types"));
    std::fs::create_dir_all(&types).unwrap();
    std::fs::write(types.join(format!("{}.json", uid(1))), fazione()).unwrap();
    std::fs::create_dir_all(dir.path().join("schema/standard")).unwrap();
    let pkg = package(7, json!([]), json!([]));
    std::fs::write(dir.path().join(STANDARD_FILE), &pkg).unwrap();
    let s = load_dir(dir.path(), user);
    assert!(s.type_def("fazione").is_some());
    assert_eq!(s.standard_version(), Some(7));
    // Il pacchetto valido resta come "precedente": se il prossimo è sbagliato si usa quello.
    assert_eq!(std::fs::read_to_string(dir.path().join(STANDARD_PREVIOUS_FILE)).unwrap(), pkg);
    std::fs::write(dir.path().join(STANDARD_FILE), "rotto").unwrap();
    let s = load_dir(dir.path(), user);
    assert_eq!(s.standard_version(), Some(7));
    assert_eq!(s.warnings().len(), 1);
    // Senza cartella dello schema: solo il nucleo.
    let empty = tempfile::tempdir().unwrap();
    let s = load_dir(empty.path(), user);
    assert!(s.warnings().is_empty() && s.standard_version().is_none());
}

mod valori {
    use super::*;
    use serde_json::{json, Value};

    /// A field kind built from the given extra JSON (merging it over a base field).
    ///
    /// Starts from the usual `id`/`key`/`label` base field and merges `j` (the `kind`, options,
    /// decimals, …) over it, then parses the result as a [`FieldDef`]. Panics if `j` is not an
    /// object.
    fn kind(j: Value) -> FieldKind {
        let f: FieldDef = serde_json::from_value(json!({"id": uid(900), "key": "k", "label": "K"}).as_object().unwrap().clone().into_iter().chain(j.as_object().unwrap().clone()).collect::<serde_json::Map<_, _>>().into()).unwrap();
        f.kind
    }
    /// Shortcut for `normalize_value`: the field kind and the value to normalize.
    fn n(k: &FieldKind, v: Value) -> Result<Option<Value>, String> {
        normalize_value(k, &v)
    }
    /// Shortcut for `parse_input` over a slice of strings.
    ///
    /// Turns the strings into a `Vec` (the shape the parser expects) and runs it.
    fn input(k: &FieldKind, s: &[&str]) -> Result<Option<Value>, String> {
        parse_input(k, &s.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>())
    }

    /// Text, numbers (Italian input) and booleans normalize as expected.
    #[test]
    fn testo_numero_si_no() {
        let text = kind(json!({"kind": "text"}));
        assert_eq!(n(&text, json!("  Anna \n Rossi ")).unwrap(), Some(json!("Anna Rossi")));
        assert_eq!(n(&text, json!("   ")).unwrap(), None);
        assert!(n(&text, json!(3)).is_err());
        let long = kind(json!({"kind": "long_text"}));
        assert_eq!(n(&long, json!(" Alta.\r\nParla poco. ")).unwrap(), Some(json!("Alta.\nParla poco.")));

        let eta = kind(json!({"kind": "number", "decimals": 0, "unit": "anni", "min": 0}));
        assert_eq!(n(&eta, json!(34.4)).unwrap(), Some(json!(34)));
        assert!(n(&eta, json!(-1)).is_err());
        assert!(n(&eta, json!("34")).is_err(), "via API serve un numero JSON");
        assert_eq!(input(&eta, &["34"]).unwrap(), Some(json!(34)));
        let alt = kind(json!({"kind": "number", "decimals": 2}));
        assert_eq!(input(&alt, &["1,72"]).unwrap(), Some(json!(1.72)));
        assert_eq!(input(&alt, &["1.72"]).unwrap(), Some(json!(1.72)));
        assert_eq!(input(&alt, &["12.500,5"]).unwrap(), Some(json!(12500.5)));
        assert_eq!(input(&alt, &[""]).unwrap(), None);
        assert!(input(&alt, &["tanti"]).is_err());
        assert_eq!(show_value(&alt, &json!(1.72)).text, "1,72");
        assert_eq!(display_value(&eta, &json!(12500)).unwrap(), "12.500 anni");

        let b = kind(json!({"kind": "boolean"}));
        assert_eq!(n(&b, json!(true)).unwrap(), Some(json!(true)));
        assert_eq!(n(&b, json!(false)).unwrap(), None, "no e non compilato sono la stessa cosa");
        assert_eq!(input(&b, &["on"]).unwrap(), Some(json!(true)));
        assert_eq!(input(&b, &[]).unwrap(), None);
    }

    /// Dates accept incomplete ISO forms and Italian handwritten dates.
    #[test]
    fn date_anche_incomplete() {
        let d = kind(json!({"kind": "date"}));
        assert_eq!(n(&d, json!("1952-03-03")).unwrap(), Some(json!("1952-03-03")));
        assert_eq!(n(&d, json!("1952-03")).unwrap(), Some(json!("1952-03")));
        assert_eq!(n(&d, json!("1952")).unwrap(), Some(json!("1952")));
        assert!(n(&d, json!("1952-02-30")).is_err());
        assert!(n(&d, json!("2024-02-29")).is_ok() && n(&d, json!("2023-02-29")).is_err());
        assert!(n(&d, json!("03/03/1952")).is_err(), "via API solo la forma ISO");
        for (written, iso) in [
            ("3/3/1952", "1952-03-03"),
            ("03.03.1952", "1952-03-03"),
            ("3 marzo 1952", "1952-03-03"),
            ("3 Mar 1952", "1952-03-03"),
            ("marzo 1952", "1952-03"),
            ("3/1952", "1952-03"),
            ("1952", "1952"),
            ("1952-03-03T10:00:00Z", "1952-03-03"),
        ] {
            assert_eq!(input(&d, &[written]).unwrap(), Some(json!(iso)), "{written}");
        }
        assert!(input(&d, &["31/2/1952"]).is_err());
        assert!(input(&d, &["ieri"]).is_err());
        assert_eq!(show_value(&d, &json!("1952-03-03")).text, "3 marzo 1952");
        assert_eq!(show_value(&d, &json!("1952-03")).text, "marzo 1952");
        // Ciò che si mostra si rilegge uguale.
        assert_eq!(input(&d, &["3 marzo 1952"]).unwrap(), Some(json!("1952-03-03")));
        // Un valore sbagliato nel file si mostra com'è, segnato.
        let shown = show_value(&d, &json!("primavera"));
        assert_eq!((shown.text.as_str(), shown.valid), ("primavera", false));
    }

    /// Selects, tags, URLs and images validate and display with labels.
    #[test]
    fn scelte_etichette_indirizzi_immagini() {
        let opts = json!([{ "id": uid(901), "key": "bozza", "label": "Prima stesura" },
                          { "id": uid(902), "key": "revisione", "label": "Revisione" },
                          { "id": uid(903), "key": "vecchia", "label": "Vecchia", "deprecated": true }]);
        let sel = kind(json!({"kind": "select", "options": opts}));
        assert_eq!(n(&sel, json!("revisione")).unwrap(), Some(json!("revisione")));
        assert!(n(&sel, json!("finito")).is_err());
        assert!(n(&sel, json!("vecchia")).is_err());
        assert_eq!(display_value(&sel, &json!("bozza")).unwrap(), "Prima stesura");
        let multi = kind(json!({"kind": "multi_select", "options": opts}));
        assert_eq!(n(&multi, json!(["revisione", "bozza", "bozza"])).unwrap(), Some(json!(["bozza", "revisione"])));
        assert_eq!(n(&multi, json!("bozza")).unwrap(), Some(json!(["bozza"])), "da select a multi_select");
        assert_eq!(input(&multi, &["revisione", "bozza"]).unwrap(), Some(json!(["bozza", "revisione"])));
        assert_eq!(input(&multi, &[]).unwrap(), None);
        assert_eq!(display_value(&multi, &json!(["bozza", "revisione"])).unwrap(), "Prima stesura, Revisione");

        let t = kind(json!({"kind": "tags"}));
        assert_eq!(input(&t, &["perdono, Montagna, montagna ,  "]).unwrap(), Some(json!(["perdono", "Montagna"])));
        assert_eq!(n(&t, json!(["a", "A", "b"])).unwrap(), Some(json!(["a", "b"])));
        assert_eq!(show_value(&t, &json!(["a", "b"])).text, "a, b");

        let u = kind(json!({"kind": "url"}));
        assert_eq!(n(&u, json!("example.org/x")).unwrap(), Some(json!("https://example.org/x")));
        assert_eq!(n(&u, json!("mailto:a@b.it")).unwrap(), Some(json!("mailto:a@b.it")));
        assert!(n(&u, json!("non un indirizzo")).is_err());
        assert!(n(&u, json!("ftp://x")).is_err());

        let img = kind(json!({"kind": "image"}));
        let src = format!("media/{}.jpg", "a".repeat(32));
        assert_eq!(n(&img, json!(src)).unwrap(), Some(json!(src)));
        assert!(n(&img, json!("Pictures/x.jpg")).is_err());
        assert_eq!(n(&img, Value::Null).unwrap(), None);
    }
}

/// Package upgrades only allow additions and widenings; removals and shrinkings are rejected.
#[test]
fn nuova_versione_del_pacchetto_solo_aggiunte() {
    let types = |extra: serde_json::Value| {
        let mut list = vec![json!({ "format": 1, "id": uid(50), "label": "Evento",
            "fields": [
                { "id": uid(51), "label": "Titolo", "kind": "text" },
                { "id": uid(52), "label": "Fase", "kind": "select", "options": [ { "id": uid(53), "key": "bozza", "label": "Bozza" } ] },
                { "id": uid(54), "label": "Durata", "kind": "number", "decimals": 1 }
            ] })];
        if let serde_json::Value::Array(more) = extra {
            list.extend(more);
        }
        serde_json::Value::Array(list)
    };
    let rel = json!([{ "format": 1, "id": uid(60), "label": "Testimoni", "inverse_label": "Testimone di", "from": [uid(50)], "to": ["personaggio"], "inverse_cardinality": "one" }]);
    let pkg = |v: u64, t: serde_json::Value, r: serde_json::Value| -> Package { serde_json::from_str(&package(v, t, r)).unwrap() };
    let old = pkg(1, types(json!([])), rel.clone());

    // Aggiunte e allargamenti: ammessi.
    let mut grown: serde_json::Value = serde_json::from_str(&package(2, types(json!([{ "format": 1, "id": uid(55), "label": "Luogo storico", "fields": [ { "id": uid(56), "label": "Nome", "kind": "text" } ] }])), rel.clone())).unwrap();
    let fields = &mut grown["types"][0]["fields"];
    fields[0]["kind"] = json!("long_text");
    fields[1]["kind"] = json!("multi_select");
    fields[1]["options"].as_array_mut().unwrap().push(json!({ "id": uid(57), "key": "finale", "label": "Finale" }));
    fields[2]["decimals"] = json!(2);
    grown["relations"][0]["to"] = json!(["personaggio", "luogo"]);
    grown["relations"][0]["inverse_cardinality"] = json!("many");
    let grown: Package = serde_json::from_value(grown).unwrap();
    assert_eq!(check_upgrade(&old, &grown), Vec::<String>::new());

    // Versione che non cresce; tipo, campo, opzione, relazione tolti; genere cambiato; limiti ristretti.
    let same = pkg(1, types(json!([])), rel.clone());
    assert!(check_upgrade(&old, &same)[0].contains("la versione deve crescere"));
    let mut broken: serde_json::Value = serde_json::from_str(&package(3, types(json!([])), rel)).unwrap();
    let fields = &mut broken["types"][0]["fields"];
    fields[0]["kind"] = json!("number");
    fields[1]["options"] = json!([]);
    fields[2]["decimals"] = json!(0);
    fields.as_array_mut().unwrap().remove(0);
    broken["relations"][0]["to"] = json!([]);
    broken["relations"][0]["from"] = json!(["scena"]);
    broken["relations"][0]["cardinality"] = json!("one");
    let broken: Package = serde_json::from_value(broken).unwrap();
    let errors = check_upgrade(&old, &broken);
    let text = errors.join("\n");
    for want in ["manca il campo «Titolo»", "perde l'opzione «Bozza»", "«Durata» cambia genere", "ammette meno tipi di partenza", "passa da molti a uno"] {
        assert!(text.contains(want), "manca «{want}» in:\n{text}");
    }
    assert!(!text.contains("tipi di arrivo"), "da elenco a qualsiasi tipo è un allargamento:\n{text}");
    let gone = pkg(4, json!([]), json!([]));
    let text = check_upgrade(&old, &gone).join("\n");
    assert!(text.contains("manca il tipo «") && text.contains("manca la relazione «Testimoni»"), "{text}");
}

/// Il nucleo ha il collegamento: simmetrico, fra tipi qualsiasi, molti a molti.
#[test]
fn nucleo_ha_il_collegamento() {
    let s = Schema::core();
    let r = s.relation(REL_COLLEGAMENTO).expect("il nucleo dichiara il collegamento");
    assert_eq!(r.key, "collegamento");
    assert!(r.symmetric && !r.structural);
    assert!(r.from.is_empty() && r.to.is_empty());
    assert_eq!((r.cardinality, r.inverse_cardinality), (Cardinality::Many, Cardinality::Many));
    for t in ["scena", "personaggio", "appunto"] {
        assert!(r.allows_from(t) && r.allows_to(t), "{t}");
    }
    assert_eq!(r.label, "Collegamenti");
    assert!(s.is_reserved("collegamento"));
}

/// Una relazione dell'utente con la chiave `collegamento` urta la chiave riservata del nucleo
/// (come ogni altra): il file è saltato con un avviso, il nucleo resta e il caricamento va avanti.
#[test]
fn chiave_collegamento_dell_utente() {
    let rel = json!({"format": 1, "id": uid(40), "key": "collegamento", "label": "Mio", "inverse_label": "Mio", "from": ["scena"], "to": ["scena"]}).to_string();
    let good = fazione();
    let good_name = format!("types/{}.json", uid(1));
    let s = Schema::load(&[], &[("relations/mia.json", &rel), (&good_name, &good)]);
    assert!(s.type_def("fazione").is_some());
    let w: Vec<&str> = s.warnings().iter().map(|w| w.source.as_str()).collect();
    assert_eq!(w, ["relations/mia.json"], "{:#?}", s.warnings());
    let r = s.relation("collegamento").unwrap();
    assert_eq!(r.label, "Collegamenti");
    assert!(r.symmetric);
    assert_eq!(s.relations().iter().filter(|r| r.key == "collegamento").count(), 1);
}
