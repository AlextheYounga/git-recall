use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};

use serde::{Serialize, de::DeserializeOwned};

use crate::git::Repo;

#[derive(Clone, Debug)]
pub(crate) struct CommitInfo {
    pub id: String,
    pub short_id: String,
    pub time: i64,
    pub subject: String,
}

pub(crate) trait ProvenanceRecord: Clone + Serialize + DeserializeOwned {
    fn record_key(&self) -> &str;
    fn record_time(&self) -> i64;
}

/// Parse JSONL provenance records, ignoring blank or unrecognised lines and
/// keeping the first record for each key.
fn parse_records<T: ProvenanceRecord>(text: &str) -> Vec<T> {
    let mut seen = BTreeSet::new();
    let mut records = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<T>(line) else {
            continue;
        };
        if seen.insert(record.record_key().to_owned()) {
            records.push(record);
        }
    }
    records
}

fn encode_records<T: Serialize>(records: &[T]) -> Result<String, String> {
    let mut encoded = String::new();
    for record in records {
        let line = serde_json::to_string(record)
            .map_err(|error| format!("could not encode record: {error}"))?;
        encoded.push_str(&line);
        encoded.push('\n');
    }
    Ok(encoded)
}

fn merge_records<T: ProvenanceRecord>(existing: &[T], incoming: &[T]) -> Vec<T> {
    let mut merged = BTreeMap::new();
    for record in existing.iter().chain(incoming) {
        merged
            .entry(record.record_key().to_owned())
            .or_insert_with(|| record.clone());
    }
    let mut records: Vec<_> = merged.into_values().collect();
    records.sort_by(|left, right| {
        left.record_time()
            .cmp(&right.record_time())
            .then_with(|| left.record_key().cmp(right.record_key()))
    });
    records
}

pub(crate) fn read_records<T: ProvenanceRecord>(
    repo: &Repo,
    notes_ref: &str,
    commit: &str,
) -> Result<Vec<T>, String> {
    let text = repo.read_note(notes_ref, commit)?;
    Ok(text.as_deref().map_or_default(parse_records))
}

fn provenance_lock(repo: &Repo) -> Result<File, String> {
    let directory = repo.common_git_dir()?.join("gitflow");
    fs::create_dir_all(&directory)
        .map_err(|error| format!("create provenance lock directory: {error}"))?;
    let path = directory.join("provenance.lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|error| format!("open provenance lock {}: {error}", path.display()))?;
    File::lock(&file).map_err(|error| format!("lock provenance notes: {error}"))?;
    Ok(file)
}

pub(crate) fn persist_records<T: ProvenanceRecord>(
    repo: &Repo,
    notes_ref: &str,
    commit: &str,
    incoming: &[T],
) -> Result<bool, String> {
    if incoming.is_empty() {
        return Ok(false);
    }
    // Concurrent worktrees share the notes ref, so serialize the
    // read-merge-write of the note tree.
    let lock = provenance_lock(repo)?;
    let result = persist_records_locked(repo, notes_ref, commit, incoming);
    let _ = File::unlock(&lock);
    result
}

fn persist_records_locked<T: ProvenanceRecord>(
    repo: &Repo,
    notes_ref: &str,
    commit: &str,
    incoming: &[T],
) -> Result<bool, String> {
    let existing_text = repo.read_note(notes_ref, commit)?;
    let existing = existing_text.as_deref().map_or_default(parse_records);
    let merged = merge_records(&existing, incoming);
    let encoded = encode_records(&merged)?;
    if existing_text.as_deref() == Some(encoded.as_str()) {
        return Ok(false);
    }
    repo.write_note(notes_ref, commit, &encoded)?;
    Ok(true)
}
