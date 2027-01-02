pub(crate) mod redact;

use serde::{Deserialize, Serialize};

use crate::{config, git::Repo, provenance::ProvenanceRecord};

pub(crate) const PROMPT_NOTES_REF: &str = "refs/notes/prompts";
const DISPLAY_LIMIT_BYTES: usize = 4 * 1024;
const DISPLAY_TRUNCATION_SUFFIX: &str = "… [truncated]";
const CONFIG_KEY: &str = "gitflow.prompts.enabled";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct PromptRecord {
    pub harness: String,
    pub session_id: String,
    pub message_id: String,
    pub time: i64,
    pub text: String,
}

impl ProvenanceRecord for PromptRecord {
    fn record_key(&self) -> &str {
        &self.message_id
    }

    fn record_time(&self) -> i64 {
        self.time
    }
}

pub(crate) fn prompts_enabled(repo: &Repo) -> bool {
    config::read_setting(repo, CONFIG_KEY).is_none_or(|value| config::parse_bool(&value))
}

/// Bound prompt text for display, truncating on a UTF-8 character boundary.
pub(crate) fn display_text(text: &str, full: bool) -> String {
    if full || text.len() <= DISPLAY_LIMIT_BYTES {
        return text.to_owned();
    }
    let limit = DISPLAY_LIMIT_BYTES.saturating_sub(DISPLAY_TRUNCATION_SUFFIX.len());
    let mut end = limit;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut displayed = String::with_capacity(end + DISPLAY_TRUNCATION_SUFFIX.len());
    displayed.push_str(&text[..end]);
    displayed.push_str(DISPLAY_TRUNCATION_SUFFIX);
    displayed
}
