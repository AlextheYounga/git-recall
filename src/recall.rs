use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use git2::Oid;
use ripgrep_api::SearchBuilder;

use crate::cli::Cli;
use crate::git::GitRepository;
use crate::model::{
    CommitRecord, Coverage, Evidence, EvidenceSource, RecallOutput, evidence_from_text,
    legacy_scope_matches, subject_scope_matches,
};

type Candidates = BTreeMap<Oid, BTreeSet<String>>;

pub(crate) fn run(cli: &Cli) -> Result<RecallOutput> {
    let git = GitRepository::discover()?;
    let branch = git.branch_name();
    let head = git.head();
    let branch_mode = cli.path.is_empty()
        && cli.scope.is_empty()
        && !cli.changed
        && cli.commit.is_none()
        && cli.search.is_none()
        && cli.kind.is_empty();
    let changed_paths = if cli.changed || branch_mode {
        git.changed_paths()?
    } else {
        Vec::new()
    };

    let mut refs_searched = Vec::new();
    let (candidates, mode, selection_window) = if branch_mode {
        let candidates = branch_candidates(&git, branch.as_deref(), head)?;
        refs_searched = branch
            .as_ref()
            .map(|branch| vec![format!("refs/heads/{branch}")])
            .unwrap_or_else(|| vec!["HEAD".to_owned()]);
        candidates
    } else {
        let (candidates, mode) = query_candidates(cli, &git, &changed_paths, &mut refs_searched)?;
        (candidates, mode, None)
    };

    let candidate_count = candidates.len();
    let mut records = Vec::new();
    for (oid, reasons) in &candidates {
        let data = git.read_commit(*oid)?;
        let record = make_record(cli, data, reasons.iter().cloned().collect())?;
        if let Some(record) = record {
            records.push(record);
        }
    }
    records.sort_by(|left, right| {
        right
            .timestamp
            .cmp(&left.timestamp)
            .then_with(|| left.id.cmp(&right.id))
    });

    let omitted_records = cli
        .limit
        .map(|limit| records.len().saturating_sub(limit))
        .unwrap_or(0);
    if let Some(limit) = cli.limit {
        records.truncate(limit);
    }

    Ok(RecallOutput {
        branch,
        head: head.map(|oid| oid.to_string()),
        changed_paths,
        commits: records,
        coverage: Coverage {
            mode,
            selection_window,
            refs_searched,
            shallow_history: git.is_shallow(),
            candidates_examined: candidate_count,
            truncated: omitted_records > 0,
            omitted_records,
        },
    })
}

fn branch_candidates(
    git: &GitRepository,
    branch: Option<&str>,
    head: Option<Oid>,
) -> Result<(Candidates, String, Option<String>)> {
    let mut candidates = Candidates::new();
    let Some(head) = head else {
        return Ok((candidates, "branch".to_owned(), None));
    };
    let Some(branch) = branch else {
        candidates.insert(head, BTreeSet::from(["branch:detached-head".to_owned()]));
        return Ok((candidates, "branch".to_owned(), None));
    };
    let (history, anchor) = git.branch_history(branch, head)?;
    for oid in history {
        candidates
            .entry(oid)
            .or_default()
            .insert("branch:recent".to_owned());
    }
    if let Some(anchor) = anchor {
        candidates
            .entry(anchor)
            .or_default()
            .insert("branch:anchor".to_owned());
    }
    let selection_window = anchor
        .is_none()
        .then(|| "up to latest 20 first-parent commits; no branch anchor found".to_owned());
    Ok((candidates, "branch".to_owned(), selection_window))
}

fn query_candidates(
    cli: &Cli,
    git: &GitRepository,
    changed_paths: &[crate::model::ChangedPath],
    refs_searched: &mut Vec<String>,
) -> Result<(Candidates, String)> {
    let mut candidates = Candidates::new();
    if let Some(revision) = cli.commit.as_deref() {
        let oid = git.resolve_commit(revision)?;
        add_candidate(&mut candidates, oid, format!("commit:{revision}"));
    }

    for path in &cli.path {
        let path_text = path.to_string_lossy().into_owned();
        for oid in git.path_commits(&path_text)? {
            add_candidate(&mut candidates, oid, format!("path:{path_text}"));
        }
    }

    if cli.changed {
        for path in changed_paths {
            for oid in git.path_commits(&path.path)? {
                add_candidate(&mut candidates, oid, format!("changed:{}", path.path));
            }
        }
    }

    if !cli.scope.is_empty() || cli.path.is_empty() && !cli.changed && cli.commit.is_none() {
        let (all_commits, refs) = git.all_commits()?;
        *refs_searched = refs;
        for scope in &cli.scope {
            for oid in git.path_scope_commits(scope)? {
                add_candidate(&mut candidates, oid, format!("path-scope:{scope}"));
            }
            for oid in &all_commits {
                let data = git.read_commit(*oid)?;
                if subject_scope_matches(&data.subject, scope)
                    || legacy_scope_matches(&data.body, scope)
                {
                    add_candidate(&mut candidates, *oid, format!("scope:{scope}"));
                }
            }
        }
        if cli.scope.is_empty() {
            let reason = if cli.search.is_some() {
                "search:history"
            } else {
                "history:all-refs"
            };
            for oid in all_commits {
                add_candidate(&mut candidates, oid, reason.to_owned());
            }
        }
    }

    if refs_searched.is_empty() && (!cli.path.is_empty() || cli.changed) {
        *refs_searched = git.refs_searched()?;
    }

    Ok((candidates, "query".to_owned()))
}

fn make_record(
    cli: &Cli,
    data: crate::model::CommitData,
    matched_by: Vec<String>,
) -> Result<Option<CommitRecord>> {
    let mut evidence = if cli.full {
        vec![Evidence {
            source: EvidenceSource::Commit,
            kind: None,
            text: data.message.clone(),
        }]
    } else {
        evidence_from_text(EvidenceSource::Body, &data.body)
    };
    if let Some(note) = data.note.as_deref() {
        if cli.full {
            evidence.push(Evidence {
                source: EvidenceSource::Note,
                kind: None,
                text: note.to_owned(),
            });
        } else {
            evidence.extend(evidence_from_text(EvidenceSource::Note, note));
        }
    }

    if let Some(search) = cli.search.as_deref() {
        let mut matching = Vec::new();
        for item in evidence {
            if literal_match(search, &item.text)? {
                matching.push(item);
            }
        }
        evidence = matching;
        let subject_matches = literal_match(search, &data.subject)
            .with_context(|| format!("could not search commit {}", data.short_id))?;
        if evidence.is_empty() && !subject_matches {
            return Ok(None);
        }
    }
    if !cli.kind.is_empty() {
        evidence.retain(|item| item.kind.is_some_and(|kind| cli.kind.contains(&kind)));
        if evidence.is_empty() {
            return Ok(None);
        }
    }

    Ok(Some(CommitRecord {
        id: data.id,
        short_id: data.short_id,
        timestamp: data.timestamp,
        subject: data.subject,
        matched_by,
        evidence,
    }))
}

fn literal_match(pattern: &str, text: &str) -> Result<bool> {
    Ok(!SearchBuilder::new(pattern)
        .fixed_strings()
        .ignore_case()
        .search_slice(text.as_bytes())?
        .is_empty())
}

fn add_candidate(candidates: &mut Candidates, oid: Oid, reason: String) {
    candidates.entry(oid).or_default().insert(reason);
}
