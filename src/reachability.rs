use std::collections::HashSet;

use crate::model::Reachability;

pub(crate) struct ReachabilitySets {
    head: HashSet<String>,
    other: HashSet<String>,
}

impl ReachabilitySets {
    pub(crate) fn label(&self, oid: &str) -> Reachability {
        match (self.head.contains(oid), self.other.contains(oid)) {
            (true, true) => Reachability::Both,
            (true, false) => Reachability::CurrentBranch,
            (false, true) => Reachability::OtherRefs,
            (false, false) => Reachability::Unreferenced,
        }
    }
}

pub(crate) fn compute(head: HashSet<String>, other: HashSet<String>) -> ReachabilitySets {
    ReachabilitySets { head, other }
}
