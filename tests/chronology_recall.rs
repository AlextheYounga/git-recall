mod common;

use common::{commit_at, recall, recall_output, repository, set_note_at};
use serde_json::json;

// Recall must order records by the latest time their evidence changed, not by
// match priority or raw commit time alone. This protects agents from treating
// an older, recently-updated planning note as stale work.
#[test]
fn recall_orders_commits_by_latest_evidence_change() {
    let directory = repository();
    std::fs::create_dir_all(directory.path().join("src/auth")).unwrap();
    std::fs::write(directory.path().join("src/auth/session.rs"), "session\n").unwrap();
    let older_direct = commit_at(
        directory.path(),
        "feat(auth): direct old\n\ndecision: Store sessions separately.",
        1_700_000_100,
    );
    std::fs::write(directory.path().join("src/auth/token.rs"), "token\n").unwrap();
    let newer_nearby = commit_at(
        directory.path(),
        "feat(auth): sibling new\n\nconstraint: Tokens share auth directory.",
        1_700_000_200,
    );

    let result = recall(
        directory.path(),
        &[
            "--path",
            "src/auth/session.rs",
            "--locality",
            "nearest",
            "--format",
            "json",
            "--max-bytes",
            "0",
        ],
    );
    assert_eq!(result["commits"][0]["id"], newer_nearby.as_str());
    assert_eq!(result["commits"][1]["id"], older_direct.as_str());
    let text = recall_output(
        directory.path(),
        &[
            "--path",
            "src/auth/session.rs",
            "--locality",
            "nearest",
            "--format",
            "text",
            "--max-bytes",
            "0",
        ],
    );
    assert!(
        String::from_utf8_lossy(&text.stdout).contains("2023-11-14T22:16:40Z"),
        "text output must expose the record's evidence timestamp"
    );

    let branch_directory = repository();
    let anchor_date = "@1700001000 +0000";
    common::run_git_with_env(
        branch_directory.path(),
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "docs(git): note anchor for branch main",
        ],
        &[
            ("GIT_AUTHOR_DATE", anchor_date),
            ("GIT_COMMITTER_DATE", anchor_date),
        ],
    );
    let anchor = common::head(branch_directory.path());
    std::fs::write(branch_directory.path().join("recent.rs"), "recent\n").unwrap();
    let recent = commit_at(branch_directory.path(), "feat: recent", 1_700_001_200);
    set_note_at(
        branch_directory.path(),
        &anchor,
        "# Updated planning note",
        1_700_001_100,
    );

    let before = recall(
        branch_directory.path(),
        &["--format", "json", "--max-bytes", "0"],
    );
    assert_eq!(before["commits"][0]["id"], recent.as_str());
    assert_eq!(before["commits"][1]["id"], anchor.as_str());

    set_note_at(
        branch_directory.path(),
        &anchor,
        "# Newest planning update",
        1_700_001_500,
    );
    let after = recall(
        branch_directory.path(),
        &["--format", "json", "--max-bytes", "0"],
    );
    assert_eq!(after["commits"][0]["id"], anchor.as_str());
    assert_eq!(after["commits"][0]["updated_at"], json!(1_700_001_500));
    assert_eq!(after["commits"][1]["id"], recent.as_str());
    assert_eq!(after["commits"][1]["updated_at"], json!(1_700_001_200));
}

// Review records stored in the shared note must stay labelled as review
// evidence instead of being parsed as branch intent, while explicit filters
// can still locate their text.
#[test]
fn recall_separates_review_evidence_from_planning_notes_and_search_finds_it() {
    let directory = repository();
    common::run_git(
        directory.path(),
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "docs(git): note anchor for branch main",
        ],
    );
    let anchor = common::head(directory.path());
    let note = "# Branch plan\n\ndecision: Keep review findings separate.\n\n<!-- git-flow:review -->\n## Review\n\nReviewed commit: 0123456\nRecorded: 2023-11-14T22:13:20Z\n\n## Findings\n\nintent: This review finding must not become branch intent.\n\n- Verify the edge case.";
    common::set_note_at(directory.path(), &anchor, note, 1_700_000_100);

    let recalled = recall(directory.path(), &["--format", "json"]);
    let evidence = recalled["commits"][0]["evidence"]
        .as_array()
        .expect("evidence array");
    assert!(
        evidence.iter().any(|item| {
            item["source"] == "note"
                && item["kind"] == "decision"
                && item["text"] == "decision: Keep review findings separate."
        }),
        "{evidence:?}"
    );
    assert!(
        evidence.iter().any(|item| {
            item["source"] == "review"
                && item["kind"].is_null()
                && item["text"]
                    .as_str()
                    .is_some_and(|text| text.contains("intent: This review finding"))
        }),
        "{evidence:?}"
    );
    assert!(
        !evidence.iter().any(|item| item["kind"] == "intent"
            && item["text"]
                .as_str()
                .is_some_and(|text| text.contains("finding"))),
        "review findings must not be parsed as planning kinds: {evidence:?}"
    );

    let filtered = recall(directory.path(), &["--kind", "intent", "--format", "json"]);
    assert!(
        filtered["commits"]
            .as_array()
            .expect("commits array")
            .is_empty(),
        "{filtered}"
    );

    let searched = recall(
        directory.path(),
        &["--search", "edge case", "--format", "json"],
    );
    assert_eq!(searched["commits"][0]["id"], anchor);
    assert!(
        searched["commits"][0]["evidence"]
            .as_array()
            .expect("evidence array")
            .iter()
            .any(|item| item["source"] == "review"),
        "{searched}"
    );

    let full = recall(
        directory.path(),
        &["--commit", &anchor, "--full", "--format", "json"],
    );
    assert!(
        full["commits"][0]["evidence"]
            .as_array()
            .expect("evidence array")
            .iter()
            .any(|item| item["source"] == "note"
                && item["text"]
                    .as_str()
                    .is_some_and(|text| text.contains("Verify the edge case"))),
        "full recall must still return the complete note: {full}"
    );
}
