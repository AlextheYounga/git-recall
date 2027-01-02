use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::str;

use anyhow::{Context, Result, bail};

use crate::authorship;
use crate::commit::{commit_subject, commit_timestamp, ensure_success, parse_commit_ids};
use crate::git::{Repo, is_branch_note_anchor};
use crate::model::{ChangedPath, CommitData};
use crate::objects::{BatchedObjects, GitObject};
use crate::reachability::{self, ReachabilitySets};
use crate::status::parse_status;

const NOTES_REF: &str = "refs/notes/commits";

#[derive(Clone)]
struct StoredNote {
    text: String,
    updated_at: Option<i64>,
}

pub(crate) struct GitRepository {
    repo: Repo,
    commits: RefCell<BTreeMap<String, CommitData>>,
    notes: RefCell<Option<BTreeMap<String, StoredNote>>>,
    objects: RefCell<BatchedObjects>,
}

impl GitRepository {
    pub fn discover() -> Result<Self> {
        let repo = Repo::open(Path::new("."))
            .or_else(|error| Repo::open_bare(Path::new(".")).map_err(|_| error))
            .map_err(anyhow::Error::msg)
            .context("not inside a Git repository")?;
        let objects = BatchedObjects::spawn(repo.work_tree())?;
        Ok(Self {
            repo,
            commits: RefCell::new(BTreeMap::new()),
            notes: RefCell::new(None),
            objects: RefCell::new(objects),
        })
    }

    pub fn repo(&self) -> &Repo {
        &self.repo
    }

    pub(crate) fn require_worktree(&self) -> Result<()> {
        if self.repo.is_bare() {
            bail!("path queries require a repository with a working tree");
        }
        Ok(())
    }

    pub fn head(&self) -> Option<String> {
        self.peel_to_commit("HEAD").ok().flatten()
    }

    pub fn branch_name(&self) -> Option<String> {
        self.repo
            .current_branch()
            .ok()
            .flatten()
            .filter(|name| name != "HEAD")
    }

    pub fn reachability(&self) -> Result<ReachabilitySets> {
        let branch = self.branch_name();
        let head = self.head();
        let refs = self.reference_names()?;
        let head_tips = head.into_iter().collect::<Vec<_>>();
        let head_set = self.ancestors(&head_tips)?;

        let mut other_tips = Vec::new();
        for name in refs {
            if branch.as_ref().is_some_and(|branch| {
                name == format!("refs/heads/{branch}") || is_remote_of_branch(&name, branch)
            }) {
                continue;
            }
            if let Some(commit) = self.peel_to_commit(&name)? {
                other_tips.push(commit);
            }
        }
        let other_set = self.ancestors(&other_tips)?;
        Ok(reachability::compute(head_set, other_set))
    }

    fn ancestors(&self, tips: &[String]) -> Result<HashSet<String>> {
        Ok(self.rev_list(tips)?.into_iter().collect())
    }

    pub fn changed_paths(&self) -> Result<Vec<ChangedPath>> {
        let output = self
            .repo
            .output([
                "--no-optional-locks",
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--no-renames",
            ])
            .map_err(anyhow::Error::msg)?;
        let output = ensure_success(output, "git status")?;
        parse_status(&output.stdout)
    }

    pub fn path_history(&self, path: &str, follow: bool) -> Result<Vec<String>> {
        self.pathspec_commits(&[path], follow)
    }

    pub fn path_scope_commits(&self, scope: &str) -> Result<Vec<String>> {
        let escaped = scope
            .chars()
            .map(|character| {
                if "\\*?[]".contains(character) {
                    format!("\\{character}")
                } else {
                    character.to_string()
                }
            })
            .collect::<String>();
        let file_pathspec = format!(":(glob)**/*{escaped}*");
        let directory_pathspec = format!(":(glob)**/*{escaped}*/**");
        self.pathspec_commits(&[&file_pathspec, &directory_pathspec], false)
    }

    pub(crate) fn pathspec_commits(&self, pathspecs: &[&str], follow: bool) -> Result<Vec<String>> {
        self.require_worktree()?;
        let refs = self.reference_names()?;
        let mut revisions = self.commit_tips(&refs)?;
        if let Some(head) = self.head() {
            revisions.push(head);
        }
        if revisions.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = vec!["log".to_owned()];
        args.extend(revisions);
        if follow {
            args.push("--follow".to_owned());
        }
        args.push("--format=%H".to_owned());
        args.push("--".to_owned());
        args.extend(pathspecs.iter().map(|path| (*path).to_owned()));
        let output = self.repo.output(args).map_err(anyhow::Error::msg)?;
        let output = ensure_success(output, "git log")?;
        parse_commit_ids(&output.stdout)
    }

    pub fn all_commits(&self) -> Result<(Vec<String>, Vec<String>)> {
        let refs = self.reference_names()?;
        let mut tips = self.commit_tips(&refs)?;
        if let Some(head) = self.head() {
            tips.push(head);
        }
        let commits = self.rev_list(&tips)?;
        let mut searched_refs = refs;
        searched_refs.push("HEAD".to_owned());
        Ok((commits, searched_refs))
    }

    fn commit_tips(&self, refs: &[String]) -> Result<Vec<String>> {
        let mut tips = Vec::new();
        for name in refs {
            if let Some(commit) = self.peel_to_commit(name)? {
                tips.push(commit);
            }
        }
        Ok(tips)
    }

    fn rev_list(&self, tips: &[String]) -> Result<Vec<String>> {
        if tips.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = vec![
            "rev-list".to_owned(),
            "--topo-order".to_owned(),
            "--date-order".to_owned(),
        ];
        args.extend(tips.iter().cloned());
        args.push("--".to_owned());
        let output = self.repo.output(args).map_err(anyhow::Error::msg)?;
        let output = ensure_success(output, "git rev-list")?;
        parse_commit_ids(&output.stdout)
    }

    pub fn branch_history(
        &self,
        branch: &str,
        head: &str,
    ) -> Result<(Vec<String>, Option<String>)> {
        let output = self
            .repo
            .output(["log", "--first-parent", "--format=%H%x00%s", head])
            .map_err(anyhow::Error::msg)?;
        let output = ensure_success(output, "git log")?;
        let text =
            String::from_utf8(output.stdout).context("git returned a non-UTF-8 commit subject")?;
        let mut history = Vec::new();
        let mut anchor = None;
        for line in text.lines() {
            let Some((id, subject)) = line.split_once('\0') else {
                bail!("git log returned an invalid commit record");
            };
            if is_branch_note_anchor(subject, branch) {
                anchor = Some(id.to_owned());
                break;
            }
            history.push(id.to_owned());
        }
        if anchor.is_none() {
            history.truncate(20);
        }
        Ok((history, anchor))
    }

    pub fn read_commit_metadata(&self, oid: &str) -> Result<CommitData> {
        let cached = self.commits.borrow().get(oid).cloned();
        if let Some(data) = cached {
            return Ok(data);
        }
        let data = self.read_commit_object(oid)?;
        self.commits
            .borrow_mut()
            .insert(oid.to_owned(), data.clone());
        Ok(data)
    }

    pub fn read_commit(&self, oid: &str) -> Result<CommitData> {
        let mut data = self.read_commit_metadata(oid)?;
        if let Some(note) = self.note(oid)? {
            data.note = Some(note.text);
            data.note_updated_at = note.updated_at;
        }
        Ok(data)
    }

    fn read_commit_object(&self, oid: &str) -> Result<CommitData> {
        let mut objects = self.read_objects(&[oid.to_owned()])?;
        let object = objects
            .remove(oid)
            .context("git did not return the requested commit")?;
        if object.kind != "commit" {
            bail!("object {oid} is not a commit");
        }
        let object_text =
            str::from_utf8(&object.contents).context("git returned a non-UTF-8 commit")?;
        let timestamp = commit_timestamp(object_text)?;
        let message = object_text
            .split_once("\n\n")
            .map_or("", |(_, message)| message)
            .trim_start_matches(['\r', '\n']);
        let subject = commit_subject(message);
        let body = message
            .split_once('\n')
            .map_or_default(|(_, body)| body.trim().to_owned());
        let model_trailers = authorship::model_trailer_names(message);
        let body = authorship::strip_model_trailers(&body);
        Ok(CommitData {
            id: oid.to_owned(),
            short_id: oid.chars().take(7).collect(),
            timestamp,
            note_updated_at: None,
            subject,
            message: message.to_owned(),
            body,
            model_trailers,
            note: None,
        })
    }

    fn read_objects(&self, ids: &[String]) -> Result<BTreeMap<String, GitObject>> {
        let mut result = BTreeMap::new();
        if ids.is_empty() {
            return Ok(result);
        }
        let mut objects = self.objects.borrow_mut();
        for id in ids {
            let object = objects.read(id)?;
            result.insert(id.clone(), object);
        }
        Ok(result)
    }

    fn note(&self, oid: &str) -> Result<Option<StoredNote>> {
        let mut notes = self.notes.borrow_mut();
        if notes.is_none() {
            *notes = Some(self.load_notes()?);
        }
        Ok(notes.as_ref().and_then(|notes| notes.get(oid)).cloned())
    }

    fn load_notes(&self) -> Result<BTreeMap<String, StoredNote>> {
        let objects = self
            .repo
            .note_objects(NOTES_REF)
            .map_err(anyhow::Error::msg)?;
        if objects.is_empty() {
            return Ok(BTreeMap::new());
        }
        let updated_at = self.repo.note_update_times(NOTES_REF).unwrap_or_default();
        let ids = objects.values().cloned().collect::<Vec<_>>();
        let blobs = self.read_objects(&ids)?;
        let mut notes = BTreeMap::new();
        for (commit, object) in objects {
            let blob = blobs
                .get(object.as_str())
                .context("git did not return the note blob")?;
            if blob.kind != "blob" {
                bail!("note object {object} is not a blob");
            }
            let text = str::from_utf8(&blob.contents)
                .context("git returned a non-UTF-8 note")?
                .to_owned();
            notes.insert(
                commit.clone(),
                StoredNote {
                    text,
                    updated_at: updated_at.get(&commit).copied(),
                },
            );
        }
        Ok(notes)
    }

    pub fn resolve_commit(&self, revision: &str) -> Result<String> {
        self.peel_to_commit(revision)?
            .with_context(|| format!("could not resolve revision {revision:?}"))
    }

    pub fn is_shallow(&self) -> bool {
        self.repo
            .output(["rev-parse", "--is-shallow-repository"])
            .ok()
            .is_some_and(|output| {
                output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "true"
            })
    }

    pub fn refs_searched(&self) -> Result<Vec<String>> {
        let mut refs = self.reference_names()?;
        refs.push("HEAD".to_owned());
        Ok(refs)
    }

    fn reference_names(&self) -> Result<Vec<String>> {
        let output = self
            .repo
            .output([
                "for-each-ref",
                "--format=%(refname)",
                "refs/heads",
                "refs/remotes",
                "refs/tags",
            ])
            .map_err(anyhow::Error::msg)?;
        let output = ensure_success(output, "git for-each-ref")?;
        let text =
            String::from_utf8(output.stdout).context("git returned a non-UTF-8 reference")?;
        Ok(text
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect())
    }

    fn peel_to_commit(&self, reference: &str) -> Result<Option<String>> {
        let revision = format!("{reference}^{{commit}}");
        let output = self
            .repo
            .output([
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &revision,
            ])
            .map_err(anyhow::Error::msg)?;
        if !output.status.success() {
            return Ok(None);
        }
        let id = String::from_utf8(output.stdout).context("git returned a non-UTF-8 object ID")?;
        Ok(Some(id.trim().to_owned()))
    }
}

fn is_remote_of_branch(reference: &str, branch: &str) -> bool {
    reference
        .strip_prefix("refs/remotes/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(_, remote_branch)| remote_branch == branch)
}
