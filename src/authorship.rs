use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{config, git::Repo, provenance::ProvenanceRecord};

pub(crate) const AUTHORSHIP_NOTES_REF: &str = "refs/notes/authorship";
pub(crate) const AUTHORSHIP_MODE_KEY: &str = "gitflow.authorship.mode";
const MODEL_EMAIL_DOMAIN: &str = "models.invalid";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AuthorshipMode {
    None,
    Notes,
    Coauthor,
}

impl AuthorshipMode {
    fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" => Self::None,
            "coauthor" => Self::Coauthor,
            _ => Self::Notes,
        }
    }
}

pub(crate) fn mode(repo: &Repo) -> AuthorshipMode {
    config::read_setting(repo, AUTHORSHIP_MODE_KEY)
        .as_deref()
        .map_or(AuthorshipMode::Notes, AuthorshipMode::parse)
}

pub(crate) fn is_release_bump_subject(subject: &str) -> bool {
    subject.starts_with("build: bump version to ")
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct AuthorRecord {
    pub harness: String,
    pub session_id: String,
    pub message_id: String,
    pub time: i64,
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub variant: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
}

impl ProvenanceRecord for AuthorRecord {
    fn record_key(&self) -> &str {
        &self.message_id
    }

    fn record_time(&self) -> i64 {
        self.time
    }
}

pub(crate) fn model_identity(provider: &str, model: &str) -> Option<String> {
    let provider = provider.trim();
    let model = model.trim();
    if model.is_empty() {
        return None;
    }
    if provider.is_empty() {
        return Some(model.to_owned());
    }
    Some(format!("{provider}/{model}"))
}

pub(crate) fn model_names(records: &[AuthorRecord]) -> Vec<String> {
    records
        .iter()
        .filter_map(|record| model_identity(&record.provider, &record.model))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn model_trailer_identity(line: &str) -> Option<String> {
    let (key, value) = line.trim().split_once(':')?;
    if !key.trim().eq_ignore_ascii_case("Co-authored-by") {
        return None;
    }
    let value = value.trim();
    let (name, email) = value.rsplit_once('<')?;
    let email = email.strip_suffix('>')?.trim();
    if !email
        .to_ascii_lowercase()
        .ends_with(&format!("@{MODEL_EMAIL_DOMAIN}"))
    {
        return None;
    }
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

pub(crate) fn model_trailer_names(message: &str) -> Vec<String> {
    message
        .lines()
        .filter_map(model_trailer_identity)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub(crate) fn strip_model_trailers(text: &str) -> String {
    text.lines()
        .filter(|line| model_trailer_identity(line).is_none())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}
