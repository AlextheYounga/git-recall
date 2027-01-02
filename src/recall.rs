use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail};

use crate::authorship::{self, AuthorshipMode};
use crate::chronology::newest_first;
use crate::cli::Cli;
use crate::model::{
    ChangedPath, CommitRecord, Coverage, Evidence, EvidenceSource, Reachability, RecallOutput,
    evidence_from_text, legacy_scope_matches, subject_scope_matches,
};
use crate::path::{Locality, PathKind, PathSearch, ResolvedPath, levels_for};
use crate::prompts::prompts_enabled;
use crate::repository::GitRepository;
use crate::reviews::{self, NoteSection};

type Candidates = BTreeMap<String, BTreeSet<String>>;

pub(crate) fn run(cli: &Cli) -> Result<RecallOutput> {
    if cli.locality != Locality::Exact && cli.path.is_empty() && !cli.changed {
        bail!("--locality requires --path or --changed");
    }

    let git = GitRepository::discover()?;
    // Plain recall follows the configured defaults: prompts are included when
    // recording is enabled, and authorship when the mode is not `none`.
    // Explicit flags always include the field; the read helpers still skip
    // derivation when the corresponding setting is disabled.
    let include_prompts = cli.prompts || prompts_enabled(git.repo());
    let include_authorship = cli.authorship || authorship::mode(git.repo()) != AuthorshipMode::None;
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
    let (candidates, mode, selection_window, path_searches) = if branch_mode {
        let (candidates, selection_window) =
            branch_candidates(&git, branch.as_deref(), head.as_deref())?;
        refs_searched = branch.as_ref().map_or_else(
            || vec!["HEAD".to_owned()],
            |branch| vec![format!("refs/heads/{branch}")],
        );
        (
            candidates,
            "branch".to_owned(),
            selection_window,
            Vec::new(),
        )
    } else {
        let (candidates, path_searches) =
            query_candidates(cli, &git, &changed_paths, &mut refs_searched)?;
        (candidates, "query".to_owned(), None, path_searches)
    };

    let candidate_count = candidates.len();
    let reachability = git.reachability()?;
    let mut records = Vec::new();
    for (oid, reasons) in &candidates {
        let data = git.read_commit(oid)?;
        let record = make_record(
            cli,
            data,
            reasons.iter().cloned().collect(),
            reachability.label(oid),
            include_authorship,
        )?;
        if let Some(record) = record {
            records.push(record);
        }
    }
    sort_records(&mut records);

    let omitted_records = cli
        .limit
        .map_or(0, |limit| records.len().saturating_sub(limit));
    if let Some(limit) = cli.limit {
        records.truncate(limit);
    }
    if include_prompts || include_authorship {
        crate::provenance_attach::attach(
            &git,
            &mut records,
            cli.full,
            include_prompts,
            include_authorship,
        );
    }

    Ok(RecallOutput {
        branch,
        head,
        changed_paths,
        commits: records,
        coverage: Coverage {
            mode,
            selection_window,
            refs_searched,
            path_searches,
            shallow_history: git.is_shallow(),
            candidates_examined: candidate_count,
            truncated: omitted_records > 0,
            omitted_records,
            omitted_evidence: 0,
            omitted_prompts: 0,
            omitted_models: 0,
            budget_bytes: None,
        },
    })
}

fn branch_candidates(
    git: &GitRepository,
    branch: Option<&str>,
    head: Option<&str>,
) -> Result<(Candidates, Option<String>)> {
    let mut candidates = Candidates::new();
    let Some(head) = head else {
        return Ok((candidates, None));
    };
    let Some(branch) = branch else {
        candidates.insert(
            head.to_owned(),
            BTreeSet::from(["branch:detached-head".to_owned()]),
        );
        return Ok((candidates, None));
    };
    let (history, anchor) = git.branch_history(branch, head)?;
    for oid in history {
        candidates
            .entry(oid)
            .or_default()
            .insert("branch:recent".to_owned());
    }
    let selection_window = anchor
        .is_none()
        .then(|| "up to latest 20 first-parent commits; no branch anchor found".to_owned());
    if let Some(anchor) = anchor {
        candidates
            .entry(anchor)
            .or_default()
            .insert("branch:anchor".to_owned());
    }
    Ok((candidates, selection_window))
}

fn query_candidates(
    cli: &Cli,
    git: &GitRepository,
    changed_paths: &[ChangedPath],
    refs_searched: &mut Vec<String>,
) -> Result<(Candidates, Vec<PathSearch>)> {
    let mut candidates = Candidates::new();
    let mut path_searches = Vec::new();
    if let Some(revision) = cli.commit.as_deref() {
        let oid = git.resolve_commit(revision)?;
        add_candidate(&mut candidates, oid, format!("commit:{revision}"));
    }

    for path in &cli.path {
        let resolved = git.resolve_path(path)?;
        add_path_levels(
            &mut candidates,
            &mut path_searches,
            git,
            resolved,
            cli.locality,
            "",
        )?;
    }

    if cli.changed {
        for path in changed_paths {
            let resolved = git.resolve_repo_path(&path.path)?;
            add_path_levels(
                &mut candidates,
                &mut path_searches,
                git,
                resolved,
                cli.locality,
                "changed:",
            )?;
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
                let data = git.read_commit_metadata(oid)?;
                if subject_scope_matches(&data.subject, scope)
                    || legacy_scope_matches(&data.body, scope)
                {
                    add_candidate(&mut candidates, oid.clone(), format!("scope:{scope}"));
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

    Ok((candidates, path_searches))
}

fn add_path_levels(
    candidates: &mut Candidates,
    path_searches: &mut Vec<PathSearch>,
    git: &GitRepository,
    resolved: ResolvedPath,
    locality: Locality,
    reason_prefix: &str,
) -> Result<()> {
    let levels = levels_for(&resolved, locality);
    for level in &levels {
        let follow = level.kind == PathKind::File;
        let reason_kind = if level.target {
            level.kind.as_str()
        } else {
            "ancestor-directory"
        };
        let reason = format!("{reason_prefix}{reason_kind}:{}", level.path);
        for oid in git.path_history(&level.path, follow)? {
            add_candidate(candidates, oid, reason.clone());
        }
    }
    path_searches.push(PathSearch {
        path: resolved.relative,
        kind: resolved.kind,
        locality,
        levels,
    });
    Ok(())
}

fn sort_records(records: &mut [CommitRecord]) {
    newest_first(
        records,
        |record| Some(record.updated_at),
        |left, right| left.id.cmp(&right.id),
    );
}

fn make_record(
    cli: &Cli,
    data: crate::model::CommitData,
    matched_by: Vec<String>,
    reachability: Reachability,
    include_authorship: bool,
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
            for section in reviews::sections(note) {
                match section {
                    NoteSection::Planning(text) => {
                        evidence.extend(evidence_from_text(EvidenceSource::Note, text));
                    }
                    NoteSection::Review(text) => {
                        evidence.push(Evidence {
                            source: EvidenceSource::Review,
                            kind: None,
                            text: text.trim().to_owned(),
                        });
                    }
                }
            }
        }
    }

    if let Some(search) = cli.search.as_deref().map(LiteralSearch::new).transpose()? {
        let mut matching = Vec::new();
        for item in evidence {
            if search.is_match(&item.text) {
                matching.push(item);
            }
        }
        evidence = matching;
        if evidence.is_empty() && !search.is_match(&data.subject) {
            return Ok(None);
        }
    }
    if !cli.kind.is_empty() {
        evidence.retain(|item| item.kind.is_some_and(|kind| cli.kind.contains(&kind)));
        if evidence.is_empty() {
            return Ok(None);
        }
    }

    let updated_at = data
        .note_updated_at
        .map_or(data.timestamp, |note_at| note_at.max(data.timestamp));
    Ok(Some(CommitRecord {
        id: data.id,
        short_id: data.short_id,
        timestamp: data.timestamp,
        updated_at,
        subject: data.subject,
        matched_by,
        reachability,
        evidence,
        prompts: Vec::new(),
        models: if include_authorship {
            data.model_trailers
        } else {
            Vec::new()
        },
    }))
}

struct LiteralSearch {
    regex: regex::Regex,
}

impl LiteralSearch {
    fn new(pattern: &str) -> Result<Self> {
        let regex = regex::RegexBuilder::new(&regex::escape(pattern))
            .case_insensitive(true)
            .build()
            .with_context(|| format!("could not build literal search for {pattern:?}"))?;
        Ok(Self { regex })
    }

    fn is_match(&self, text: &str) -> bool {
        self.regex.is_match(text)
    }
}

fn add_candidate(candidates: &mut Candidates, oid: String, reason: String) {
    candidates.entry(oid).or_default().insert(reason);
}
