use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::git::Repo;

/// Canonical paths of every worktree belonging to the repository, including
/// the current checkout. Used to validate that local harness session stores
/// describe this repository before attributing provenance.
pub(crate) fn worktree_roots(repo: &Repo) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = repo
        .worktree_paths()
        .iter()
        .map(|path| canonical_or_lexical(path))
        .collect();
    paths.push(canonical_or_lexical(repo.work_tree()));
    paths.sort();
    paths.dedup();
    paths
}

pub(crate) fn path_in_roots(path: &Path, roots: &[PathBuf]) -> bool {
    let path = canonical_or_lexical(path);
    roots
        .iter()
        .any(|root| path == *root || path.starts_with(root))
}

pub(crate) fn canonical_or_lexical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| normalize_lexical(path))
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

/// Whether a shell command may create a commit. Session records use this only
/// to locate candidate operations and prompt-window boundaries; it is never
/// treated as proof of which session made a commit.
pub(crate) fn command_may_create_commit(command: &str) -> bool {
    for segment in command.split([';', '&', '|', '\n']) {
        let tokens: Vec<&str> = segment.split_whitespace().collect();
        let Some(mut index) = tokens
            .iter()
            .position(|token| *token == "git" || token.ends_with("/git"))
        else {
            continue;
        };
        index += 1;
        while index < tokens.len() {
            let token = tokens[index];
            if token.starts_with('-') {
                if matches!(
                    token,
                    "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace"
                ) {
                    index += 2;
                } else {
                    index += 1;
                }
                continue;
            }
            match token {
                "commit" | "merge" | "cherry-pick" | "rebase" | "revert" => return true,
                "flow" => {
                    return tokens[index + 1..].iter().any(|token| {
                        matches!(
                            *token,
                            "start" | "finish" | "integrate" | "update" | "rebase" | "ship"
                        )
                    });
                }
                _ => break,
            }
        }
    }
    false
}
