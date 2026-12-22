//! Funzioni sul testo comuni ai formati.

use cs_model::Mark;

/// Opening order of the marks: the link outside, the code inside.
///
/// Returns the rank that decides how the marks are nested when exporting inline content: a
/// lower rank opens earlier (and closes later). The link wraps everything else, the code is
/// innermost, and `Other` marks open last.
pub(crate) fn mark_rank(m: &Mark) -> u8 {
    match m {
        Mark::Link { .. } => 0,
        Mark::Strong => 1,
        Mark::Em => 2,
        Mark::Strike => 3,
        Mark::Underline => 4,
        Mark::Highlight => 5,
        Mark::Superscript => 6,
        Mark::Subscript => 7,
        Mark::Code => 8,
        Mark::Other(_) => 9,
    }
}

/// Splits `s` into leading whitespace, the core part and trailing whitespace.
///
/// Returns `(leading, core, trailing)` such that concatenating them reproduces `s`; `core` is
/// trimmed of the surrounding whitespace (it may be empty), the other parts keep it. The byte
/// offsets come from trimming operations, which land on UTF-8 boundaries, so the sub-slices
/// are always valid and the function never panics.
pub(crate) fn split_ws(s: &str) -> (&str, &str, &str) {
    let core_start = s.len() - s.trim_start().len();
    let rest = &s[core_start..];
    let core_len = rest.trim_end().len();
    (&s[..core_start], &rest[..core_len], &rest[core_len..])
}
