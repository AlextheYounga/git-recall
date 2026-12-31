mod common;

use std::process::Command;

use common::{commit, recall, repository, run_git};
use serde_json::json;

// Scope path matching must include a detached HEAD even when no branch ref
// points at it; otherwise a valid current commit disappears from recall.
#[test]
fn scope_path_matching_includes_detached_head() {
    let directory = repository();
    std::fs::create_dir_all(directory.path().join("src")).unwrap();
    std::fs::write(directory.path().join("src/auth.rs"), "authentication\n").unwrap();
    let detached_commit = commit(directory.path(), "docs: add authentication notes");
    run_git(
        directory.path(),
        &["checkout", "-q", "--detach", &detached_commit],
    );
    run_git(directory.path(), &["branch", "-D", "main"]);

    let result = recall(directory.path(), &["--scope", "auth", "--format", "json"]);
    assert_eq!(result["commits"].as_array().unwrap().len(), 1);
    assert_eq!(result["commits"][0]["id"], detached_commit);
    assert_eq!(
        result["commits"][0]["matched_by"],
        json!(["path-scope:auth"])
    );
    assert_eq!(result["coverage"]["refs_searched"], json!(["HEAD"]));
}

// Path and scope selectors are a union; kind and literal-text filters then
// narrow evidence without losing source provenance, including renamed paths.
#[test]
fn path_and_scope_form_a_union_before_kind_and_text_filters() {
    let directory = repository();
    std::fs::create_dir_all(directory.path().join("src")).unwrap();
    std::fs::write(directory.path().join("src/auth.rs"), "pub fn auth() {}\n").unwrap();
    let scoped = commit(
        directory.path(),
        "feat(auth): establish authentication\n\nintent: Keep sessions tied to the right user.\n\nrejected: Sharing sessions across users.",
    );

    std::fs::create_dir_all(directory.path().join("docs")).unwrap();
    std::fs::write(directory.path().join("docs/old.md"), "Audit trail.\n").unwrap();
    let path_commit = commit(
        directory.path(),
        "docs: capture audit expectations\n\nconstraint: Audits must retain a human-readable trail.",
    );
    std::fs::create_dir_all(directory.path().join("docs/auth-map")).unwrap();
    std::fs::write(
        directory.path().join("docs/auth-map/identity.md"),
        "Identity mapping.\n",
    )
    .unwrap();
    let path_scope_commit = commit(
        directory.path(),
        "docs: document identity mapping\n\nlearned: Identity mapping belongs beside auth documentation.",
    );
    std::fs::write(directory.path().join("docs/legacy.md"), "Legacy context.\n").unwrap();
    let legacy_scope_commit = commit(
        directory.path(),
        "docs: retain a scoped legacy label\n\nlearned(auth): Keep the legacy label searchable.",
    );
    run_git(
        directory.path(),
        &[
            "notes",
            "--ref=refs/notes/commits",
            "add",
            "-m",
            "# Audit note\n\nconstraint: Keep the note term available to search.",
            &path_commit,
        ],
    );
    run_git(directory.path(), &["mv", "docs/old.md", "docs/current.md"]);
    commit(
        directory.path(),
        "docs: rename audit context\n\ndecision: Keep the path history connected.",
    );

    let result = recall(
        directory.path(),
        &[
            "--path",
            "docs/current.md",
            "--scope",
            "auth",
            "--kind",
            "intent",
            "--kind",
            "constraint",
            "--format",
            "json",
        ],
    );
    let records = result["commits"].as_array().unwrap();
    assert_eq!(records.len(), 2);
    let scoped_record = records
        .iter()
        .find(|record| record["id"] == scoped)
        .unwrap();
    assert_eq!(
        scoped_record["matched_by"],
        json!(["path-scope:auth", "scope:auth"])
    );
    assert_eq!(scoped_record["evidence"][0]["kind"], "intent");
    let path_record = records
        .iter()
        .find(|record| record["id"] == path_commit)
        .unwrap();
    assert_eq!(path_record["matched_by"], json!(["file:docs/current.md"]));
    assert!(
        path_record["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|evidence| evidence["source"] == "note" && evidence["kind"] == "constraint")
    );
    let from_subdirectory = recall(
        &directory.path().join("docs"),
        &[
            "--path",
            "current.md",
            "--kind",
            "decision",
            "--format",
            "json",
        ],
    );
    assert_eq!(from_subdirectory["commits"].as_array().unwrap().len(), 1);
    assert_eq!(
        from_subdirectory["commits"][0]["subject"],
        "docs: rename audit context"
    );

    let searched = recall(
        directory.path(),
        &[
            "--path",
            "docs/current.md",
            "--scope",
            "auth",
            "--kind",
            "constraint",
            "--search",
            "NOTE TERM",
            "--format",
            "json",
        ],
    );
    let searched_records = searched["commits"].as_array().unwrap();
    assert_eq!(searched_records.len(), 1);
    assert_eq!(searched_records[0]["id"], path_commit);
    assert_eq!(searched_records[0]["evidence"][0]["source"], "note");

    let scope_path = recall(
        directory.path(),
        &["--scope", "auth", "--kind", "learned", "--format", "json"],
    );
    let scope_records = scope_path["commits"].as_array().unwrap();
    assert_eq!(scope_records.len(), 2);
    let named_path = scope_records
        .iter()
        .find(|record| record["id"] == path_scope_commit)
        .unwrap();
    assert_eq!(named_path["matched_by"], json!(["path-scope:auth"]));
    let legacy_label = scope_records
        .iter()
        .find(|record| record["id"] == legacy_scope_commit)
        .unwrap();
    assert_eq!(legacy_label["matched_by"], json!(["scope:auth"]));

    let limited = recall(
        directory.path(),
        &[
            "--path",
            "docs/current.md",
            "--scope",
            "auth",
            "--limit",
            "1",
            "--format",
            "json",
        ],
    );
    assert_eq!(limited["commits"].as_array().unwrap().len(), 1);
    assert_eq!(limited["coverage"]["truncated"], true);
    assert_eq!(limited["coverage"]["omitted_records"], 4);

    let empty_scope = Command::new(env!("CARGO_BIN_EXE_git-recall"))
        .args(["--scope", "", "--format", "json"])
        .current_dir(directory.path())
        .output()
        .expect("git-recall should start");
    assert!(!empty_scope.status.success());
    assert!(
        String::from_utf8_lossy(&empty_scope.stderr).contains("scope cannot be empty"),
        "an empty scope must not broaden into a whole-history path search"
    );
}

// Changed-path recall must expose staged, unstaged, and untracked paths while
// leaving HEAD and the worktree/index status exactly as the caller had them.
#[test]
fn changed_path_recall_reports_changes_without_mutating_the_repository() {
    let directory = repository();
    std::fs::create_dir_all(directory.path().join("src")).unwrap();
    std::fs::write(directory.path().join("src/main.rs"), "fn main() {}\n").unwrap();
    let existing_commit = commit(directory.path(), "feat(cli): create entry point");

    std::fs::write(
        directory.path().join("src/main.rs"),
        "fn main() { println!(\"changed\"); }\n",
    )
    .unwrap();
    std::fs::write(directory.path().join("notes.txt"), "untracked context\n").unwrap();
    std::fs::write(directory.path().join("staged.txt"), "staged context\n").unwrap();
    run_git(directory.path(), &["add", "staged.txt"]);
    let before_head = run_git(directory.path(), &["rev-parse", "HEAD"]).stdout;
    let before_status = run_git(directory.path(), &["status", "--porcelain"]).stdout;

    let result = recall(directory.path(), &["--changed", "--format", "json"]);
    assert_eq!(result["coverage"]["mode"], "query");
    assert_eq!(result["commits"].as_array().unwrap().len(), 1);
    assert_eq!(result["commits"][0]["id"], existing_commit);
    let changed_paths = result["changed_paths"].as_array().unwrap();
    assert!(
        changed_paths
            .iter()
            .any(|path| path["path"] == "src/main.rs")
    );
    assert!(changed_paths.iter().any(|path| path["path"] == "notes.txt"));
    assert!(
        changed_paths
            .iter()
            .any(|path| path["path"] == "staged.txt")
    );
    assert_eq!(
        run_git(directory.path(), &["rev-parse", "HEAD"]).stdout,
        before_head
    );
    assert_eq!(
        run_git(directory.path(), &["status", "--porcelain"]).stdout,
        before_status
    );
}
