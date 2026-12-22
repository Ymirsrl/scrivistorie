//! I nomi dello schema tradotti con i pacchetti di lingua (docs/lingua.md): un pacchetto `it`
//! non ferma la traduzione nelle altre lingue, e un pacchetto cambiato si vede subito.
//! Binario a parte: le prove cambiano il registro delle lingue, che è uno per processo.

use cs_core::{AllowAll, Core};
use cs_i18n::{Direzione, InfoPacchetto};
use cs_model::Uuid;

fn registra(tag: &str, schema_ftl: &str) {
    cs_i18n::registra(tag, "Prova", Direzione::Ltr, InfoPacchetto::default(), &[("schema.ftl".to_owned(), schema_ftl.to_owned())]).unwrap();
}

/// Un pacchetto `it` che cambia il nome di un tipo: i file hanno ancora il nome italiano
/// incorporato, e in inglese il tipo resta tradotto.
#[test]
fn un_pacchetto_it_non_ferma_la_traduzione_dello_schema() {
    let dir = tempfile::tempdir().unwrap();
    let schema = cs_schema::load_dir(dir.path(), Uuid::nil());
    assert_eq!(schema.type_def("capitolo").unwrap().label, "Capitolo");
    registra("it", "schema-type-capitolo = Capitolo del libro\n");
    let en = schema.localized("en");
    cs_i18n::togli("it");
    assert_eq!(en.type_def("capitolo").unwrap().label, "Chapter");
}

/// La copia tradotta in cache si rifà quando il pacchetto della lingua cambia.
#[test]
fn lo_schema_tradotto_segue_il_pacchetto_aggiornato() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("dati"), Box::new(AllowAll)).unwrap();
    registra("qzs", "schema-type-capitolo = Kapitel\n");
    cs_i18n::set_thread_lang(cs_i18n::known("qzs"));
    assert_eq!(core.schema_of(Uuid::nil()).type_def("capitolo").unwrap().label, "Kapitel");
    registra("qzs", "schema-type-capitolo = Kapitel neu\n");
    let dopo = core.schema_of(Uuid::nil()).type_def("capitolo").unwrap().label.clone();
    cs_i18n::set_thread_lang(None);
    cs_i18n::togli("qzs");
    assert_eq!(dopo, "Kapitel neu");
}
