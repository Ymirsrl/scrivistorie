//! Valori dei campi tipizzati: controllo e forma canonica (per le scritture via API), lettura
//! di ciò che si scrive nel pannello (testo all'italiana) e visualizzazione.
//!
//! Regola comune: un valore vuoto è un campo assente (`Ok(None)`).

use serde_json::{Number, Value};

use crate::def::FieldKind;

/// Checks a JSON value for a field and brings it to canonical form, following the field's
/// kind: text is trimmed and whitespace collapsed, numbers are rounded against the field's
/// `decimals`/`min`/`max`, option keys and ISO dates are validated, and arrays and story
/// dates are written in their canonical shape.
///
/// Returns `Ok(None)` when the value is empty (the caller should remove the field from the
/// object); `Err(reason)` with a localized message when the value is not acceptable. A JSON
/// `null` always collapses to `Ok(None)`.
pub fn normalize_value(kind: &FieldKind, v: &Value) -> Result<Option<Value>, String> {
    if v.is_null() {
        return Ok(None);
    }
    match kind {
        FieldKind::Aliases if v.is_array() => {
            let items: Vec<Value> = v
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().map(str::trim).filter(|s| !s.is_empty()).map(Value::from))
                .collect();
            Ok((!items.is_empty()).then_some(Value::Array(items)))
        }
        FieldKind::Text | FieldKind::Aliases => {
            let s = v.as_str().ok_or(cs_i18n::tr!("schema-serve-testo"))?;
            let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
            Ok((!s.is_empty()).then(|| Value::from(s)))
        }
        FieldKind::LongText => {
            let s = v.as_str().ok_or(cs_i18n::tr!("schema-serve-testo"))?.replace("\r\n", "\n");
            let s = s.trim();
            Ok((!s.is_empty()).then(|| Value::from(s)))
        }
        FieldKind::Number { decimals, min, max, .. } => {
            let n = v.as_f64().filter(|n| n.is_finite()).ok_or(cs_i18n::tr!("schema-serve-numero"))?;
            number(n, *decimals, *min, *max).map(Some)
        }
        FieldKind::Boolean => match v {
            Value::Bool(true) => Ok(Some(Value::Bool(true))),
            Value::Bool(false) => Ok(None),
            _ => Err(cs_i18n::tr!("schema-serve-si-no-true-false")),
        },
        FieldKind::Date => {
            let s = v.as_str().ok_or(cs_i18n::tr!("schema-serve-data-aaaa-mm-gg"))?.trim();
            if s.is_empty() {
                return Ok(None);
            }
            check_iso_date(s).map(|d| Some(Value::from(d)))
        }
        FieldKind::Select { options } => {
            let s = v.as_str().ok_or(cs_i18n::tr!("schema-serve-chiave-opzione"))?.trim();
            if s.is_empty() {
                return Ok(None);
            }
            match options.iter().find(|o| o.key == s) {
                Some(o) if !o.deprecated => Ok(Some(Value::from(s))),
                Some(o) => Err(cs_i18n::tr!("schema-opzione-archiviata", v0 = o.label)),
                None => Err(cs_i18n::tr!("schema-non-tra-opzioni", s = s)),
            }
        }
        FieldKind::MultiSelect { options } => {
            // Un valore singolo (per esempio da un campo che era `select`) vale come elenco di uno.
            let items: Vec<&str> = match v {
                Value::String(s) => vec![s.as_str()],
                Value::Array(a) => a.iter().map(|x| x.as_str().ok_or(cs_i18n::tr!("schema-serve-elenco-chiavi"))).collect::<Result<_, _>>()?,
                _ => return Err(cs_i18n::tr!("schema-serve-elenco-chiavi")),
            };
            for k in &items {
                match options.iter().find(|o| o.key == k.trim()) {
                    Some(o) if o.deprecated => return Err(cs_i18n::tr!("schema-opzione-archiviata", v0 = o.label)),
                    Some(_) => {}
                    None => return Err(cs_i18n::tr!("schema-non-tra-opzioni-2", k = k)),
                }
            }
            // Nell'ordine delle opzioni, senza ripetizioni.
            let out: Vec<Value> =
                options.iter().filter(|o| items.iter().any(|k| k.trim() == o.key)).map(|o| Value::from(o.key.as_str())).collect();
            Ok((!out.is_empty()).then_some(Value::Array(out)))
        }
        FieldKind::Tags => {
            let raw: Vec<String> = match v {
                Value::String(s) => s.split(',').map(str::to_owned).collect(),
                Value::Array(a) => a.iter().map(|x| x.as_str().map(str::to_owned).ok_or(cs_i18n::tr!("schema-serve-elenco-etichette"))).collect::<Result<_, _>>()?,
                _ => return Err(cs_i18n::tr!("schema-serve-elenco-etichette")),
            };
            Ok(tags(raw))
        }
        FieldKind::Url => {
            let s = v.as_str().ok_or(cs_i18n::tr!("schema-serve-indirizzo"))?.trim();
            if s.is_empty() {
                return Ok(None);
            }
            url(s).map(|u| Some(Value::from(u)))
        }
        FieldKind::StoryDate => story_date(v),
        FieldKind::Image => {
            let s = v.as_str().ok_or(cs_i18n::tr!("schema-serve-immagine-dello-spazio-media"))?.trim();
            if s.is_empty() {
                return Ok(None);
            }
            if is_media_src(s) {
                Ok(Some(Value::from(s)))
            } else {
                Err(cs_i18n::tr!("schema-serve-immagine-cartella-media-dello"))
            }
        }
    }
}

/// Reads what was typed in a panel form (one or more form values, one per control) and
/// brings it to the canonical form `normalize_value` produces. Free-form kinds accept the
/// Italian spellings users type: commas in numbers, dates like `3/3/1952` or
/// `3 marzo 1952`, comma-separated tags, `sì` for booleans.
///
/// For `multi_select` the inputs are collected into an array before validation; for
/// `story_date` only the numeric parts are read here, because month and era names need the
/// space's calendars, which `cs-core` knows. An empty first input normalizes to `Ok(None)`.
/// Returns `Err(reason)` (localized) when the value cannot be parsed for the kind.
pub fn parse_input(kind: &FieldKind, inputs: &[String]) -> Result<Option<Value>, String> {
    let first = inputs.first().map(|s| s.trim()).unwrap_or("");
    match kind {
        FieldKind::Number { decimals, min, max, .. } => {
            if first.is_empty() {
                return Ok(None);
            }
            let n = parse_number(first).ok_or_else(|| cs_i18n::tr!("schema-non-numero", first = first))?;
            number(n, *decimals, *min, *max).map(Some)
        }
        FieldKind::Boolean => Ok(matches!(first.to_lowercase().as_str(), "on" | "true" | "1" | "sì" | "si" | "yes")
            .then_some(Value::Bool(true))),
        FieldKind::Date => {
            if first.is_empty() {
                return Ok(None);
            }
            parse_date(first).map(|d| Some(Value::from(d)))
        }
        FieldKind::MultiSelect { .. } => {
            let items: Vec<Value> = inputs.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).map(Value::from).collect();
            normalize_value(kind, &Value::Array(items))
        }
        FieldKind::Tags => Ok(tags(inputs.iter().flat_map(|s| s.split(',')).map(str::to_owned).collect())),
        FieldKind::StoryDate => {
            if first.is_empty() {
                return Ok(None);
            }
            // Senza il calendario si leggono solo i numeri: `312` o `2/3/312`. I nomi dei mesi e
            // delle ere li legge chi conosce i calendari dello spazio (`cs-core`).
            let parts: Vec<&str> = first.split(['/', '-', '.']).map(str::trim).collect();
            let num = |s: &str| s.parse::<i64>().map_err(|_| cs_i18n::tr!("schema-non-data-storia", first = first));
            let v = match parts.as_slice() {
                [a] => serde_json::json!({ "anno": num(a)? }),
                [m, a] => serde_json::json!({ "anno": num(a)?, "mese": num(m)? }),
                [g, m, a] => serde_json::json!({ "anno": num(a)?, "mese": num(m)?, "giorno": num(g)? }),
                _ => return Err(cs_i18n::tr!("schema-non-data-storia", first = first)),
            };
            story_date(&v)
        }
        _ => normalize_value(kind, &Value::from(inputs.first().cloned().unwrap_or_default())),
    }
}

/// How a field value is shown and edited in the panel: the text for the input box and
/// whether the value is valid for the field's kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The value as it is written in the input box (for a date: `3 marzo 1952`).
    pub text: String,
    /// `false` when the value stored in the file does not follow the field's kind.
    pub valid: bool,
}

/// A field value as shown and edited in the panel: the text for the input box and whether it
/// is valid for the kind. Formats numbers with a comma for decimals, dates in the interface
/// language and story dates as plain numbers; tags, aliases and the keys of the chosen options
/// are joined with commas. A value
/// that fails to normalize is returned verbatim with `valid: false` (a `null` is an empty
/// box, valid).
pub fn show_value(kind: &FieldKind, v: &Value) -> Shown {
    let raw = || v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string());
    let Ok(Some(n)) = normalize_value(kind, v) else {
        return Shown { text: if v.is_null() { String::new() } else { raw() }, valid: v.is_null() };
    };
    let text = match (kind, &n) {
        (FieldKind::Number { .. }, Value::Number(x)) => x.to_string().replace('.', ","),
        (FieldKind::Date, Value::String(s)) => date_italian(s),
        (FieldKind::Tags | FieldKind::MultiSelect { .. } | FieldKind::Aliases, Value::Array(a)) => {
            a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
        }
        (FieldKind::Boolean, _) => cs_i18n::tr!("schema-si"),
        (FieldKind::StoryDate, d) => story_date_numbers(d),
        (_, Value::String(s)) => s.clone(),
        _ => n.to_string(),
    };
    Shown { text, valid: true }
}

/// A value for export metadata or search text: option keys replaced by their labels, dates
/// in the interface language, numbers written the Italian way and followed by their unit. Returns `None`
/// for an empty value; a non-empty value that does not normalize is shown verbatim (as its
/// string, or its JSON text).
pub fn display_value(kind: &FieldKind, v: &Value) -> Option<String> {
    let n = normalize_value(kind, v).ok().flatten();
    let Some(n) = n else {
        // Un valore non valido si mostra com'è.
        return match v {
            Value::Null => None,
            Value::String(s) if s.trim().is_empty() => None,
            Value::String(s) => Some(s.clone()),
            other => Some(other.to_string()),
        };
    };
    let label = |k: &str| kind.options().iter().find(|o| o.key == k).map_or(k.to_owned(), |o| o.label.clone());
    Some(match (kind, &n) {
        (FieldKind::Select { .. }, Value::String(s)) => label(s),
        (FieldKind::MultiSelect { .. }, Value::Array(a)) => a.iter().filter_map(Value::as_str).map(label).collect::<Vec<_>>().join(", "),
        (FieldKind::Number { unit, .. }, Value::Number(x)) => {
            let t = thousands(&x.to_string());
            match unit {
                Some(u) if !u.is_empty() => format!("{t} {u}"),
                _ => t,
            }
        }
        _ => show_value(kind, &n).text,
    })
}

// --- regole dei singoli generi ------------------------------------------------

/// The parts of a story date, in the order in which they are written in the file.
pub const STORY_DATE_KEYS: [&str; 5] = ["calendario", "anno", "mese", "giorno", "ora"];

/// A story date in canonical form: an object with `anno` and, optionally, `calendario` (the
/// id of the calendar element; without it, the default calendar applies), `mese` and
/// `giorno` (counted from 1), and `ora` (hours, fractional allowed, from 0).
///
/// Accepts only the keys of [`STORY_DATE_KEYS`]; unknown keys, out-of-range integers and a
/// `calendario` that is not a UUID are rejected with a localized message. A day requires a
/// month and an hour requires a day. Whether the month and day actually exist in the
/// calendar is checked later, by whoever knows the space's calendars (`cs-core`).
/// An empty object returns `Ok(None)`; the output has the keys in canonical order.
fn story_date(v: &Value) -> Result<Option<Value>, String> {
    let Value::Object(m) = v else {
        return Err(cs_i18n::tr!("schema-serve-data-storia"));
    };
    if m.is_empty() {
        return Ok(None);
    }
    if let Some(k) = m.keys().find(|k| !STORY_DATE_KEYS.contains(&k.as_str())) {
        return Err(cs_i18n::tr!("schema-non-parte-data-storia", k = k));
    }
    let int = |k: &str, min: i64, max: i64| -> Result<Option<i64>, String> {
        match m.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(x) => {
                let n = x.as_i64().ok_or_else(|| cs_i18n::tr!("schema-dev-essere-numero-intero", k = k))?;
                if n < min || n > max {
                    return Err(cs_i18n::tr!("schema-fuori-dai-limiti", k = k, n = n));
                }
                Ok(Some(n))
            }
        }
    };
    let anno = int("anno", -1_000_000_000, 1_000_000_000)?.ok_or(cs_i18n::tr!("schema-manca-anno"))?;
    let mese = int("mese", 1, 1000)?;
    let giorno = int("giorno", 1, 100_000)?;
    let ora = match m.get("ora") {
        None | Some(Value::Null) => None,
        Some(x) => Some(x.as_f64().filter(|h| h.is_finite() && *h >= 0.0 && *h < 1000.0).ok_or(cs_i18n::tr!("schema-ora-non-valida"))?),
    };
    if giorno.is_some() && mese.is_none() {
        return Err(cs_i18n::tr!("schema-giorno-vuole-mese"));
    }
    if ora.is_some() && giorno.is_none() {
        return Err(cs_i18n::tr!("schema-ora-vuole-giorno"));
    }
    let mut out = serde_json::Map::new();
    if let Some(c) = m.get("calendario").filter(|c| !c.is_null()) {
        let c = c.as_str().map(str::trim).ok_or(cs_i18n::tr!("schema-calendario-dev-essere-id-calendario"))?;
        if c.parse::<uuid::Uuid>().is_err() {
            return Err(cs_i18n::tr!("schema-non-id-calendario", c = c));
        }
        out.insert("calendario".into(), Value::from(c.to_lowercase()));
    }
    out.insert("anno".into(), Value::from(anno));
    if let Some(x) = mese {
        out.insert("mese".into(), Value::from(x));
    }
    if let Some(x) = giorno {
        out.insert("giorno".into(), Value::from(x));
    }
    if let Some(h) = ora {
        let h = (h * 100.0).round() / 100.0;
        out.insert("ora".into(), if h.fract() == 0.0 { Value::from(h as i64) } else { Value::from(h) });
    }
    Ok(Some(Value::Object(out)))
}

/// A story date written with plain numbers (`2/3/312`), for whoever does not know the
/// space's calendars: `giorno/mese/anno`, the year alone when month and day are missing,
/// and the hour appended after a space when present. Missing parts are simply skipped.
fn story_date_numbers(v: &Value) -> String {
    let n = |k: &str| v.get(k).and_then(Value::as_i64);
    let mut s = match (n("giorno"), n("mese")) {
        (Some(g), Some(m)) => format!("{g}/{m}/"),
        (None, Some(m)) => format!("{m}/"),
        _ => String::new(),
    };
    s.push_str(&n("anno").unwrap_or_default().to_string());
    if let Some(h) = v.get("ora").and_then(Value::as_f64) {
        s.push_str(&format!(" {h}"));
    }
    s
}

/// Rounds and validates a number for a `Number` field: rounds to at most 6 decimals (or the
/// field's `decimals`), and returns a localized error when the value falls outside
/// [`min`, `max`]. An integer within `±9e15` is written without decimals (`3`, not `3.0`);
/// other values keep the rounded decimal form, or fail when they cannot be represented as a
/// JSON number.
fn number(n: f64, decimals: Option<u8>, min: Option<f64>, max: Option<f64>) -> Result<Value, String> {
    let d = decimals.unwrap_or(6).min(6);
    let factor = 10f64.powi(i32::from(d));
    let n = (n * factor).round() / factor;
    if min.is_some_and(|m| n < m) {
        return Err(cs_i18n::tr!("schema-valore-minimo", v0 = min.unwrap_or_default()));
    }
    if max.is_some_and(|m| n > m) {
        return Err(cs_i18n::tr!("schema-valore-massimo", v0 = max.unwrap_or_default()));
    }
    // Un numero intero si scrive senza decimali (`3`, non `3.0`).
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        return Ok(Value::Number(Number::from(n as i64)));
    }
    Number::from_f64(n).map(Value::Number).ok_or_else(|| cs_i18n::tr!("schema-serve-numero"))
}

/// Parses a number written Italian-style: a comma is the decimal separator; when a comma is
/// present, dots are thousands separators (`12.500,5`); without a comma, the dot is the
/// decimal separator (`1.72`). Whitespace and apostrophes are ignored, and the string must
/// spell a finite `f64`. Returns `None` when it does not.
fn parse_number(s: &str) -> Option<f64> {
    let s: String = s.chars().filter(|c| !c.is_whitespace() && *c != '\'').collect();
    let s = if s.contains(',') { s.replace('.', "").replace(',', ".") } else { s };
    s.parse::<f64>().ok().filter(|n| n.is_finite())
}

/// Formats a decimal number (as a string, e.g. `"1234567.5"`) with dots as thousands
/// separators and a comma for the decimals (`1.234.567,5`), keeping the minus sign when
/// negative.
fn thousands(n: &str) -> String {
    let (sign, rest) = n.strip_prefix('-').map_or(("", n), |r| ("-", r));
    let (int, frac) = rest.split_once('.').map_or((rest, None), |(i, f)| (i, Some(f)));
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    match frac {
        Some(f) => format!("{sign}{out},{f}"),
        None => format!("{sign}{out}"),
    }
}

/// Normalizes a list of tags: whitespace is collapsed and trimmed, empty tags are dropped,
/// and repeated tags (case-insensitive) are kept only once. Returns `None` when nothing
/// remains, otherwise the tags as a JSON string array.
fn tags(raw: Vec<String>) -> Option<Value> {
    let mut out: Vec<String> = Vec::new();
    for t in raw {
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if !t.is_empty() && !out.iter().any(|o| o.to_lowercase() == t.to_lowercase()) {
            out.push(t);
        }
    }
    (!out.is_empty()).then(|| Value::Array(out.into_iter().map(Value::from).collect()))
}

/// Validates a URL value, adding `https://` to a bare `host.name` address and accepting
/// `http://`, `https://` and `mailto:` as-is. Returns a localized error when the address is
/// empty after the scheme, contains whitespace, or is not one of the accepted forms.
fn url(s: &str) -> Result<String, String> {
    let lower = s.to_ascii_lowercase();
    let full = if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
        s.to_owned()
    } else if !s.contains(char::is_whitespace) && s.contains('.') && !s.contains(':') {
        format!("https://{s}")
    } else {
        return Err(cs_i18n::tr!("schema-non-indirizzo-http-https-mailto", s = s));
    };
    let rest = full.split_once(':').map(|(_, r)| r.trim_start_matches('/')).unwrap_or("");
    if rest.is_empty() || full.contains(char::is_whitespace) {
        return Err(cs_i18n::tr!("schema-non-indirizzo", s = s));
    }
    Ok(full)
}

/// Whether `s` is a `media/<32-hex-stem>.<ext>` media path as the app stores them: a `media/`
/// prefix, a 32-char stem of lowercase hex digits, and one of the allowed extensions
/// (`jpg`, `png`, `gif`, `webp`, `svg`).
fn is_media_src(s: &str) -> bool {
    let Some(name) = s.strip_prefix("media/") else { return false };
    let Some((stem, ext)) = name.split_once('.') else { return false };
    stem.len() == 32
        && stem.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && ["jpg", "png", "gif", "webp", "svg"].contains(&ext)
}

/// The number of days in month `m` of year `y` of the Gregorian calendar, with leap years
/// (divisible by 4, except centuries not divisible by 400). Assumes `m` is 1..=12; months
/// outside that range fall back to 31 days.
fn days_in_month(y: u32, m: u32) -> u32 {
    match m {
        4 | 6 | 9 | 11 => 30,
        2 if (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400) => 29,
        2 => 28,
        _ => 31,
    }
}

/// Validates an ISO date `YYYY`, `YYYY-MM` or `YYYY-MM-DD` and returns it zero-padded to the
/// canonical form. The month must be 1..=12 and the day within the month's length for the
/// year; the year must be at least 1. Anything else returns a localized error.
fn check_iso_date(s: &str) -> Result<String, String> {
    let bad = || cs_i18n::tr!("schema-non-data-aaaa-mm-gg", s = s);
    let parts: Vec<&str> = s.split('-').collect();
    let num = |p: &str, len: usize| (p.len() == len && p.bytes().all(|b| b.is_ascii_digit())).then(|| p.parse::<u32>().ok()).flatten();
    match parts.as_slice() {
        [y] => num(y, 4).filter(|y| *y >= 1).map(|y| format!("{y:04}")).ok_or_else(bad),
        [y, m] => match (num(y, 4), num(m, 2)) {
            (Some(y), Some(m)) if y >= 1 && (1..=12).contains(&m) => Ok(format!("{y:04}-{m:02}")),
            _ => Err(bad()),
        },
        [y, m, d] => match (num(y, 4), num(m, 2), num(d, 2)) {
            (Some(y), Some(m), Some(d)) if y >= 1 && (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m) => {
                Ok(format!("{y:04}-{m:02}-{d:02}"))
            }
            _ => Err(bad()),
        },
        _ => Err(bad()),
    }
}

/// Parses a hand-written date into the canonical ISO form: ISO (`1952-03-03`, with an
/// optional time that is ignored), `3/3/1952` (day/month/year), `3/1952`, `1952`,
/// `3 marzo 1952`, `marzo 1952`, with `/`, `.`, `-` or spaces as separators and month names
/// abbreviated (at least 3 letters) or full, in any of the interface languages. Returns a localized error when the text
/// spells no valid date.
pub fn parse_date(s: &str) -> Result<String, String> {
    let s = s.trim();
    let bad = || cs_i18n::tr!("schema-non-data-scrivi-esempio-3", s = s);
    if s.len() >= 4 && s.as_bytes()[..4].iter().all(u8::is_ascii_digit) && !s.contains('/') && !s.contains(' ') {
        // ISO, eventualmente con l'ora.
        let date = s.split(['T', ' ']).next().unwrap_or(s);
        return check_iso_date(date).map_err(|_| bad());
    }
    let lower = s.to_lowercase();
    let tokens: Vec<&str> = lower.split(|c: char| c == '/' || c == '.' || c == '-' || c.is_whitespace()).filter(|t| !t.is_empty()).collect();
    let month_of = |t: &str| -> Option<u32> {
        t.parse::<u32>().ok().filter(|m| (1..=12).contains(m)).or_else(|| {
            cs_i18n::all_month_names().into_iter().find(|(_, m)| t.len() >= 3 && m.starts_with(t)).map(|(n, _)| n)
        })
    };
    let year = |t: &str| t.parse::<u32>().ok().filter(|y| t.len() == 4 && *y >= 1);
    let iso = match tokens.as_slice() {
        [y] => year(y).map(|y| format!("{y:04}")),
        [m, y] => match (month_of(m), year(y)) {
            (Some(m), Some(y)) => Some(format!("{y:04}-{m:02}")),
            _ => None,
        },
        [d, m, y] => match (d.parse::<u32>().ok(), month_of(m), year(y)) {
            (Some(d), Some(m), Some(y)) => Some(format!("{y:04}-{m:02}-{d:02}")),
            _ => None,
        },
        _ => None,
    };
    iso.ok_or_else(bad).and_then(|d| check_iso_date(&d).map_err(|_| bad()))
}

/// Formats an ISO date for the interface in the current language: `1952-03-03` →
/// `3 marzo 1952`, `1952-03` → `marzo 1952`, `1952` → `1952`. Dates whose month or day do
/// not parse into a valid value are returned verbatim.
pub fn date_italian(iso: &str) -> String {
    let parts: Vec<&str> = iso.split('-').collect();
    let num = |x: &str| x.parse::<u32>().ok();
    match parts.as_slice() {
        [y] => (*y).to_owned(),
        [y, m] => num(m).filter(|m| (1..=12).contains(m)).map_or_else(|| iso.to_owned(), |m| cs_i18n::long_date(y, Some(m), None)),
        [y, m, d] => match (num(m).filter(|m| (1..=12).contains(m)), num(d)) {
            (Some(m), Some(d)) => cs_i18n::long_date(y, Some(m), Some(d)),
            _ => iso.to_owned(),
        },
        _ => iso.to_owned(),
    }
}
