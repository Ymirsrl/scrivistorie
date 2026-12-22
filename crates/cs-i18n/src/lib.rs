//! The translations of the Scrivistorie interface, with [Fluent](https://projectfluent.org).
//! This crate is a dependency of `cs-web` and of the whole workspace: every crate writes the
//! messages it sends to the interface here, and the server and the desktop app use it to pick
//! and apply the user's language.
//!
//! The texts live in `locales/<language>/*.ftl`, shared by the server and the frontend: one
//! identifier per message, Italian as the reference. Other languages can be added while the
//! program runs, as language packages ([`pacchetto`], [`registro`]). A message a package lacks
//! is shown in English, then in Italian; one that exists nowhere is shown with its identifier.
//!
//! - `interfaccia.ftl`: the server's HTML pages (and the texts the frontend also needs);
//! - `web.ftl`: the frontend (`web/src`);
//! - `server.ftl`: the messages the crates send to the interface (errors, warnings, descriptions);
//! - `schema.ftl`: the names of the types, fields and relations of the standard schema.
//!
//! The language is that of the current request: the server sets it for the task serving the
//! request ([`with_lang`]) and carries it into the threads where the core works
//! ([`spawn_blocking`], or [`set_thread_lang`]); outside a request it is the
//! process language ([`set_process_lang`]), then Italian. In this way `cs-core` and the other crates write their messages with [`tr!`] in the language
//! of whoever will read them. [`choose`] implements the per-request selection (cookie, then
//! `Accept-Language`, then Italian).

pub mod html;
pub mod pacchetto;
mod zip_base;
pub mod registro;
pub use registro::*;

use std::cell::Cell;
use std::sync::LazyLock;

pub use fluent_bundle;
use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use unic_langid::LanguageIdentifier;

/// The languages built into the program: for each, the BCP 47 tag and the name written in the
/// language itself. The full list, with the installed packages, is [`lingue`].
pub const UI_LANGS: &[(&str, &str)] = &[("it", "Italiano"), ("en", "English")];
/// The reference language: the one of the messages the other languages lack.
pub const DEFAULT_LANG: &str = "it";

/// The messages shown to the page with formatting (`<kbd>`, `<strong>`, `<em>`, `<code>`):
/// the templates use the `t_html` filter for them and the frontend `tHtml`, which keep only
/// those tags ([`html::sanitize`]). Every other message is plain text.
pub const HTML_MESSAGES: &[&str] = &[
    "empty-link-hint",
    "export-package-note",
    "import-hint",
    "setup-lead",
    "setup-no-folder",
    "link-lead",
    "home-app-only",
    "home-step-1",
    "home-step-2-before",
    "home-step-3",
];

/// The message files of each language, embedded in the binary: `(language, [(file name,
/// text)])`. The language list matches [`UI_LANGS`]; a language without its files here would
/// have no messages at all.
pub const SOURCES: &[(&str, &[(&str, &str)])] = &[
    (
        "it",
        &[
            ("interfaccia.ftl", include_str!("../../../locales/it/interfaccia.ftl")),
            ("web.ftl", include_str!("../../../locales/it/web.ftl")),
            ("server.ftl", include_str!("../../../locales/it/server.ftl")),
            ("schema.ftl", include_str!("../../../locales/it/schema.ftl")),
        ],
    ),
    (
        "en",
        &[
            ("interfaccia.ftl", include_str!("../../../locales/en/interfaccia.ftl")),
            ("web.ftl", include_str!("../../../locales/en/web.ftl")),
            ("server.ftl", include_str!("../../../locales/en/server.ftl")),
            ("schema.ftl", include_str!("../../../locales/en/schema.ftl")),
        ],
    ),
];

/// A compiled Fluent bundle for one language.
pub(crate) type Bundle = FluentBundle<FluentResource>;

/// The compiled bundles, one per language in [`SOURCES`], built once at first use.
pub(crate) static BUNDLES: LazyLock<Vec<(&'static str, Bundle)>> = LazyLock::new(|| {
    SOURCES
        .iter()
        .map(|(lang, files)| {
            let id: LanguageIdentifier = lang.parse().expect("etichetta di lingua valida");
            let mut b = FluentBundle::new_concurrent(vec![id]);
            // Senza i segni di isolamento Unicode intorno agli argomenti.
            b.set_use_isolating(false);
            for (name, src) in *files {
                let res = FluentResource::try_new((*src).to_owned()).unwrap_or_else(|(res, errs)| {
                    tracing::warn!("{lang}/{name}: {} errori di sintassi", errs.len());
                    res
                });
                if let Err(errs) = b.add_resource(res) {
                    tracing::warn!("{lang}/{name}: {} messaggi ripetuti", errs.len());
                }
            }
            (*lang, b)
        })
        .collect()
});

// The language of the current asynchronous task, set with `with_lang` (and re-established
// around `spawn`). Each task sees its own value.
tokio::task_local! {
    static TASK_LANG: &'static str;
}

// The language of the current thread, set by `set_thread_lang` and around
// `spawn_blocking`; used where no task language applies (e.g. the sync work).
thread_local! {
    static THREAD_LANG: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// The process-wide language chosen with [`set_process_lang`] (`None`: none, so [`current`]
/// falls back to Italian).
static PROCESS_LANG: std::sync::RwLock<Option<&'static str>> = std::sync::RwLock::new(None);

/// The language of background work (the sync, messages arriving from the server): in the
/// single-person app it is the interface language, which the middleware sets on each request.
/// Silently ignores languages that are not available (see [`known`]).
pub fn set_process_lang(lang: &str) {
    if let Some(l) = known(lang) {
        *PROCESS_LANG.write().unwrap_or_else(|e| e.into_inner()) = Some(l);
    }
}

/// The interface language for the current work: the task's (the request), then the thread's,
/// then the process's, then Italian. Never fails and always returns one of the available
/// tags (a language removed meanwhile gives way to Italian).
pub fn current() -> &'static str {
    let process = || *PROCESS_LANG.read().unwrap_or_else(|e| e.into_inner());
    TASK_LANG
        .try_with(|l| *l)
        .ok()
        .or_else(|| THREAD_LANG.with(Cell::get))
        .or_else(process)
        .filter(|l| registro::disponibile(l))
        .unwrap_or(DEFAULT_LANG)
}

/// Runs the future `f` with the language `lang` as the task language: inside the future,
/// [`current`] and [`tr!`] resolve to `lang`, and the value is restored when it returns.
/// Use the static language returned by [`known`] or [`choose`].
pub async fn with_lang<F: std::future::Future>(lang: &'static str, f: F) -> F::Output {
    TASK_LANG.scope(lang, f).await
}

/// Sets the thread's language, for work outside a task (for example a synchronous callback)
/// or in a separate thread. `None` clears it, so [`current`] falls back to the process
/// language or Italian.
pub fn set_thread_lang(lang: Option<&'static str>) {
    THREAD_LANG.with(|l| l.set(lang));
}

/// Like `tokio::spawn`, but the task sees the language of the caller — work started from a
/// request produces messages in that request's language.
pub fn spawn<F>(f: F) -> tokio::task::JoinHandle<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    tokio::spawn(TASK_LANG.scope(current(), f))
}

/// Like `tokio::task::spawn_blocking`, but the closure sees the language of the caller: the
/// core's messages come out in the request's language. The thread's previous language is
/// restored when the closure ends.
pub fn spawn_blocking<F, R>(f: F) -> tokio::task::JoinHandle<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    let lang = current();
    tokio::task::spawn_blocking(move || {
        let before = THREAD_LANG.with(|l| l.replace(Some(lang)));
        let out = f();
        THREAD_LANG.with(|l| l.set(before));
        out
    })
}

/// A message (`id`, or `id.attribute`) in the language `lang`, or (see [`lookup`]) in the
/// languages that stand in for it; the identifier itself if it exists nowhere. Never fails.
pub fn tr_in(lang: &str, id: &str, args: Option<&FluentArgs>) -> String {
    lookup(lang, id, args).unwrap_or_else(|| id.to_owned())
}

/// Like [`tr_in`], but `None` if the message exists neither in `lang` nor in the languages that
/// stand in for it (English for a language added by a package, then Italian).
/// `id` may carry an attribute (`"words-count"` or `"msg.attr"`); `args` are the Fluent
/// arguments of the pattern.
pub fn lookup(lang: &str, id: &str, args: Option<&FluentArgs>) -> Option<String> {
    let (msg_id, attr) = match id.split_once('.') {
        Some((m, a)) => (m, Some(a)),
        None => (id, None),
    };
    registro::cerca(lang, msg_id, attr, args)
}

/// Come [`lookup`], ma solo con i testi incorporati (nessun pacchetto): `lang`, poi l'italiano.
/// Per confrontare con ciò che sta nei file, scritti con i testi incorporati (ad esempio i nomi
/// dello schema), anche quando un pacchetto `it` cambia un messaggio.
pub fn lookup_incorporato(lang: &str, id: &str, args: Option<&FluentArgs>) -> Option<String> {
    let (msg_id, attr) = match id.split_once('.') {
        Some((m, a)) => (m, Some(a)),
        None => (id, None),
    };
    let incorporata = |t: &str| BUNDLES.iter().find(|(l, _)| *l == t).map(|(_, b)| b);
    for b in incorporata(lang).into_iter().chain(incorporata(DEFAULT_LANG)) {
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

/// `true` if the message exists. Italian is enough to tell: the built-in languages have exactly
/// its messages, and a package cannot add others.
pub fn has(id: &str) -> bool {
    lookup(DEFAULT_LANG, id, None).is_some()
}

/// A message without arguments, in the current language. See also the [`tr!`] macro.
pub fn tr(id: &str) -> String {
    tr_in(current(), id, None)
}

/// A message with arguments, in the current language. See also the [`tr!`] macro.
pub fn tr_args(id: &str, args: &FluentArgs) -> String {
    tr_in(current(), id, Some(args))
}

/// `tr!("id")` or `tr!("id", nome = valore, …)`: a message in the current language. The
/// arguments can be anything printable (`Display`); an integer keeps its number, for the
/// plurals (`{ $n -> [one] … *[other] … }`), everything else becomes its text.
#[macro_export]
macro_rules! tr {
    ($id:expr) => {
        $crate::tr($id)
    };
    ($id:expr, $($k:ident = $v:expr),+ $(,)?) => {{
        let mut args = $crate::fluent_bundle::FluentArgs::new();
        $( args.set(stringify!($k), $crate::arg(&$v)); )+
        $crate::tr_args($id, &args)
    }};
}

/// An argument for [`tr!`]: the value's text, or a number if the value is an integer (so the
/// Fluent plural selection works). Integers are at most 15 digits and have no leading zeros
/// (`"007"` stays text).
pub fn arg<T: std::fmt::Display + ?Sized>(v: &T) -> FluentValue<'static> {
    let s = v.to_string();
    let digits = s.strip_prefix('-').unwrap_or(&s);
    let integer = !digits.is_empty() && digits.len() <= 15 && digits.bytes().all(|b| b.is_ascii_digit()) && (digits == "0" || !digits.starts_with('0'));
    match s.parse::<f64>() {
        Ok(n) if integer => FluentValue::from(n),
        _ => FluentValue::from(s),
    }
}

/// The month name (1–12, clamped) in the current language — the message `month-<n>` of the
/// current language.
pub fn month_name(month: u32) -> String {
    tr(&format!("month-{}", month.clamp(1, 12)))
}

/// The month names of every language, lowercased, with their number: used to read dates
/// written in any language (e.g. from user text).
pub fn all_month_names() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    for l in lingue() {
        for m in 1..=12 {
            out.push((m, tr_in(l.tag, &format!("month-{m}"), None).to_lowercase()));
        }
    }
    out
}

/// A full date in the current language: «3 marzo 1952», «March 1952». `day` and `month` are
/// optional (a date may have only the year, or the year and the month); without a month only
/// the year is returned.
pub fn long_date(year: &str, month: Option<u32>, day: Option<u32>) -> String {
    match (month, day) {
        (Some(m), Some(d)) => tr!("date-dmy", d = d, month = month_name(m), y = year),
        (Some(m), None) => tr!("date-my", month = month_name(m), y = year),
        _ => year.to_owned(),
    }
}

/// The interface language for a request: the chosen one (the cookie), otherwise the first of
/// the browser's languages (parsed from `Accept-Language`, giving priority to the `q` weights
/// and, on equal weights, to the order written) that the interface has, otherwise Italian.
pub fn choose(cookie: Option<&str>, accept_language: Option<&str>) -> &'static str {
    scegli(cookie, accept_language).unwrap_or(DEFAULT_LANG)
}

/// La lingua scelta dal cookie o, in sua mancanza, da `Accept-Language`; `None` se nessuna
/// delle due ne indica una disponibile.
fn scegli(cookie: Option<&str>, accept_language: Option<&str>) -> Option<&'static str> {
    if let Some(l) = cookie.and_then(known) {
        return Some(l);
    }
    // In ordine di preferenza (`q`), a parità nell'ordine scritto.
    let mut prefs: Vec<(f32, usize, &str)> = accept_language?
        .split(',')
        .enumerate()
        .filter_map(|(i, part)| {
            let mut it = part.split(';');
            let tag = it.next()?.trim();
            let q = it.find_map(|p| p.trim().strip_prefix("q=")).and_then(|q| q.trim().parse::<f32>().ok()).unwrap_or(1.0);
            (!tag.is_empty() && q > 0.0).then_some((q, i, tag))
        })
        .collect();
    prefs.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    prefs.iter().find_map(|(_, _, t)| known(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Language selection honours the cookie first, then the browser's `Accept-Language`
    /// (with its `q` weights), then the default.
    #[test]
    fn scelta_della_lingua() {
        let _g = crate::registro::tests::lettura();
        assert_eq!(choose(None, None), "it");
        assert_eq!(choose(Some("en"), Some("it-IT,it;q=0.9")), "en");
        assert_eq!(choose(Some("xx"), Some("en-GB,en;q=0.9")), "en");
        assert_eq!(choose(None, Some("de-DE,de;q=0.9,en;q=0.8,it;q=0.7")), "en");
        assert_eq!(choose(None, Some("it;q=0.5, en;q=0.9")), "en");
        assert_eq!(choose(None, Some("fr, de")), "it");
    }

    /// The task and thread languages follow `with_lang`/`spawn_blocking` and revert afterwards.
    #[tokio::test]
    // La guardia di isolamento resta tenuta di proposito: il runtime della prova ha un solo thread.
    #[allow(clippy::await_holding_lock)]
    async fn lingua_del_task_e_dei_thread() {
        let _g = crate::registro::tests::lettura();
        assert_eq!(current(), "it");
        let (task, thread) = with_lang("en", async { (current(), spawn_blocking(current).await.unwrap()) }).await;
        assert_eq!((task, thread), ("en", "en"));
        assert_eq!(spawn_blocking(current).await.unwrap(), "it", "il thread torna com'era");
        set_thread_lang(Some("en"));
        assert_eq!(current(), "en");
        set_thread_lang(None);
    }

    /// Messages translate per language, fall back to Italian, and integer arguments keep their
    /// number for plurals.
    #[tokio::test]
    // La guardia di isolamento resta tenuta di proposito: il runtime della prova ha un solo thread.
    #[allow(clippy::await_holding_lock)]
    async fn messaggi_e_ripiego_sull_italiano() {
        let _g = crate::registro::tests::lettura();
        assert_eq!(tr_in("en", "lang-ui", None), "Interface language");
        assert_eq!(tr_in("it", "lang-ui", None), "Lingua dell'interfaccia");
        assert_eq!(tr_in("xx", "lang-ui", None), "Lingua dell'interfaccia");
        assert_eq!(tr_in("en", "manca-del-tutto", None), "manca-del-tutto");
        let en = with_lang("en", async { crate::tr!("words-count", n = 1) }).await;
        assert_eq!(arg("007"), FluentValue::from("007"));
        assert_eq!(arg(&std::path::Path::new("/a").display()), FluentValue::from("/a"));
        assert_eq!(en, "1 word");
        let it = with_lang("it", async { crate::tr!("words-count", n = 3) }).await;
        assert_eq!(it, "3 parole");
    }

    /// The message ids (with attributes) of a Fluent source.
    fn keys(src: &str, name: &str) -> Vec<String> {
        let res = FluentResource::try_new(src.to_owned()).unwrap_or_else(|(_, e)| panic!("{name}: {e:?}"));
        let mut out = Vec::new();
        for entry in res.entries() {
            if let fluent_syntax::ast::Entry::Message(m) = entry {
                out.push(m.id.name.to_owned());
                for a in &m.attributes {
                    out.push(format!("{}.{}", m.id.name, a.id.name));
                }
            }
        }
        out
    }

    /// Each file of each language has exactly the Italian messages: no message is missing or
    /// extra, no syntax errors, no repeated identifiers.
    #[test]
    fn le_lingue_hanno_gli_stessi_messaggi() {
        let _g = crate::registro::tests::lettura();
        let mut all = std::collections::HashSet::new();
        for (name, src) in SOURCES[0].1 {
            for k in keys(src, &format!("it/{name}")) {
                assert!(all.insert(k.clone()), "it/{name}: «{k}» ripetuto");
            }
        }
        for (lang, files) in &SOURCES[1..] {
            for ((name, src), (_, it_src)) in files.iter().zip(SOURCES[0].1) {
                let mut it = keys(it_src, name);
                let mut other = keys(src, &format!("{lang}/{name}"));
                it.sort();
                other.sort();
                let missing: Vec<_> = it.iter().filter(|k| !other.contains(k)).collect();
                let extra: Vec<_> = other.iter().filter(|k| !it.contains(k)).collect();
                assert!(missing.is_empty() && extra.is_empty(), "{lang}/{name}: mancano {missing:?}, in più {extra:?}");
            }
        }
    }

    /// A translation uses only arguments the Italian message has (a `{ $nome }` misspelled in
    /// English would show only when exercised); it may omit some (a plural English doesn't
    /// need).
    #[test]
    fn gli_argomenti_coincidono() {
        let _g = crate::registro::tests::lettura();
        for (lang, files) in &SOURCES[1..] {
            let file: Vec<(String, String)> = files.iter().map(|(n, s)| ((*n).to_owned(), (*s).to_owned())).collect();
            let (completezza, avvisi) = analizza(&file);
            assert!(avvisi.is_empty(), "{lang}: {avvisi:?}");
            assert_eq!(completezza, 100, "{lang}");
        }
    }
}
