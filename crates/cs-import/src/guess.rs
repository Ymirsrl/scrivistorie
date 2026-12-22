//! Il genere di campo più probabile per una chiave delle intestazioni YAML, guardando i valori
//! di tutti i file: serve all'anteprima dell'importazione, che propone di creare il campo nello
//! schema con quel genere.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use crate::Node;

/// The kind proposed for a field key, with a few sample values.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FieldGuess {
    /// The suggested schema field kind: `text`, `long_text`, `number`, `boolean`, `date`,
    /// `select`, `tags`, `url`.
    pub kind: String,
    /// For `number`: the most decimal digits found among the values (at most 6).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    /// For `select`: the option values, from the most frequent.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// Up to three different values, as text.
    pub samples: Vec<String>,
}

/// The suggested kinds for all keys of the nodes (folders and files), title and alias excluded.
///
/// Walks the whole subtree collecting the non-null value of every field (the alias field is
/// skipped), then guesses a [`FieldGuess`] per key. The return map has one entry per key
/// found. Never fails or panics on valid input.
pub fn guess_fields(root: &Node) -> BTreeMap<String, FieldGuess> {
    let mut values: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    /// Collects the values of each field key throughout the subtree.
    fn walk<'a>(n: &'a Node, values: &mut BTreeMap<String, Vec<&'a Value>>) {
        for (k, v) in &n.fields {
            if k != cs_model::ALIAS_FIELD && !v.is_null() {
                values.entry(k.clone()).or_default().push(v);
            }
        }
        for c in &n.children {
            walk(c, values);
        }
    }
    walk(root, &mut values);
    values.into_iter().map(|(k, v)| (k, guess(&v))).collect()
}

/// A value as plain text for the samples and the guesses.
///
/// Strings are returned as-is, arrays as their items joined with `", "`, and any other JSON
/// value as its serialized representation.
fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(as_text).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// The field kind that fits all the values.
///
/// The guess proceeds by elimination over the collected values: empty input gives `text`;
/// all booleans give `boolean`; all numbers give `number` (with the decimals of the most
/// precise value, capped at 6); all string arrays give `tags`; the rest must be strings —
/// then all parseable dates give `date`, all http(s) links give `url`, any string with a
/// newline or more than 200 chars gives `long_text`, and a short repeated set (at least 3
/// values, at most 6 distinct — fewer than the values — each up to 40 chars, e.g. a yes/no
/// column) gives `select`, with the options sorted by frequency. Everything else falls back
/// to `text`. The first three distinct values are kept as samples, truncated to 60 characters
/// when longer.
pub fn guess(values: &[&Value]) -> FieldGuess {
    let mut samples: Vec<String> = Vec::new();
    for v in values {
        let t = as_text(v);
        if !samples.contains(&t) && samples.len() < 3 {
            samples.push(t);
        }
    }
    let samples: Vec<String> = samples.into_iter().map(|s| if s.chars().count() > 60 { format!("{}…", s.chars().take(60).collect::<String>()) } else { s }).collect();
    let out = |kind: &str| FieldGuess { kind: kind.into(), samples: samples.clone(), ..FieldGuess::default() };
    if values.is_empty() {
        return out("text");
    }
    if values.iter().all(|v| v.is_boolean()) {
        return out("boolean");
    }
    if values.iter().all(|v| v.is_number()) {
        let decimals = values
            .iter()
            .map(|v| v.to_string().split_once('.').map_or(0, |(_, d)| d.len().min(6) as u8))
            .max()
            .unwrap_or(0);
        return FieldGuess { decimals: Some(decimals), ..out("number") };
    }
    if values.iter().all(|v| v.as_array().is_some_and(|a| a.iter().all(Value::is_string))) {
        return out("tags");
    }
    let Some(strings) = values.iter().map(|v| v.as_str().map(str::trim)).collect::<Option<Vec<&str>>>() else {
        return out("text");
    };
    let date_like = |s: &str| s.len() >= 4 && s.chars().any(|c| c.is_ascii_digit()) && cs_schema::parse_date(s).is_ok();
    if strings.iter().all(|s| date_like(s)) {
        return out("date");
    }
    if strings.iter().all(|s| s.starts_with("http://") || s.starts_with("https://")) {
        return out("url");
    }
    if strings.iter().any(|s| s.contains('\n') || s.chars().count() > 200) {
        return out("long_text");
    }
    // Pochi valori diversi che si ripetono: una scelta.
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for s in &strings {
        match counts.iter_mut().find(|(x, _)| x == s) {
            Some((_, n)) => *n += 1,
            None => counts.push((s, 1)),
        }
    }
    if strings.len() >= 3 && counts.len() <= 6 && counts.len() < strings.len() && strings.iter().all(|s| s.chars().count() <= 40) {
        counts.sort_by_key(|c| std::cmp::Reverse(c.1));
        return FieldGuess { options: counts.into_iter().map(|(s, _)| s.to_owned()).collect(), ..out("select") };
    }
    out("text")
}
