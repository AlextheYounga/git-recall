mod common;

use common::{commit, recall, repository, run_git};
use serde_json::json;

// Tags that point to blobs are not commit history tips. They must remain
// visible in coverage without making scope and path queries fail or inventing
// a commit record for the blob.
#[test]
fn non_commit_tags_do_not_break_history_queries() {
    let directory = repository();
    std::fs::write(directory.path().join("auth.rs"), "authentication\n").unwrap();
    let commit = commit(directory.path(), "feat(auth): add sessions");
    std::fs::write(directory.path().join("blob.txt"), "not a commit\n").unwrap();
    let blob = run_git(directory.path(), &["hash-object", "-w", "blob.txt"]);
    let blob = String::from_utf8(blob.stdout).expect("blob ID should be UTF-8");
    run_git(
        directory.path(),
        &["update-ref", "refs/tags/blob", blob.trim()],
    );

    let result = recall(directory.path(), &["--scope", "auth", "--format", "json"]);
    assert_eq!(result["commits"][0]["id"], commit);
    assert!(
        result["coverage"]["refs_searched"]
            .as_array()
            .unwrap()
            .contains(&json!("refs/tags/blob"))
    );

    let path_result = recall(directory.path(), &["--path", "auth.rs", "--format", "json"]);
    assert_eq!(path_result["commits"][0]["id"], commit);
}

// Identical note text shares a blob ID on multiple commits. Loading notes for
// one recall must not consume that shared blob before another commit is read.
#[test]
fn identical_notes_on_multiple_commits_are_readable() {
    let directory = repository();
    std::fs::write(directory.path().join("first.txt"), "first\n").unwrap();
    let first = commit(directory.path(), "docs: first note");
    std::fs::write(directory.path().join("second.txt"), "second\n").unwrap();
    let second = commit(directory.path(), "docs: second note");
    for commit in [&first, &second] {
        run_git(
            directory.path(),
            &[
                "notes",
                "--ref=refs/notes/commits",
                "add",
                "-m",
                "decision: Shared note",
                commit,
            ],
        );
    }

    let result = recall(directory.path(), &["--commit", &first, "--format", "json"]);
    assert_eq!(result["commits"][0]["id"], first);
    assert!(
        result["commits"][0]["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|evidence| evidence["text"] == "decision: Shared note")
    );
}

// The original status options did not enable rename detection. A staged
// `git mv` therefore reports the old path as deleted and the new path as new;
// retaining the old path is necessary for `--changed` history lookup.
#[test]
fn staged_rename_preserves_delete_and_add_history() {
    let directory = repository();
    std::fs::write(directory.path().join("old.txt"), "original\n").unwrap();
    let original = commit(directory.path(), "docs: add original context");
    run_git(directory.path(), &["mv", "old.txt", "new.txt"]);

    let result = recall(directory.path(), &["--changed", "--format", "json"]);
    let changed = result["changed_paths"].as_array().unwrap();
    assert_eq!(changed.len(), 2, "{changed:?}");
    assert!(
        changed
            .iter()
            .any(|path| path["path"] == "old.txt" && path["status"] == "Status(INDEX_DELETED)")
    );
    assert!(
        changed
            .iter()
            .any(|path| path["path"] == "new.txt" && path["status"] == "Status(INDEX_NEW)")
    );
    assert!(
        result["commits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|record| record["id"] == original)
    );
}

// Git's verbatim cleanup can retain leading blank lines and whitespace-only
// paragraph separators. Recall must preserve the established subject and
// body parsing rules while sourcing objects through the Git CLI.
#[test]
fn commit_message_whitespace_is_parsed_consistently() {
    let directory = repository();
    std::fs::write(directory.path().join("message.txt"), "message\n").unwrap();
    run_git(directory.path(), &["add", "message.txt"]);
    let output = run_git(
        directory.path(),
        &[
            "commit",
            "-q",
            "--cleanup=verbatim",
            "-m",
            "\n\nLeading  subject\ncontinued line\n   \ndecision: Keep body.",
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let id = String::from_utf8(run_git(directory.path(), &["rev-parse", "HEAD"]).stdout)
        .expect("commit ID should be UTF-8");

    let result = recall(
        directory.path(),
        &["--commit", id.trim(), "--full", "--format", "json"],
    );
    assert_eq!(
        result["commits"][0]["subject"],
        "Leading  subject continued line"
    );
    let text = result["commits"][0]["evidence"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        text.starts_with("Leading  subject\ncontinued line"),
        "{text:?}"
    );
}

// Object-only queries do not require a working tree. Bare repositories must
// still support direct commit lookup and the same reachability/metadata reads
// as non-bare repositories, while path queries explicitly require a worktree.
#[test]
fn object_only_recall_works_in_a_bare_repository() {
    let source = repository();
    std::fs::write(source.path().join("auth.rs"), "authentication\n").unwrap();
    let commit = commit(source.path(), "feat(auth): add sessions");
    let bare = tempfile::tempdir().expect("bare repository directory");
    run_git(bare.path(), &["init", "--bare", "-q"]);
    let bare_path = bare.path().to_str().expect("bare path should be UTF-8");
    let push = run_git(source.path(), &["push", bare_path, "main"]);
    assert!(
        push.status.success(),
        "{}",
        String::from_utf8_lossy(&push.stderr)
    );

    let result = recall(bare.path(), &["--commit", &commit, "--format", "json"]);
    assert_eq!(result["commits"][0]["id"], commit);

    let scope = std::process::Command::new(env!("CARGO_BIN_EXE_git-recall"))
        .args(["--scope", "auth", "--format", "json"])
        .current_dir(bare.path())
        .output()
        .expect("git-recall should start");
    assert!(
        !scope.status.success(),
        "bare path-scope query must require a worktree"
    );
    assert!(
        String::from_utf8_lossy(&scope.stderr)
            .contains("path queries require a repository with a working tree"),
        "{}",
        String::from_utf8_lossy(&scope.stderr)
    );
}
