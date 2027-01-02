#![allow(dead_code)]

use std::env;
use std::path::Path;
use std::process::{Command, Output};

use rusqlite::Connection;
use serde_json::Value;
use tempfile::TempDir;

fn command(program: &str, directory: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.args(args).current_dir(directory);
    for (key, _) in env::vars_os() {
        let key = key.to_string_lossy();
        if key.starts_with("GIT_CONFIG")
            || key.starts_with("OPENCODE")
            || key.ends_with("_SESSION_ID")
        {
            command.env_remove(key.as_ref());
        }
    }
    command
        .env("GIT_CONFIG_GLOBAL", null_device())
        .env("GIT_CONFIG_SYSTEM", null_device());
    command
}

fn null_device() -> &'static str {
    if cfg!(windows) { "NUL" } else { "/dev/null" }
}

pub(crate) fn run_git(directory: &Path, args: &[&str]) -> Output {
    let output = command("git", directory, args)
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

pub(crate) fn git_output(directory: &Path, args: &[&str]) -> Output {
    command("git", directory, args)
        .output()
        .expect("git should start")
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
    run_git(
        directory.path(),
        &["config", "user.email", "recall-test@example.invalid"],
    );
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
        &["commit", "-q", "--allow-empty", "-m", subject],
        &[("GIT_AUTHOR_DATE", &date), ("GIT_COMMITTER_DATE", &date)],
    );
    head(directory)
}

pub(crate) fn set_note_at(directory: &Path, commit: &str, message: &str, seconds: i64) {
    let date = format!("@{seconds} +0000");
    run_git_with_env(
        directory,
        &[
            "notes",
            "--ref=refs/notes/commits",
            "add",
            "-f",
            "-m",
            message,
            commit,
        ],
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

pub(crate) fn notes_ref_exists(directory: &Path, reference: &str) -> bool {
    git_output(directory, &["show-ref", "--verify", "--quiet", reference])
        .status
        .success()
}

pub(crate) struct PromptDb {
    home: TempDir,
    connection: Connection,
    directory: String,
}

impl PromptDb {
    pub(crate) fn new(repo: &Path) -> Self {
        let home = tempfile::tempdir().expect("create XDG_DATA_HOME");
        let opencode = home.path().join("opencode");
        std::fs::create_dir_all(&opencode).expect("create OpenCode data directory");
        let connection = rusqlite::Connection::open(opencode.join("opencode.db"))
            .expect("create OpenCode fixture DB");
        connection
            .execute_batch(
                "CREATE TABLE project (id TEXT PRIMARY KEY, worktree TEXT NOT NULL);
                 CREATE TABLE project_directory (project_id TEXT NOT NULL, directory TEXT NOT NULL);
                 CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT NOT NULL, parent_id TEXT, directory TEXT NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL);
                 CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL, seq INTEGER NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
                 CREATE TABLE session_part (message_id TEXT NOT NULL, session_id TEXT NOT NULL, ordinal INTEGER NOT NULL, type TEXT NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY(message_id, ordinal));",
            )
            .expect("create OpenCode fixture tables");
        let directory = repo.to_string_lossy().into_owned();
        connection
            .execute(
                "INSERT INTO project (id, worktree) VALUES (?1, ?2)",
                rusqlite::params!["project-1", directory],
            )
            .expect("insert project");
        Self {
            home,
            connection,
            directory,
        }
    }

    pub(crate) fn session(&self, id: &str, parent: Option<&str>) {
        self.connection
            .execute(
                "INSERT INTO session_v2 (id, project_id, parent_id, directory, time_created, time_updated) VALUES (?1, 'project-1', ?2, ?3, 0, 0)",
                rusqlite::params![id, parent, self.directory],
            )
            .expect("insert session");
    }

    pub(crate) fn session_in(&self, id: &str, parent: Option<&str>, directory: &Path) {
        self.connection
            .execute(
                "INSERT INTO session_v2 (id, project_id, parent_id, directory, time_created, time_updated) VALUES (?1, 'project-1', ?2, ?3, 0, 0)",
                rusqlite::params![id, parent, directory.to_string_lossy()],
            )
            .expect("insert session");
    }

    pub(crate) fn prompt(&self, session: &str, id: &str, seq: i64, time_ms: i64, text: &str) {
        let data = serde_json::json!({ "type": "user", "text": text });
        self.connection
            .execute(
                "INSERT INTO session_message (id, session_id, type, seq, time_created, time_updated, data) VALUES (?1, ?2, 'user', ?3, ?4, ?4, ?5)",
                rusqlite::params![id, session, seq, time_ms, data.to_string()],
            )
            .expect("insert prompt");
    }

    pub(crate) fn assistant(
        &self,
        session: &str,
        id: &str,
        provider: &str,
        model: &str,
        variant: &str,
        agent: &str,
    ) {
        let data = serde_json::json!({
            "type": "assistant",
            "agent": agent,
            "model": { "providerID": provider, "id": model, "variant": variant }
        });
        self.connection
            .execute(
                "INSERT INTO session_message (id, session_id, type, seq, time_created, time_updated, data) VALUES (?1, ?2, 'assistant', 0, 0, 0, ?3)",
                rusqlite::params![id, session, data.to_string()],
            )
            .expect("insert assistant message");
    }

    pub(crate) fn data_home(&self) -> &Path {
        self.home.path()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn shell(
        &self,
        session: &str,
        message_id: &str,
        start_ms: i64,
        end_ms: i64,
        command: &str,
        exit: i64,
        output: &str,
    ) {
        self.shell_in(
            session,
            message_id,
            Path::new(&self.directory),
            start_ms,
            end_ms,
            command,
            exit,
            output,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn shell_in(
        &self,
        session: &str,
        message_id: &str,
        workdir: &Path,
        start_ms: i64,
        end_ms: i64,
        command: &str,
        exit: i64,
        output: &str,
    ) {
        let data = serde_json::json!({
            "type": "tool",
            "id": format!("call_{message_id}"),
            "name": "shell",
            "state": {
                "status": "completed",
                "input": { "command": command, "workdir": workdir.to_string_lossy() },
                "content": [{ "type": "text", "text": output }],
                "metadata": { "exit": exit }
            },
            "time": { "created": start_ms, "ran": start_ms, "completed": end_ms }
        });
        self.connection
            .execute(
                "INSERT INTO session_part (message_id, session_id, ordinal, type, time_created, time_updated, data) VALUES (?1, ?2, 0, 'tool', ?3, ?4, ?5)",
                rusqlite::params![message_id, session, start_ms, end_ms, data.to_string()],
            )
            .expect("insert shell call");
    }

    pub(crate) fn close(self) -> TempDir {
        drop(self.connection);
        self.home
    }
}

pub(crate) fn record<'a>(result: &'a Value, commit: &str) -> &'a Value {
    result["commits"]
        .as_array()
        .expect("commits array")
        .iter()
        .find(|record| record["id"] == commit)
        .unwrap_or_else(|| panic!("commit {commit} missing from recall output"))
}

pub(crate) fn models(record: &Value) -> Vec<String> {
    record
        .get("models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

pub(crate) fn prompt_note(repo: &Path, commit: &str) -> Option<String> {
    let output = git_output(repo, &["notes", "--ref=refs/notes/prompts", "show", commit]);
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(crate) fn authorship_note(repo: &Path, commit: &str) -> Option<String> {
    let output = git_output(
        repo,
        &["notes", "--ref=refs/notes/authorship", "show", commit],
    );
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}
