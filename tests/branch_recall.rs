mod common;

use common::{commit, head, recall, repository, run_git};
use serde_json::json;

// Default recall must include both the current branch's post-anchor history and
// its complete planning note, so an agent can resume without separate Git calls.
#[test]
fn branch_briefing_includes_anchor_note_and_recent_history() {
    let directory = repository();
    run_git(
        directory.path(),
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "docs(git): note anchor for branch main",
        ],
    );
    let anchor = head(directory.path());
    run_git(
        directory.path(),
        &[
            "notes",
            "--ref=refs/notes/commits",
            "add",
            "-m",
            "# Branch plan\n\nintent: Preserve branch context for the next agent.\n\n## Open questions\n\nShould this query include remote branches?",
            &anchor,
        ],
    );

    std::fs::write(directory.path().join("src.rs"), "fn main() {}\n")
        .expect("source file should be written");
    let recent = commit(
        directory.path(),
        "feat(cli): add the first command\n\nintent: Give agents one compact way to retrieve project context.",
    );
    let note_ref = run_git(directory.path(), &["rev-parse", "refs/notes/commits"]).stdout;

    let result = recall(directory.path(), &["--format", "json"]);
    assert_eq!(result["branch"], "main");
    assert_eq!(result["coverage"]["mode"], "branch");
    assert_eq!(
        result["coverage"]["refs_searched"],
        json!(["refs/heads/main"])
    );
    assert_eq!(result["commits"].as_array().unwrap().len(), 2);

    let anchor_record = result["commits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["id"] == anchor)
        .expect("branch anchor should be included");
    assert_eq!(anchor_record["matched_by"], json!(["branch:anchor"]));
    assert!(
        anchor_record["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|evidence| {
                evidence["source"] == "note"
                    && evidence["text"]
                        .as_str()
                        .unwrap()
                        .contains("Should this query include remote branches?")
            }),
        "the complete planning note, including unlabelled questions, must survive"
    );

    let full_note = recall(
        directory.path(),
        &["--commit", &anchor, "--full", "--format", "json"],
    );
    assert!(
        full_note["commits"][0]["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|evidence| {
                evidence["source"] == "note"
                    && evidence["text"]
                        .as_str()
                        .unwrap()
                        .contains("Should this query include remote branches?")
            })
    );

    let full = recall(
        directory.path(),
        &["--commit", &recent, "--full", "--format", "json"],
    );
    assert_eq!(full["commits"][0]["evidence"][0]["source"], "commit");
    assert!(
        full["commits"][0]["evidence"][0]["text"]
            .as_str()
            .unwrap()
            .contains("intent: Give agents one compact way")
    );
    assert_eq!(
        run_git(directory.path(), &["rev-parse", "refs/notes/commits"]).stdout,
        note_ref
    );
}

// Without a branch anchor, the default must make its bounded recent-history
// window explicit instead of implying that the entire branch was searched.
#[test]
fn branch_briefing_reports_its_recent_history_window_when_no_anchor_exists() {
    let directory = repository();
    std::fs::write(directory.path().join("README.md"), "first pass\n").unwrap();
    commit(directory.path(), "docs: add a readme");

    let result = recall(directory.path(), &["--format", "json"]);
    assert!(
        result["coverage"]["selection_window"]
            .as_str()
            .unwrap()
            .contains("up to latest 20 first-parent commits")
    );
    assert_eq!(result["commits"].as_array().unwrap().len(), 1);
}
