use clap::ValueEnum;
use serde::Serialize;

use crate::path::PathSearch;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
#[value(rename_all = "snake_case")]
pub(crate) enum ContextKind {
    Intent,
    Decision,
    Rejected,
    Constraint,
    Learned,
}

impl ContextKind {
    fn from_label(label: &str) -> Option<Self> {
        match label {
            "intent" => Some(Self::Intent),
            "decision" => Some(Self::Decision),
            "rejected" => Some(Self::Rejected),
            "constraint" => Some(Self::Constraint),
            "learned" => Some(Self::Learned),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EvidenceSource {
    Commit,
    Body,
    Note,
    Review,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Evidence {
    pub source: EvidenceSource,
    pub kind: Option<ContextKind>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reachability {
    CurrentBranch,
    OtherRefs,
    Both,
    Unreferenced,
}

impl Reachability {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::CurrentBranch => "current_branch",
            Self::OtherRefs => "other_refs",
            Self::Both => "both",
            Self::Unreferenced => "unreferenced",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct CommitRecord {
    pub id: String,
    pub short_id: String,
    pub timestamp: i64,
    pub updated_at: i64,
    pub subject: String,
    pub matched_by: Vec<String>,
    pub reachability: Reachability,
    pub evidence: Vec<Evidence>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prompts: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct ChangedPath {
    pub path: String,
    pub status: String,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Coverage {
    pub mode: String,
    pub selection_window: Option<String>,
    pub refs_searched: Vec<String>,
    pub path_searches: Vec<PathSearch>,
    pub shallow_history: bool,
    pub candidates_examined: usize,
    pub truncated: bool,
    pub omitted_records: usize,
    pub omitted_evidence: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub omitted_prompts: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub omitted_models: usize,
    pub budget_bytes: Option<usize>,
}

fn is_zero<T: Default + PartialEq>(value: &T) -> bool {
    value == &T::default()
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct RecallOutput {
    pub branch: Option<String>,
    pub head: Option<String>,
    pub changed_paths: Vec<ChangedPath>,
    pub commits: Vec<CommitRecord>,
    pub coverage: Coverage,
}

#[derive(Clone, Debug)]
pub(crate) struct CommitData {
    pub id: String,
    pub short_id: String,
    pub timestamp: i64,
    pub note_updated_at: Option<i64>,
    pub subject: String,
    pub message: String,
    pub body: String,
    pub model_trailers: Vec<String>,
    pub note: Option<String>,
}

pub(crate) fn evidence_from_text(source: EvidenceSource, text: &str) -> Vec<Evidence> {
    text.split("\n\n")
        .map(str::trim)
        .filter(|paragraph| !paragraph.is_empty())
        .map(|paragraph| Evidence {
            source,
            kind: paragraph_kind(paragraph),
            text: paragraph.to_owned(),
        })
        .collect()
}

pub(crate) fn legacy_scope_matches(text: &str, scope: &str) -> bool {
    text.lines().any(|line| {
        let Some((label, _)) = line.split_once(':') else {
            return false;
        };
        let Some((kind, scoped)) = label.split_once('(') else {
            return false;
        };
        let Some(scoped) = scoped.strip_suffix(')') else {
            return false;
        };
        ContextKind::from_label(kind).is_some() && scope_matches(scoped, scope)
    })
}

pub(crate) fn subject_scope_matches(subject: &str, scope: &str) -> bool {
    let Some((_, remainder)) = subject.split_once('(') else {
        return false;
    };
    let Some((found, _)) = remainder.split_once(')') else {
        return false;
    };
    scope_matches(found, scope)
}

fn scope_matches(found: &str, requested: &str) -> bool {
    found == requested
        || found
            .strip_prefix(requested)
            .is_some_and(|tail| tail.starts_with('-'))
}

fn paragraph_kind(paragraph: &str) -> Option<ContextKind> {
    let first_line = paragraph.lines().next()?.trim();
    let (label, _) = first_line.split_once(':')?;
    if let Some(kind) = ContextKind::from_label(label) {
        return Some(kind);
    }
    let (label, _) = label.split_once('(')?;
    ContextKind::from_label(label)
}
