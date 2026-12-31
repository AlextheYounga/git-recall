use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

pub(crate) fn run_git(directory: &std::path::Path, args: &[&str]) -> Output {
    let output = Command::new("git")
        .args(args)
        .current_dir(directory)
        .output()
        .expect("git should start");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

pub(crate) fn repository() -> TempDir {
    let directory = tempfile::tempdir().expect("temporary repository should be created");
    run_git(directory.path(), &["init", "-q", "--initial-branch=main"]);
    run_git(directory.path(), &["config", "user.name", "Recall test"]);
    run_git(
        directory.path(),
        &["config", "user.email", "recall-test@example.invalid"],
    );
    directory
}

pub(crate) fn commit(directory: &std::path::Path, subject: &str) -> String {
    run_git(directory, &["add", "-A"]);
    run_git(directory, &["commit", "-q", "-m", subject]);
    head(directory)
}

pub(crate) fn head(directory: &std::path::Path) -> String {
    String::from_utf8(run_git(directory, &["rev-parse", "HEAD"]).stdout)
        .expect("object id should be UTF-8")
        .trim()
        .to_owned()
}

pub(crate) fn recall_output(directory: &std::path::Path, args: &[&str]) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_git-recall"))
        .args(args)
        .current_dir(directory)
        .output()
        .expect("git-recall should start");
    assert!(
        output.status.success(),
        "git-recall {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

pub(crate) fn recall(directory: &std::path::Path, args: &[&str]) -> Value {
    let output = recall_output(directory, args);
    serde_json::from_slice(&output.stdout).expect("JSON output should be valid")
}
