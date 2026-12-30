use std::collections::BTreeSet;
use std::process::Command;

use anyhow::{Context, Result, bail};
use git2::{ErrorCode, Oid, Repository, Sort, StatusOptions};

use crate::model::{ChangedPath, CommitData};

const NOTES_REF: &str = "refs/notes/commits";

pub(crate) struct GitRepository {
    repo: Repository,
}

impl GitRepository {
    pub fn discover() -> Result<Self> {
        let repo = Repository::discover(".").context("not inside a Git repository")?;
        Ok(Self { repo })
    }

    pub fn head(&self) -> Option<Oid> {
        self.repo.head().ok()?.target()
    }

    pub fn branch_name(&self) -> Option<String> {
        let name = self.repo.head().ok()?.shorthand().ok()?.to_owned();
        (name != "HEAD").then_some(name)
    }

    pub fn changed_paths(&self) -> Result<Vec<ChangedPath>> {
        let mut options = StatusOptions::new();
        options.include_untracked(true).recurse_untracked_dirs(true);
        let statuses = self.repo.statuses(Some(&mut options))?;
        let mut paths = Vec::with_capacity(statuses.len());
        for entry in statuses.iter() {
            paths.push(ChangedPath {
                path: entry.path()?.to_owned(),
                status: format!("{:?}", entry.status()),
            });
        }
        Ok(paths)
    }

    pub fn path_commits(&self, path: &str) -> Result<Vec<Oid>> {
        self.pathspec_commits(&[path], true, None)
    }

    pub fn path_scope_commits(&self, scope: &str) -> Result<Vec<Oid>> {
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
        self.pathspec_commits(
            &[&file_pathspec, &directory_pathspec],
            false,
            self.repo.workdir(),
        )
    }

    fn pathspec_commits(
        &self,
        pathspecs: &[&str],
        follow: bool,
        working_directory: Option<&std::path::Path>,
    ) -> Result<Vec<Oid>> {
        let mut revisions = self.reference_names()?;
        if self.head().is_some() {
            revisions.push("HEAD".to_owned());
        }
        if revisions.is_empty() {
            return Ok(Vec::new());
        }
        let mut command = Command::new("git");
        command.arg("log").args(&revisions);
        if follow {
            command.arg("--follow");
        }
        command.args(["--format=%H", "--"]).args(pathspecs);
        if let Some(directory) = working_directory {
            command.current_dir(directory);
        }
        let output = command
            .output()
            .with_context(|| format!("could not run git log for pathspecs {pathspecs:?}"))?;
        if !output.status.success() {
            bail!(
                "git log failed for pathspecs {pathspecs:?}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        parse_commit_ids(&output.stdout)
    }

    pub fn all_commits(&self) -> Result<(Vec<Oid>, Vec<String>)> {
        let mut walk = self.repo.revwalk()?;
        walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)?;
        let refs = self.reference_names()?;
        for name in &refs {
            let reference = self.repo.find_reference(name)?;
            if let Ok(commit) = reference.peel_to_commit() {
                walk.push(commit.id())?;
            }
        }
        if let Some(head) = self.head() {
            walk.push(head)?;
        }
        let mut searched_refs = refs;
        searched_refs.push("HEAD".to_owned());
        Ok((
            walk.collect::<std::result::Result<Vec<_>, _>>()?,
            searched_refs,
        ))
    }

    pub fn branch_history(&self, branch: &str, head: Oid) -> Result<(Vec<Oid>, Option<Oid>)> {
        let mut current = self.repo.find_commit(head)?;
        let mut all_first_parent = Vec::new();
        let mut anchor = None;
        loop {
            if is_branch_anchor(current.summary()?.unwrap_or_default(), branch) {
                anchor = Some(current.id());
                break;
            }
            all_first_parent.push(current.id());
            if current.parent_count() == 0 {
                break;
            }
            current = current.parent(0)?;
        }
        if let Some(anchor) = anchor {
            all_first_parent.retain(|id| *id != anchor);
            Ok((all_first_parent, Some(anchor)))
        } else {
            all_first_parent.truncate(20);
            Ok((all_first_parent, None))
        }
    }

    pub fn read_commit(&self, oid: Oid) -> Result<CommitData> {
        let commit = self.repo.find_commit(oid)?;
        let message = commit.message()?;
        let subject = commit.summary()?.unwrap_or_default().to_owned();
        let body = message
            .split_once('\n')
            .map(|(_, body)| body.trim().to_owned())
            .unwrap_or_default();
        let note = match self.repo.find_note(Some(NOTES_REF), oid) {
            Ok(note) => Some(note.message()?.to_owned()),
            Err(error) if error.code() == ErrorCode::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        let id = oid.to_string();
        Ok(CommitData {
            short_id: id.chars().take(7).collect(),
            id,
            timestamp: commit.time().seconds(),
            subject,
            message: message.to_owned(),
            body,
            note,
        })
    }

    pub fn resolve_commit(&self, revision: &str) -> Result<Oid> {
        let object = self
            .repo
            .revparse_single(revision)
            .with_context(|| format!("could not resolve revision {revision:?}"))?;
        Ok(object.peel_to_commit()?.id())
    }

    pub fn is_shallow(&self) -> bool {
        self.repo.is_shallow()
    }

    pub fn refs_searched(&self) -> Result<Vec<String>> {
        let mut refs = self.reference_names()?;
        refs.push("HEAD".to_owned());
        Ok(refs)
    }

    fn reference_names(&self) -> Result<Vec<String>> {
        let mut refs = BTreeSet::new();
        for reference in self.repo.references()? {
            let reference = reference?;
            let name = reference.name()?;
            if name.starts_with("refs/heads/")
                || name.starts_with("refs/remotes/")
                || name.starts_with("refs/tags/")
            {
                refs.insert(name.to_owned());
            }
        }
        Ok(refs.into_iter().collect())
    }
}

fn parse_commit_ids(output: &[u8]) -> Result<Vec<Oid>> {
    output
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let text = std::str::from_utf8(line).context("git returned a non-UTF-8 object ID")?;
            Oid::from_str(text).context("git returned an invalid object ID")
        })
        .collect()
}

fn is_branch_anchor(subject: &str, branch: &str) -> bool {
    subject == format!("docs(git): note anchor for branch {branch}")
        || subject == format!("docs(note): branch {branch} initial commit")
}
