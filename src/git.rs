use std::ffi;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub(crate) fn output_detail(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stderr.trim().is_empty() {
        return stderr.trim().to_owned();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !stdout.trim().is_empty() {
        return stdout.trim().to_owned();
    }
    match output.status.code() {
        Some(code) => format!("git exited with status {code}"),
        None => "git was terminated by a signal".to_owned(),
    }
}

fn output_at<I, S>(directory: &Path, args: I) -> Result<Output, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<ffi::OsStr>,
{
    Command::new("git")
        .args(args)
        .current_dir(directory)
        .output()
        .map_err(|error| format!("could not run git: {error}"))
}

/// A Git repository opened through the Git CLI. Bare repositories expose their
/// Git directory as the working directory for object-only recall queries.
pub(crate) struct Repo {
    work_tree: PathBuf,
    bare: bool,
}

impl Repo {
    pub(crate) fn open(directory: &Path) -> Result<Self, String> {
        let output = output_at(
            directory,
            ["rev-parse", "--show-toplevel", "--absolute-git-dir"],
        )?;
        if !output.status.success() {
            return Err(output_detail(&output));
        }
        let values: Vec<_> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::to_owned)
            .collect();
        let work_tree = values
            .first()
            .ok_or_else(|| "git did not report a work-tree path".to_owned())?;
        let git_dir = values
            .get(1)
            .ok_or_else(|| "git did not report an absolute Git directory".to_owned())?;
        let _ = git_dir;
        Ok(Self {
            work_tree: PathBuf::from(work_tree),
            bare: false,
        })
    }

    pub(crate) fn open_bare(directory: &Path) -> Result<Self, String> {
        let output = output_at(
            directory,
            ["rev-parse", "--is-bare-repository", "--absolute-git-dir"],
        )?;
        if !output.status.success() {
            return Err(output_detail(&output));
        }
        let values: Vec<_> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::to_owned)
            .collect();
        let is_bare = values
            .first()
            .ok_or_else(|| "git did not report whether the repository is bare".to_owned())?;
        if is_bare != "true" {
            return Err("repository is not bare".to_owned());
        }
        let git_dir = values
            .get(1)
            .ok_or_else(|| "git did not report an absolute Git directory".to_owned())?;
        let git_dir = PathBuf::from(git_dir);
        Ok(Self {
            work_tree: git_dir,
            bare: true,
        })
    }

    pub(crate) fn is_bare(&self) -> bool {
        self.bare
    }

    pub(crate) fn work_tree(&self) -> &Path {
        &self.work_tree
    }

    pub(crate) fn output<I, S>(&self, args: I) -> Result<Output, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<ffi::OsStr>,
    {
        output_at(&self.work_tree, args)
    }

    pub(crate) fn output_with_input<I, S>(&self, args: I, input: &[u8]) -> Result<Output, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<ffi::OsStr>,
    {
        let mut child = Command::new("git")
            .args(args)
            .current_dir(&self.work_tree)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("could not run git: {error}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(input)
                .map_err(|error| format!("could not write to git: {error}"))?;
        }
        child
            .wait_with_output()
            .map_err(|error| format!("could not run git: {error}"))
    }

    pub(crate) fn common_git_dir(&self) -> Result<PathBuf, String> {
        let output = self.output(["rev-parse", "--git-common-dir"])?;
        if !output.status.success() {
            return Err(output_detail(&output));
        }
        let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
        Ok(if path.is_absolute() {
            path
        } else {
            self.work_tree.join(path)
        })
    }

    pub(crate) fn worktree_paths(&self) -> Vec<PathBuf> {
        let Ok(output) = self.output(["worktree", "list", "--porcelain"]) else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| line.strip_prefix("worktree ").map(PathBuf::from))
            .collect()
    }

    pub(crate) fn read_note(
        &self,
        notes_ref: &str,
        commit: &str,
    ) -> Result<Option<String>, String> {
        let output = self.output(["notes", &format!("--ref={notes_ref}"), "show", commit])?;
        if output.status.success() {
            return Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()));
        }
        if output.status.code() == Some(1) && output.stdout.is_empty() {
            return Ok(None);
        }
        Err(format!(
            "read note from {notes_ref}: {}",
            output_detail(&output)
        ))
    }

    pub(crate) fn write_note(
        &self,
        notes_ref: &str,
        commit: &str,
        content: &str,
    ) -> Result<(), String> {
        let output = self.output_with_input(
            [
                "notes",
                &format!("--ref={notes_ref}"),
                "add",
                "-f",
                "-F",
                "-",
                commit,
            ],
            content.as_bytes(),
        )?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "write note to {notes_ref}: {}",
                output_detail(&output)
            ))
        }
    }

    pub(crate) fn has_commits(&self) -> Result<bool, String> {
        let output = self.output(["rev-parse", "--verify", "HEAD"])?;
        Ok(output.status.success())
    }

    pub(crate) fn current_branch(&self) -> Result<Option<String>, String> {
        if !self.has_commits()? {
            return Ok(None);
        }
        let output = self.output(["rev-parse", "--abbrev-ref", "HEAD"])?;
        if !output.status.success() {
            return Err(output_detail(&output));
        }
        Ok(Some(
            String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        ))
    }

    pub(crate) fn note_objects(
        &self,
        notes_ref: &str,
    ) -> Result<std::collections::BTreeMap<String, String>, String> {
        let output = self.output(["notes", &format!("--ref={notes_ref}"), "list"])?;
        if !output.status.success() {
            return Err(format!(
                "list notes in {notes_ref}: {}",
                output_detail(&output)
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let note_object = fields.next()?;
                let commit = fields.next()?;
                (fields.next().is_none()).then(|| (commit.to_owned(), note_object.to_owned()))
            })
            .collect())
    }

    /// Return the newest known commit time that changed each note attached to
    /// an annotated object in `notes_ref`. Notes can be updated long after their
    /// annotated commit, so recall orders by note history rather than commit time.
    pub(crate) fn note_update_times(
        &self,
        notes_ref: &str,
    ) -> Result<std::collections::BTreeMap<String, i64>, String> {
        let output = self.output([
            "log",
            "--full-history",
            "--format=commit:%ct",
            "--name-only",
            notes_ref,
            "--",
        ])?;
        if !output.status.success() {
            return Err(format!(
                "read note update times in {notes_ref}: {}",
                output_detail(&output)
            ));
        }
        let stdout = String::from_utf8(output.stdout).map_err(|_| {
            format!("read note update times in {notes_ref}: git output is not valid UTF-8")
        })?;
        let mut updates = std::collections::BTreeMap::new();
        let mut committed_at = None;
        for line in stdout.lines() {
            let line = line.trim();
            if let Some(timestamp) = line.strip_prefix("commit:") {
                committed_at = timestamp.parse::<i64>().ok();
                continue;
            }
            if line.is_empty() {
                continue;
            }
            let Some(timestamp) = committed_at else {
                continue;
            };
            let object = line.replace('/', "");
            updates
                .entry(object)
                .and_modify(|current: &mut i64| *current = (*current).max(timestamp))
                .or_insert(timestamp);
        }
        Ok(updates)
    }
}

pub(crate) fn is_branch_note_anchor(subject: &str, branch: &str) -> bool {
    subject == format!("docs(git): note anchor for branch {branch}")
        || subject == format!("docs(note): branch {branch} initial commit")
}
