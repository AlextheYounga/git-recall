use anyhow::{Context, Result, bail};

use crate::model::ChangedPath;

/// Parse `git status --porcelain=v1 -z --untracked-files=all --no-renames`
/// output, preserving the legacy status labels recall has always reported.
pub(crate) fn parse_status(output: &[u8]) -> Result<Vec<ChangedPath>> {
    let mut paths = Vec::new();
    let mut entries = output
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty());
    while let Some(entry) = entries.next() {
        if entry.len() < 4 {
            bail!("git status returned an invalid entry");
        }
        let status = String::from_utf8_lossy(&entry[..2]).into_owned();
        let label = libgit2_status_label(&status);
        let path =
            String::from_utf8(entry[3..].to_vec()).context("git returned a non-UTF-8 path")?;
        paths.push(ChangedPath {
            path,
            status: label.clone(),
        });
        if status.contains('R') || status.contains('C') {
            let source = entries
                .next()
                .context("git status returned a rename without a source")?;
            let source =
                String::from_utf8(source.to_vec()).context("git returned a non-UTF-8 path")?;
            paths.push(ChangedPath {
                path: source,
                status: label,
            });
        }
    }
    Ok(paths)
}

fn libgit2_status_label(status: &str) -> String {
    if status == "??" {
        return "Status(WT_NEW)".to_owned();
    }
    if status == "!!" {
        return "Status(IGNORED)".to_owned();
    }
    let mut characters = status.chars();
    let index = characters.next().unwrap_or(' ');
    let worktree = characters.next().unwrap_or(' ');
    // libgit2 reports unmerged entries as CONFLICTED without additional flags.
    if index == 'U'
        || worktree == 'U'
        || (index == 'A' && worktree == 'A')
        || (index == 'D' && worktree == 'D')
    {
        return "Status(CONFLICTED)".to_owned();
    }

    let mut flags = Vec::new();
    match index {
        'A' => flags.push("INDEX_NEW"),
        'M' => flags.push("INDEX_MODIFIED"),
        'D' => flags.push("INDEX_DELETED"),
        'R' | 'C' => flags.push("INDEX_RENAMED"),
        'T' => flags.push("INDEX_TYPECHANGE"),
        _ => {}
    }
    match worktree {
        'A' | '?' => flags.push("WT_NEW"),
        'M' => flags.push("WT_MODIFIED"),
        'D' => flags.push("WT_DELETED"),
        'R' | 'C' => flags.push("WT_RENAMED"),
        'T' => flags.push("WT_TYPECHANGE"),
        _ => {}
    }
    if flags.is_empty() {
        "Status(0x0)".to_owned()
    } else {
        format!("Status({})", flags.join(" | "))
    }
}
