//! Intestazione YAML dei file Markdown (`---` … `---`), nella forma semplice che usano i
//! programmi di note: `chiave: valore`, valori tra virgolette, liste `[a, b]` o con `- `.
//! Quello che non si capisce viene tenuto come stringa: meglio un campo grezzo che un dato perso.

use std::collections::BTreeMap;

use serde_json::Value;

/// Splits off the front matter from the rest: returns the fields and the text that follows.
///
/// A leading byte-order mark, `---\n` or `---\r\n` mark the start; the front matter ends at
/// the first line that is only `---` or `...`. Returns the parsed fields and the text after
/// the closing line. An absent or
/// never-closed front matter returns (empty map, the whole text). Never fails.
pub(crate) fn split_front_matter(text: &str) -> (BTreeMap<String, Value>, &str) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) else {
        return (BTreeMap::new(), text);
    };
    // La chiusura è una riga con solo `---` (o `...`).
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        let trimmed = line.trim_end();
        if trimmed == "---" || trimmed == "..." {
            let yaml = &rest[..offset];
            return (parse(yaml), &rest[offset + line.len()..]);
        }
        offset += line.len();
    }
    (BTreeMap::new(), text)
}

/// The scalar value of a YAML token: a quoted string, a boolean, or a raw string.
///
/// Single- or double-quoted values are unquoted (double quotes unescape `\"` and `\\`; single
/// quotes collapse `''`); the bare words `true` and `false` become booleans; anything else is
/// kept as a raw string. Never fails.
fn scalar(raw: &str) -> Value {
    let v = raw.trim();
    if v.len() >= 2
        && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')))
    {
        let inner = &v[1..v.len() - 1];
        return Value::String(if v.starts_with('"') {
            inner.replace("\\\"", "\"").replace("\\\\", "\\")
        } else {
            inner.replace("''", "'")
        });
    }
    match v {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => Value::String(v.to_owned()),
    }
}

/// Parses the simple YAML front matter into fields (lists with `[a, b]` or `- ` lines).
///
/// Handles the plain shapes the note apps write: `key: value` lines (the key unquoted or
/// double-quoted, stripped), quoted values, inline lists `[a, b]` and block lists under a
/// key with no value (`- item` lines, indented or not). Comments (`#`) and blank lines are skipped.
/// A value of another shape is kept as a raw string, a line without `:` is skipped, and a key left with an empty list value is
/// removed at the end. Never fails.
fn parse(yaml: &str) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    let mut list_key: Option<String> = None;
    for line in yaml.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let indented = line.starts_with(' ') || line.starts_with('\t');
        let t = line.trim();
        if indented || t.starts_with("- ") {
            if let (Some(key), Some(item)) = (&list_key, t.strip_prefix("- ").or(t.strip_prefix('-'))) {
                if let Some(Value::Array(a)) = out.get_mut(key) {
                    a.push(scalar(item));
                }
            }
            continue;
        }
        let Some((k, v)) = t.split_once(':') else { continue };
        let key = k.trim().trim_matches('"').to_owned();
        let v = v.trim();
        list_key = None;
        if v.is_empty() {
            out.insert(key.clone(), Value::Array(Vec::new()));
            list_key = Some(key);
        } else if v.starts_with('[') && v.ends_with(']') {
            let items = v[1..v.len() - 1].split(',').filter(|s| !s.trim().is_empty()).map(scalar).collect();
            out.insert(key, Value::Array(items));
        } else {
            out.insert(key, scalar(v));
        }
    }
    // Una chiave senza valore e senza voci è vuota, non una lista.
    out.retain(|_, v| !matches!(v, Value::Array(a) if a.is_empty()));
    out
}
