#![allow(dead_code)]

use std::env;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

fn command(program: &str, directory: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.args(args).current_dir(directory);
    for (key, _) in env::vars_os() {
        let key = key.to_string_lossy();
        if key.starts_with("GIT_CONFIG") || key.starts_with("OPENCODE") || key.ends_with("_SESSION_ID") {
            command.env_remove(key.as_ref());
        }
    }
    command.env("GIT_CONFIG_GLOBAL", null_device()).env("GIT_CONFIG_SYSTEM", null_device());
    command
}

fn null_device() -> &'static str {
    if cfg!(windows) { "NUL" } else { "/dev/null" }
}

pub(crate) fn run_git(directory: &Path, args: &[&str]) -> Output {
    let output = command("git", directory, args).output().expect("git should start");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

pub(crate) fn git_output(directory: &Path, args: &[&str]) -> Output {
    command("git", directory, args).output().expect("git should start")
}

pub(crate) fn run_git_with_env(directory: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut git = command("git", directory, args);
    for (key, value) in envs {
        git.env(key, value);
    }
    let output = git.output().expect("git should start");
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
    run_git(directory.path(), &["config", "user.email", "recall-test@example.invalid"]);
    directory
}

pub(crate) fn commit(directory: &Path, subject: &str) -> String {
    run_git(directory, &["add", "-A"]);
    run_git(directory, &["commit", "-q", "-m", subject]);
    head(directory)
}

pub(crate) fn commit_at(directory: &Path, subject: &str, seconds: i64) -> String {
    run_git(directory, &["add", "-A"]);
    let date = format!("@{seconds} +0000");
    run_git_with_env(
        directory,
        &["commit", "-q", "-m", subject],
        &[("GIT_AUTHOR_DATE", &date), ("GIT_COMMITTER_DATE", &date)],
    );
    head(directory)
}

pub(crate) fn set_note_at(directory: &Path, commit: &str, message: &str, seconds: i64) {
    let date = format!("@{seconds} +0000");
    run_git_with_env(
        directory,
        &["notes", "--ref=refs/notes/commits", "add", "-f", "-m", message, commit],
        &[("GIT_AUTHOR_DATE", &date), ("GIT_COMMITTER_DATE", &date)],
    );
}

pub(crate) fn head(directory: &Path) -> String {
    String::from_utf8(run_git(directory, &["rev-parse", "HEAD"]).stdout)
        .expect("object id should be UTF-8")
        .trim()
        .to_owned()
}

pub(crate) fn recall_output(directory: &Path, args: &[&str]) -> Output {
    let empty_data = tempfile::tempdir().expect("temporary XDG data directory");
    recall_output_with_home(directory, args, empty_data.path())
}

pub(crate) fn recall_output_with_home(directory: &Path, args: &[&str], data_home: &Path) -> Output {
    let output = command(env!("CARGO_BIN_EXE_git-recall"), directory, args)
        .env("XDG_DATA_HOME", data_home)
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

pub(crate) fn recall(directory: &Path, args: &[&str]) -> Value {
    let output = recall_output(directory, args);
    serde_json::from_slice(&output.stdout).expect("JSON output should be valid")
}

pub(crate) fn recall_with_home(directory: &Path, args: &[&str], data_home: &Path) -> Value {
    let output = recall_output_with_home(directory, args, data_home);
    serde_json::from_slice(&output.stdout).expect("JSON output should be valid")
}
