use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};
use clap::ValueEnum;
use serde::Serialize;

use crate::repository::GitRepository;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
#[value(rename_all = "snake_case")]
pub(crate) enum Locality {
    /// Search only the requested path.
    #[default]
    Exact,
    /// Also search the requested path's immediate containing directory.
    Nearest,
    /// Also search every ancestor directory below the repository root.
    Directory,
}

impl Locality {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Nearest => "nearest",
            Self::Directory => "directory",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PathKind {
    File,
    Directory,
}

impl PathKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Directory => "directory",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ResolvedPath {
    pub relative: String,
    pub kind: PathKind,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct PathLevel {
    pub kind: PathKind,
    pub path: String,
    pub target: bool,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct PathSearch {
    pub path: String,
    pub kind: PathKind,
    pub locality: Locality,
    pub levels: Vec<PathLevel>,
}

pub(crate) fn levels_for(path: &ResolvedPath, locality: Locality) -> Vec<PathLevel> {
    let mut levels = vec![PathLevel {
        kind: path.kind,
        path: path.relative.clone(),
        target: true,
    }];
    if path.relative == "." {
        return levels;
    }

    let ancestors = ancestor_directories(&path.relative);
    let selected = match locality {
        Locality::Exact => Vec::new(),
        Locality::Nearest => ancestors.into_iter().take(1).collect(),
        Locality::Directory => ancestors,
    };
    for directory in selected {
        if !levels
            .iter()
            .any(|level| level.kind == PathKind::Directory && level.path == directory)
        {
            levels.push(PathLevel {
                kind: PathKind::Directory,
                path: directory,
                target: false,
            });
        }
    }
    levels
}

fn ancestor_directories(relative: &str) -> Vec<String> {
    let mut components: Vec<&str> = relative
        .split('/')
        .filter(|component| !component.is_empty() && *component != ".")
        .collect();
    let mut directories = Vec::new();
    while components.len() > 1 {
        components.pop();
        if components.is_empty() {
            break;
        }
        directories.push(components.join("/"));
    }
    directories
}

impl GitRepository {
    pub fn resolve_path(&self, input: &Path) -> Result<ResolvedPath> {
        let workdir = self.canonical_workdir()?;
        let cwd = env::current_dir()?;
        let cwd = fs::canonicalize(&cwd).unwrap_or_else(|_| normalize_lexical(&cwd));
        let absolute = if input.is_absolute() {
            input.to_path_buf()
        } else {
            cwd.join(input)
        };
        let absolute = fs::canonicalize(&absolute).unwrap_or_else(|_| normalize_lexical(&absolute));
        let relative = absolute.strip_prefix(&workdir).with_context(|| {
            format!(
                "path {:?} is outside repository working tree {}",
                input,
                workdir.display()
            )
        })?;
        let relative = path_to_git_string(relative);
        self.classify_relative(&relative)
    }

    pub fn resolve_repo_path(&self, relative: &str) -> Result<ResolvedPath> {
        let relative = relative.replace('\\', "/");
        let relative = relative.strip_prefix("./").unwrap_or(&relative);
        let relative = if relative.is_empty() || relative == "." {
            ".".to_owned()
        } else {
            relative.to_owned()
        };
        self.classify_relative(&relative)
    }

    fn classify_relative(&self, relative: &str) -> Result<ResolvedPath> {
        if relative == "." {
            return Ok(ResolvedPath {
                relative: ".".to_owned(),
                kind: PathKind::Directory,
            });
        }

        let workdir = self.canonical_workdir()?;
        if let Ok(metadata) = fs::metadata(workdir.join(relative)) {
            return Ok(ResolvedPath {
                relative: relative.to_owned(),
                kind: if metadata.is_dir() {
                    PathKind::Directory
                } else {
                    PathKind::File
                },
            });
        }

        if let Some(is_directory) = self.head_tree_entry_is_directory(relative)? {
            return Ok(ResolvedPath {
                relative: relative.to_owned(),
                kind: if is_directory {
                    PathKind::Directory
                } else {
                    PathKind::File
                },
            });
        }

        let is_directory = self.history_path_is_directory(relative)?;
        Ok(ResolvedPath {
            relative: relative.to_owned(),
            kind: if is_directory {
                PathKind::Directory
            } else {
                PathKind::File
            },
        })
    }

    fn canonical_workdir(&self) -> Result<PathBuf> {
        self.require_worktree()?;
        let workdir = self.repo().work_tree();
        Ok(fs::canonicalize(workdir).unwrap_or_else(|_| normalize_lexical(workdir)))
    }

    fn head_tree_entry_is_directory(&self, relative: &str) -> Result<Option<bool>> {
        let Some(head) = self.head() else {
            return Ok(None);
        };
        self.tree_entry_is_directory(&head, relative)
    }

    fn tree_entry_is_directory(&self, revision: &str, relative: &str) -> Result<Option<bool>> {
        let args = vec![
            "--literal-pathspecs".to_owned(),
            "ls-tree".to_owned(),
            "-z".to_owned(),
            revision.to_owned(),
            "--".to_owned(),
            relative.to_owned(),
        ];
        let output = self.repo().output(args).map_err(anyhow::Error::msg)?;
        if !output.status.success() {
            return Ok(None);
        }
        let Some(entry) = output.stdout.split(|byte| *byte == 0).next() else {
            return Ok(None);
        };
        let Some(tab) = entry.iter().position(|byte| *byte == b'\t') else {
            return Ok(None);
        };
        let mut fields = entry[..tab].split(|byte| byte.is_ascii_whitespace());
        let _mode = fields.next();
        let kind = fields.next();
        Ok(Some(kind == Some(b"tree".as_slice())))
    }

    fn history_path_is_directory(&self, relative: &str) -> Result<bool> {
        for oid in self.pathspec_commits(&[relative], false)? {
            if let Some(is_directory) = self.tree_entry_is_directory(&oid, relative)? {
                return Ok(is_directory);
            }
        }
        Ok(false)
    }
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::RootDir | Component::Prefix(_) | Component::Normal(_) => {
                normalized.push(component.as_os_str());
            }
        }
    }
    normalized
}

fn path_to_git_string(path: &Path) -> String {
    let parts = path
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
    }
}
