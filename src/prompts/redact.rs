use std::{borrow::Cow, sync::LazyLock};

use regex::Regex;

const REPLACEMENT: &str = "[redacted]";

/// Minimal, high-confidence secret patterns applied before prompt text is
/// written into a note object. This is best-effort hygiene, not a guarantee.
static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
        r"\bsk-[A-Za-z0-9_-]{20,}\b",
        r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})\b",
        r"\bAKIA[0-9A-Z]{16}\b",
        r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b",
    ]
    .into_iter()
    .filter_map(|pattern| match Regex::new(pattern) {
        Ok(regex) => Some(regex),
        Err(error) => {
            eprintln!("invalid static redaction pattern: {error}");
            None
        }
    })
    .collect()
});

pub(crate) fn redact(text: &str) -> String {
    let mut redacted = Cow::Borrowed(text);
    for pattern in PATTERNS.iter() {
        if pattern.is_match(&redacted) {
            redacted = Cow::Owned(pattern.replace_all(&redacted, REPLACEMENT).into_owned());
        }
    }
    redacted.into_owned()
}
