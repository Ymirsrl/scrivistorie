//! Le traduzioni dell'interfaccia (`docs/lingua.md`), con [Fluent](https://projectfluent.org).
//!
//! I testi stanno nei file `locales/<lingua>/*.ftl`, comuni al server (questo modulo, per i
//! modelli HTML) e al frontend (`web/src/i18n.js`): un identificativo per messaggio, l'italiano
//! è il riferimento. Un messaggio che una lingua non ha si mostra in italiano.
//!
//! La lingua dell'interfaccia si sceglie dal menu Vista (cookie `cs_lang`); senza scelta, quella
//! del browser (`Accept-Language`, che nell'app è quella del sistema), altrimenti l'italiano. Non
//! è la lingua dei testi (il campo `lingua` degli elementi, `cs_core::lingua`).
//!
//! Il middleware [`middleware`] fissa la lingua per la richiesta; i modelli la usano col filtro
//! `t` (`{{ "menu-file"|t }}`), il codice Rust con la funzione `tr` e la macro `tr!` di
//! `cs_i18n`.

use std::fmt::Display;

use axum::extract::{Request, State};
use axum::http::header;
use axum::middleware::Next;
use axum::response::Response;
pub use cs_i18n::*;
use fluent_bundle::FluentArgs;

/// The cookie of the chosen interface language.
pub const LANG_COOKIE: &str = "cs_lang";

/// The value of a named cookie on the request, if present.
///
/// Scans every `Cookie` header and splits it into `name=value` pairs; the first value for
/// `name` wins. The lifetime is tied to the request.
fn cookie_value<'a>(req: &'a Request, name: &str) -> Option<&'a str> {
    req.headers().get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|c| {
        let (k, v) = c.trim().split_once('=')?;
        (k == name).then_some(v)
    })
}

/// Fixes the interface language for the request.
///
/// Picks the language from the [`LANG_COOKIE`] cookie, then from `Accept-Language` (in the
/// app, the system language), else Italian (on the server, English when a language was asked
/// for and none is available: [`choose_server`]), and runs the rest of the request with it. In
/// the single-person app (without accounts) the chosen language is also set as the process
/// language, so the background work (sync and messages from the server) follows the window.
pub async fn middleware(State(st): State<crate::AppState>, req: Request, next: Next) -> Response {
    // Un cookie con una lingua che non c'è più (pacchetto tolto) vale come assente.
    let cookie = cookie_value(&req, LANG_COOKIE).filter(|c| known(c).is_some());
    let accept = req.headers().get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok());
    // Sul server chi chiede una lingua che non c'è legge in inglese, non in italiano.
    let lang = if st.users.is_some() { choose_server(cookie, accept) } else { choose(cookie, accept) };
    if st.users.is_none() && cookie.is_some() {
        set_process_lang(lang);
    }
    with_lang(lang, next.run(req)).await
}

/// The value of the `dir` attribute for the language `tag`: `ltr` or `rtl`.
pub fn dir_attr(tag: &str) -> &'static str {
    match direzione(tag) {
        Direzione::Rtl => "rtl",
        Direzione::Ltr => "ltr",
    }
}

/// Ciò che il frontend deve sapere della lingua dell'interfaccia, come JSON per un tag
/// `<script>`: `{ "tag", "fonti": { tag: testi .ftl }, "lingue": [[tag, nome], …] }`. Le fonti
/// sono i testi del pacchetto della lingua attuale, se c'è, e per una lingua aggiunta anche
/// quelli del pacchetto inglese (il ripiego), se c'è; `it` ed `en` senza pacchetti non ne hanno.
/// `<` è scritto come `\u003c`, come in `ui::schema_json`. Va in tutte le pagine che caricano
/// `app.js` o `captcha.js` (`base.html`, `plain.html`), col filtro `ui_texts`.
pub fn ui_texts() -> String {
    let lingue = cs_i18n::lingue();
    let tag = cs_i18n::current();
    let mut fonti = serde_json::Map::new();
    if let Some(t) = cs_i18n::testi_frontend(tag) {
        fonti.insert(tag.to_owned(), serde_json::Value::from(t));
    }
    let aggiunta = !cs_i18n::UI_LANGS.iter().any(|(l, _)| *l == tag);
    if aggiunta {
        if let Some(t) = cs_i18n::testi_frontend("en") {
            fonti.insert("en".to_owned(), serde_json::Value::from(t));
        }
    }
    let elenco: Vec<serde_json::Value> = lingue.iter().map(|l| serde_json::json!([l.tag, l.nome])).collect();
    serde_json::json!({ "tag": tag, "fonti": fonti, "lingue": elenco }).to_string().replace('<', "\\u003c")
}

/// The filters for the templates: `{{ "id"|t }}`, `{{ "id"|t1("nome", valore) }}`, and
/// `{{ ""|ui_lang }}` and `{{ ""|ui_dir }}` for the `lang` and `dir` attributes of the page.
pub mod filters {
    use super::*;
    use askama::Values;

    #[askama::filter_fn]
    /// Translates a message id: `{{ "id"|t }}`.
    ///
    /// Looks the id up in the current language; a message a language lacks falls back to
    /// Italian. Never fails (`askama::Result` is the filter contract).
    pub fn t(id: impl Display, _: &dyn Values) -> askama::Result<String> {
        Ok(tr(&id.to_string()))
    }

    #[askama::filter_fn]
    /// Translates a message that carries a little formatting: `{{ "id"|t_html }}`.
    ///
    /// Like [`t`](self::t), but the text is shown as HTML after [`cs_i18n::html::sanitize`]:
    /// everything is escaped except the allowed tags (`<kbd>`, `<strong>`, `<em>`, `<code>`),
    /// so a translation can never bring arbitrary HTML into the page. Only the messages in
    /// [`cs_i18n::HTML_MESSAGES`] are meant for it.
    pub fn t_html(id: impl Display, _: &dyn Values) -> askama::Result<askama::filters::Safe<String>> {
        Ok(askama::filters::Safe(cs_i18n::html::sanitize(&tr(&id.to_string()))))
    }

    #[askama::filter_fn]
    /// Translates a message id with one argument: `{{ "id"|t1("nome", valore) }}`.
    ///
    /// The argument keeps its numeric value when it parses as a number (so Fluent can use
    /// plurals), and becomes a string otherwise.
    pub fn t1<V: Display>(id: impl Display, _: &dyn Values, name: &str, value: V) -> askama::Result<String> {
        let mut args = FluentArgs::new();
        let value = value.to_string();
        // I numeri restano numeri, per i plurali.
        match value.parse::<f64>() {
            Ok(n) => args.set(name.to_string(), n),
            Err(_) => args.set(name.to_string(), value),
        }
        Ok(tr_args(&id.to_string(), &args))
    }

    #[askama::filter_fn]
    /// Translates a message id with two arguments.
    ///
    /// Like [`t1`](self::t1), with a second `(name, value)` pair.
    pub fn t2<V: Display, W: Display>(
        id: impl Display,
        _: &dyn Values,
        name: &str,
        value: V,
        name2: &str,
        value2: W,
    ) -> askama::Result<String> {
        let mut args = FluentArgs::new();
        for (k, v) in [(name.to_string(), value.to_string()), (name2.to_string(), value2.to_string())] {
            match v.parse::<f64>() {
                Ok(n) => args.set(k, n),
                Err(_) => args.set(k, v),
            }
        }
        Ok(tr_args(&id.to_string(), &args))
    }

    #[askama::filter_fn]
    /// The current interface language, for the page's `lang` attribute.
    ///
    /// Reads the language fixed for the request by [`super::middleware`].
    pub fn ui_lang(_s: impl Display, _: &dyn Values) -> askama::Result<&'static str> {
        Ok(current())
    }

    #[askama::filter_fn]
    /// The writing direction of the current interface language, for the page's `dir`
    /// attribute: `ltr` or `rtl`.
    pub fn ui_dir(_s: impl Display, _: &dyn Values) -> askama::Result<&'static str> {
        Ok(super::dir_attr(current()))
    }

    #[askama::filter_fn]
    /// I testi della lingua per il frontend ([`ui_texts`](super::ui_texts)), già con `<` in
    /// escape: `{{ ""|ui_texts }}` dentro `<script type="application/json" id="ui-texts">`.
    pub fn ui_texts(_s: impl Display, _: &dyn Values) -> askama::Result<askama::filters::Safe<String>> {
        Ok(askama::filters::Safe(super::ui_texts()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every message id used in the HTML templates, in the Rust code and in the frontend
    /// exists (in Italian, hence in every language: `cs-i18n` checks the languages match).
    #[test]
    fn i_messaggi_usati_esistono() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut used: Vec<(String, String)> = Vec::new();
        /// Collects the files under `dir` with one of the extensions into `out`, skipping
        /// the excluded directories.
        fn walk(dir: &std::path::Path, exts: &[&str], out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if !p.ends_with("node_modules") && !p.ends_with("target") && !p.ends_with("dist") && !p.ends_with("prototipi") {
                        walk(&p, exts, out);
                    }
                } else if exts.iter().any(|x| p.extension().is_some_and(|e| e == *x)) {
                    out.push(p);
                }
            }
        }
        let id = r#"([a-z][a-z0-9-]*(?:\.[a-z][a-z0-9-]*)?)"#;
        let pats: [(&str, &[&str], regex_lite::Regex); 3] = [
            ("crates/cs-web/templates", &["html"], regex_lite::Regex::new(&format!(r#""{id}"\s*\|\s*t[12]?\b"#)).unwrap()),
            ("crates", &["rs"], regex_lite::Regex::new(&format!(r#"\btr!\(\s*"{id}""#)).unwrap()),
            ("web/src", &["js"], regex_lite::Regex::new(&format!(r#"\b(?:t|tr)\(\s*'{id}'"#)).unwrap()),
        ];
        for (dir, exts, pat) in &pats {
            let mut files = Vec::new();
            walk(&root.join(dir), exts, &mut files);
            for p in files {
                // Gli esempi nella documentazione dei moduli delle traduzioni non contano.
                if p.file_stem().is_some_and(|s| s == "i18n") || p.ends_with("cs-i18n/src/lib.rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&p).unwrap();
                for c in pat.captures_iter(&text) {
                    used.push((p.file_name().unwrap().to_string_lossy().into_owned(), c[1].to_owned()));
                }
            }
        }
        assert!(used.len() > 100);
        let missing: Vec<_> = used.iter().filter(|(_, id)| !has(id)).collect();
        assert!(missing.is_empty(), "messaggi che locales/it non ha: {missing:?}");
    }

    /// `t_html` lascia i tag ammessi e fa l'escape del resto; `t` con l'escape di askama.
    #[test]
    fn t_html_non_lascia_passare_html_arbitrario() {
        use askama::Template;
        #[derive(Template)]
        #[template(source = r#"{{ "empty-link-hint"|t_html }}|{{ "schema-options-placeholder"|t }}"#, ext = "html")]
        struct Prova;
        let pagina = Prova.render().unwrap();
        assert!(pagina.contains("<kbd>[[</kbd>"), "{pagina}");
        assert_eq!(cs_i18n::html::sanitize("<img src=x onerror=alert(1)>"), "&lt;img src=x onerror=alert(1)&gt;");
        assert!(!pagina.contains("&amp;#10;"), "{pagina}");
    }
}
