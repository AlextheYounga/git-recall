use std::collections::HashSet;

use anyhow::Result;
use git2::{ErrorCode, Oid, Repository};

use crate::model::Reachability;

pub(crate) struct ReachabilitySets {
    head: HashSet<Oid>,
    other: HashSet<Oid>,
}

impl ReachabilitySets {
    pub(crate) fn label(&self, oid: Oid) -> Reachability {
        match (self.head.contains(&oid), self.other.contains(&oid)) {
            (true, true) => Reachability::Both,
            (true, false) => Reachability::CurrentBranch,
            (false, true) => Reachability::OtherRefs,
            (false, false) => Reachability::Unreferenced,
        }
    }
}

pub(crate) fn compute(
    repo: &Repository,
    branch: Option<&str>,
    head: Option<Oid>,
    reference_names: &[String],
) -> Result<ReachabilitySets> {
    let head_tips = head.map(|oid| vec![oid]).unwrap_or_default();
    let head_set = ancestors(repo, &head_tips)?;

    let mut other_tips = Vec::new();
    for name in reference_names {
        if let Some(branch) = branch
            && (name == &format!("refs/heads/{branch}") || is_remote_of_branch(name, branch))
        {
            continue;
        }
        let reference = repo.find_reference(name)?;
        if let Ok(commit) = reference.peel_to_commit() {
            other_tips.push(commit.id());
        }
    }
    let other_set = ancestors(repo, &other_tips)?;
    Ok(ReachabilitySets {
        head: head_set,
        other: other_set,
    })
}

fn ancestors(repo: &Repository, tips: &[Oid]) -> Result<HashSet<Oid>> {
    let mut walk = repo.revwalk()?;
    for oid in tips {
        match walk.push(*oid) {
            Ok(()) => {}
            Err(error) if error.code() == ErrorCode::NotFound => continue,
            Err(error) => return Err(error.into()),
        }
    }
    let mut ancestors = HashSet::new();
    for oid in walk {
        ancestors.insert(oid?);
    }
    Ok(ancestors)
}

fn is_remote_of_branch(reference: &str, branch: &str) -> bool {
    reference
        .strip_prefix("refs/remotes/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(_, remote_branch)| remote_branch == branch)
}
