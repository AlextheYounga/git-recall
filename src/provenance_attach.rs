use std::collections::{BTreeMap, BTreeSet};

use crate::authorship::{
    self, AUTHORSHIP_NOTES_REF, AuthorRecord, AuthorshipMode, is_release_bump_subject,
};
use crate::model::CommitRecord;
use crate::opencode;
use crate::prompts::{PROMPT_NOTES_REF, PromptRecord, display_text, prompts_enabled};
use crate::provenance::{self, CommitInfo};
use crate::repository::GitRepository;

/// Attach recorded prompts and model authorship to already-filtered recall
/// records. Existing notes are always read; missing notes are derived from
/// OpenCode in one combined pass when their recording settings allow it, then
/// persisted in the local-only provenance refs. Never fails a recall when
/// storage or OpenCode's database is unavailable.
pub(crate) fn attach(
    git: &GitRepository,
    records: &mut [CommitRecord],
    full: bool,
    include_prompts: bool,
    include_authorship: bool,
) {
    if records.is_empty() || git.repo().is_bare() {
        return;
    }
    let repo = git.repo();
    let commits: Vec<CommitInfo> = records
        .iter()
        .map(|record| CommitInfo {
            id: record.id.clone(),
            short_id: record.short_id.clone(),
            time: record.timestamp,
            subject: record.subject.clone(),
        })
        .collect();
    let want_prompts = include_prompts && prompts_enabled(repo);
    let want_authors = include_authorship && authorship::mode(repo) == AuthorshipMode::Notes;

    let mut prompts = BTreeMap::new();
    let mut missing_prompts = Vec::new();
    if include_prompts {
        for commit in &commits {
            match provenance::read_records::<PromptRecord>(repo, PROMPT_NOTES_REF, &commit.id) {
                Ok(found) if !found.is_empty() => {
                    prompts.insert(commit.id.clone(), found);
                }
                _ if want_prompts => missing_prompts.push(commit.clone()),
                _ => {}
            }
        }
    }

    let mut authors = BTreeMap::new();
    let mut missing_authors = Vec::new();
    if include_authorship {
        for commit in &commits {
            match provenance::read_records::<AuthorRecord>(repo, AUTHORSHIP_NOTES_REF, &commit.id) {
                Ok(found) if !found.is_empty() => {
                    authors.insert(commit.id.clone(), found);
                }
                _ if want_authors && !is_release_bump_subject(&commit.subject) => {
                    missing_authors.push(commit.clone());
                }
                _ => {}
            }
        }
    }

    if !missing_prompts.is_empty() || !missing_authors.is_empty() {
        let mut union: BTreeMap<String, CommitInfo> = BTreeMap::new();
        for commit in missing_prompts.iter().chain(missing_authors.iter()) {
            union
                .entry(commit.id.clone())
                .or_insert_with(|| commit.clone());
        }
        let union: Vec<CommitInfo> = union.into_values().collect();
        let derived = opencode::derive(
            repo,
            &union,
            !missing_prompts.is_empty(),
            !missing_authors.is_empty(),
        )
        .unwrap_or_default();
        for commit in &missing_prompts {
            let Some(entry) = derived.get(&commit.id) else {
                continue;
            };
            if entry.prompts.is_empty() {
                continue;
            }
            if provenance::persist_records(repo, PROMPT_NOTES_REF, &commit.id, &entry.prompts)
                .is_ok()
            {
                prompts.insert(commit.id.clone(), entry.prompts.clone());
            }
        }
        for commit in &missing_authors {
            let Some(entry) = derived.get(&commit.id) else {
                continue;
            };
            if entry.authors.is_empty() {
                continue;
            }
            if provenance::persist_records(repo, AUTHORSHIP_NOTES_REF, &commit.id, &entry.authors)
                .is_ok()
            {
                authors.insert(commit.id.clone(), entry.authors.clone());
            }
        }
    }

    for record in records.iter_mut() {
        if include_prompts && let Some(found) = prompts.get(&record.id) {
            let mut ordered = found.clone();
            ordered.sort_by(|left, right| {
                right
                    .time
                    .cmp(&left.time)
                    .then_with(|| left.message_id.cmp(&right.message_id))
            });
            record.prompts = ordered
                .iter()
                .map(|prompt| display_text(&prompt.text, full))
                .collect();
        }
        if include_authorship {
            let mut models: BTreeSet<String> = record.models.iter().cloned().collect();
            if let Some(found) = authors.get(&record.id) {
                models.extend(authorship::model_names(found));
            }
            record.models = models.into_iter().collect();
        }
    }
}
