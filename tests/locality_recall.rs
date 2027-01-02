mod common;

use common::{commit, commit_at, recall, repository, run_git};
use serde_json::{Value, json};

fn subjects(result: &Value) -> Vec<&str> {
    result["commits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|record| record["subject"].as_str().unwrap())
        .collect()
}

fn record<'a>(result: &'a Value, id: &str) -> &'a Value {
    result["commits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["id"] == id)
        .unwrap_or_else(|| panic!("commit {id} should be present"))
}

// Path queries must resolve relative to the caller's directory, then search
// repository-relative paths; --locality widens deliberately without ever
// adding the repository root as an implicit directory match.
#[test]
fn locality_levels_separate_direct_and_nearby_history() {
    let directory = repository();
    std::fs::create_dir_all(directory.path().join("src/auth")).unwrap();
    std::fs::write(directory.path().join("src/auth/session.rs"), "session\n").unwrap();
    let direct_commit = commit_at(
        directory.path(),
        "feat(auth): add sessions\n\ndecision: Store sessions separately.",
        1_700_000_100,
    );
    std::fs::write(directory.path().join("src/auth/token.rs"), "token\n").unwrap();
    let sibling_commit = commit_at(
        directory.path(),
        "feat(auth): add tokens\n\nconstraint: Tokens share the auth directory.",
        1_700_000_200,
    );
    std::fs::write(directory.path().join("src/other.rs"), "other\n").unwrap();
    let parent_commit = commit_at(
        directory.path(),
        "feat(src): add other code\n\nlearned: Other code sits under src.",
        1_700_000_300,
    );

    let exact = recall(
        &directory.path().join("src/auth"),
        &["--path", "session.rs", "--format", "json"],
    );
    assert_eq!(subjects(&exact), vec!["feat(auth): add sessions"]);
    let direct = record(&exact, &direct_commit);
    assert_eq!(direct["matched_by"], json!(["file:src/auth/session.rs"]));
    assert_eq!(direct["reachability"], "current_branch");
    assert_eq!(
        exact["coverage"]["path_searches"][0]["path"],
        "src/auth/session.rs"
    );
    assert_eq!(exact["coverage"]["path_searches"][0]["kind"], "file");
    assert_eq!(exact["coverage"]["path_searches"][0]["locality"], "exact");
    assert_eq!(
        exact["coverage"]["path_searches"][0]["levels"],
        json!([{"kind": "file", "path": "src/auth/session.rs", "target": true}])
    );

    let nearest = recall(
        directory.path(),
        &[
            "--path",
            "src/auth/session.rs",
            "--locality",
            "nearest",
            "--format",
            "json",
        ],
    );
    assert_eq!(nearest["commits"].as_array().unwrap().len(), 2);
    assert_eq!(
        nearest["commits"][0]["id"], sibling_commit,
        "newer nearby history must precede older direct history"
    );
    let direct = record(&nearest, &direct_commit);
    assert!(
        direct["matched_by"]
            .as_array()
            .unwrap()
            .contains(&json!("file:src/auth/session.rs"))
    );
    assert!(
        direct["matched_by"]
            .as_array()
            .unwrap()
            .contains(&json!("ancestor-directory:src/auth"))
    );
    let sibling = record(&nearest, &sibling_commit);
    assert_eq!(
        sibling["matched_by"],
        json!(["ancestor-directory:src/auth"])
    );
    assert!(
        !subjects(&nearest)
            .iter()
            .any(|subject| subject.starts_with("feat(src)")),
        "nearest must stop at the immediate parent directory"
    );
    assert_eq!(
        nearest["coverage"]["path_searches"][0]["levels"],
        json!([
            {"kind": "file", "path": "src/auth/session.rs", "target": true},
            {"kind": "directory", "path": "src/auth", "target": false}
        ])
    );

    let directory_level = recall(
        directory.path(),
        &[
            "--path",
            "src/auth/session.rs",
            "--locality",
            "directory",
            "--format",
            "json",
        ],
    );
    assert_eq!(directory_level["commits"].as_array().unwrap().len(), 3);
    assert_eq!(directory_level["commits"][0]["id"], parent_commit);
    assert!(
        record(&directory_level, &direct_commit)["matched_by"]
            .as_array()
            .unwrap()
            .contains(&json!("file:src/auth/session.rs"))
    );
    assert_eq!(
        record(&directory_level, &parent_commit)["matched_by"],
        json!(["ancestor-directory:src"])
    );

    let new_file = directory.path().join("src/auth/new.rs");
    std::fs::write(&new_file, "new\n").unwrap();
    let new_exact = recall(
        directory.path(),
        &["--path", "src/auth/new.rs", "--format", "json"],
    );
    assert_eq!(new_exact["commits"].as_array().unwrap().len(), 0);
    assert_eq!(
        new_exact["coverage"]["path_searches"][0]["levels"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let new_nearest = recall(
        directory.path(),
        &[
            "--path",
            "src/auth/new.rs",
            "--locality",
            "nearest",
            "--format",
            "json",
        ],
    );
    assert_eq!(new_nearest["commits"].as_array().unwrap().len(), 2);
    assert!(
        !subjects(&new_nearest)
            .iter()
            .any(|subject| subject.starts_with("feat(src)"))
    );

    std::fs::write(directory.path().join("README.md"), "root\n").unwrap();
    let root_commit = commit(directory.path(), "docs: add root readme");
    let root_query = recall(
        directory.path(),
        &[
            "--path",
            "README.md",
            "--locality",
            "directory",
            "--format",
            "json",
        ],
    );
    assert_eq!(subjects(&root_query), vec!["docs: add root readme"]);
    assert_eq!(root_query["commits"][0]["id"], root_commit);
    assert_eq!(
        root_query["coverage"]["path_searches"][0]["levels"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "the repository root must not be added as an implicit directory level"
    );

    let multiple = recall(
        directory.path(),
        &[
            "--path",
            "src/auth/session.rs",
            "--path",
            "src/other.rs",
            "--format",
            "json",
        ],
    );
    assert_eq!(multiple["commits"].as_array().unwrap().len(), 2);
    assert_eq!(
        record(&multiple, &direct_commit)["matched_by"],
        json!(["file:src/auth/session.rs"])
    );
    assert_eq!(
        record(&multiple, &parent_commit)["matched_by"],
        json!(["file:src/other.rs"])
    );
    assert_eq!(
        multiple["coverage"]["path_searches"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

// Locality is a path-query widening option; using it without a path selector
// must fail clearly instead of being silently ignored.
#[test]
fn locality_requires_a_path_or_changed_selection() {
    let directory = repository();
    std::fs::write(directory.path().join("file.txt"), "content\n").unwrap();
    commit(directory.path(), "docs: add file");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_git-recall"))
        .args([
            "--locality",
            "nearest",
            "--scope",
            "docs",
            "--format",
            "json",
        ])
        .current_dir(directory.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--locality requires"));
}

// Directory history is recursive and does not follow a renamed directory;
// deleted files still retain their rename-following file history.
#[test]
fn directory_history_and_renames_have_explicit_limits() {
    let directory = repository();
    std::fs::create_dir_all(directory.path().join("pkg/sub")).unwrap();
    std::fs::write(directory.path().join("pkg/a.rs"), "a\n").unwrap();
    let add_a = commit(directory.path(), "feat(pkg): add a");
    std::fs::write(directory.path().join("pkg/sub/b.rs"), "b\n").unwrap();
    let add_b = commit(directory.path(), "feat(pkg): add b");

    let recursive = recall(directory.path(), &["--path", "pkg", "--format", "json"]);
    assert_eq!(recursive["commits"].as_array().unwrap().len(), 2);
    assert_eq!(
        record(&recursive, &add_a)["matched_by"],
        json!(["directory:pkg"])
    );
    assert_eq!(
        record(&recursive, &add_b)["matched_by"],
        json!(["directory:pkg"])
    );
    assert_eq!(
        recursive["coverage"]["path_searches"][0]["kind"],
        "directory"
    );

    run_git(directory.path(), &["mv", "pkg", "renamed"]);
    let rename_commit = commit(directory.path(), "refactor: rename package directory");
    let renamed = recall(directory.path(), &["--path", "renamed", "--format", "json"]);
    assert_eq!(
        subjects(&renamed),
        vec!["refactor: rename package directory"]
    );
    assert_eq!(
        record(&renamed, &rename_commit)["matched_by"],
        json!(["directory:renamed"])
    );
    assert!(
        !renamed["commits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|record| record["id"] == add_a || record["id"] == add_b),
        "directory renames are not followed across the rename boundary"
    );

    std::fs::write(directory.path().join("obsolete.txt"), "old\n").unwrap();
    let add_file = commit(directory.path(), "feat: add obsolete file");
    run_git(directory.path(), &["rm", "-q", "obsolete.txt"]);
    let remove_file = commit(directory.path(), "refactor: remove obsolete file");
    let deleted = recall(
        directory.path(),
        &["--path", "obsolete.txt", "--format", "json"],
    );
    assert_eq!(deleted["commits"].as_array().unwrap().len(), 2);
    assert_eq!(
        record(&deleted, &add_file)["matched_by"],
        json!(["file:obsolete.txt"])
    );
    assert_eq!(
        record(&deleted, &remove_file)["matched_by"],
        json!(["file:obsolete.txt"])
    );
}

// Reachability tells an agent whether a matching commit is part of the current
// branch history, exists only on another ref, or is shared by both.
#[test]
fn commits_report_current_branch_other_refs_or_both() {
    let directory = repository();
    std::fs::write(directory.path().join("shared.txt"), "shared\n").unwrap();
    let shared = commit(directory.path(), "feat: add shared file");

    run_git(directory.path(), &["checkout", "-q", "-b", "other"]);
    std::fs::write(directory.path().join("other.txt"), "other\n").unwrap();
    let other = commit(directory.path(), "feat(other): add branch-only file");
    run_git(directory.path(), &["checkout", "-q", "main"]);
    std::fs::write(directory.path().join("main.txt"), "main\n").unwrap();
    let main = commit(directory.path(), "feat(main): add main-only file");

    let shared_result = recall(
        directory.path(),
        &["--path", "shared.txt", "--format", "json"],
    );
    assert_eq!(record(&shared_result, &shared)["reachability"], "both");
    let main_result = recall(
        directory.path(),
        &["--path", "main.txt", "--format", "json"],
    );
    assert_eq!(
        record(&main_result, &main)["reachability"],
        "current_branch"
    );
    let other_result = recall(
        directory.path(),
        &["--path", "other.txt", "--format", "json"],
    );
    assert_eq!(record(&other_result, &other)["reachability"], "other_refs");
}

// Changed paths from git status are repository-relative; searching them from a
// nested directory must resolve from the repository root just like --path.
#[test]
fn changed_paths_work_from_subdirectories() {
    let directory = repository();
    std::fs::create_dir_all(directory.path().join("src")).unwrap();
    std::fs::write(directory.path().join("src/main.rs"), "fn main() {}\n").unwrap();
    let existing = commit(directory.path(), "feat(cli): create entry point");
    std::fs::write(
        directory.path().join("src/main.rs"),
        "fn main() { println!(\"changed\"); }\n",
    )
    .unwrap();

    let result = recall(
        &directory.path().join("src"),
        &["--changed", "--format", "json"],
    );
    let commit_record = record(&result, &existing);
    assert_eq!(
        commit_record["matched_by"],
        json!(["changed:file:src/main.rs"])
    );
    assert_eq!(
        result["coverage"]["path_searches"][0]["path"],
        "src/main.rs"
    );
}
