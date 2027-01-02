mod common;

use std::fs;

use common::{PromptDb, commit_at, prompt_note, recall_with_home, record, repository, run_git};
use serde_json::json;

const BASE_TIME: i64 = 1_700_000_000;

// Prompt attribution is per root session and splits at the previous
// commit-producing call. Child-session commits inherit root prompts, while
// prompts after the last commit stay unattached.
#[test]
fn recall_prompts_follow_session_windows_across_child_sessions() {
    let directory = repository();
    let repo = directory.path();
    let first = commit_at(repo, "first", BASE_TIME);
    let second = commit_at(repo, "second", BASE_TIME + 10);
    let first_short = first.chars().take(7).collect::<String>();
    let second_short = second.chars().take(7).collect::<String>();

    let db = PromptDb::new(repo);
    db.session("ses_root", None);
    db.session("ses_child", Some("ses_root"));
    db.prompt(
        "ses_root",
        "msg_p0",
        1,
        BASE_TIME * 1000 - 5_000,
        "first prompt",
    );
    db.shell(
        "ses_root",
        "msg_call1",
        BASE_TIME * 1000 - 1_000,
        BASE_TIME * 1000 + 1_000,
        "git commit -m first",
        0,
        &format!("[main {first_short}] first"),
    );
    db.prompt(
        "ses_root",
        "msg_p1",
        2,
        (BASE_TIME + 5) * 1000,
        "steering prompt",
    );
    db.prompt(
        "ses_root",
        "msg_p2",
        3,
        (BASE_TIME + 8) * 1000,
        "second prompt",
    );
    db.shell(
        "ses_child",
        "msg_call2",
        (BASE_TIME + 10) * 1000 - 1_000,
        (BASE_TIME + 10) * 1000 + 1_000,
        "git commit -m second",
        0,
        &format!("[main {second_short}] second"),
    );
    db.prompt(
        "ses_root",
        "msg_p3",
        4,
        (BASE_TIME + 15) * 1000,
        "after commit",
    );
    let home = db.close();

    let result = recall_with_home(
        repo,
        &["--prompts", "--format", "json", "--max-bytes", "0"],
        home.path(),
    );
    assert_eq!(record(&result, &first)["prompts"], json!(["first prompt"]));
    assert_eq!(
        record(&result, &second)["prompts"],
        json!(["second prompt", "steering prompt"])
    );
    let second_note = prompt_note(repo, &second).expect("second prompt note");
    assert!(second_note.contains("\"session_id\":\"ses_root\""));
    assert!(second_note.contains("\"message_id\":\"msg_p1\""));
    assert!(second_note.contains("\"message_id\":\"msg_p2\""));
}

// Deriving prompts for a single commit still respects the previous
// commit-producing call in that session instead of attributing the whole
// session to the requested commit.

#[test]
fn recall_prompts_for_single_commit_use_previous_commit_boundary() {
    let directory = repository();
    let repo = directory.path();
    let first = commit_at(repo, "first", BASE_TIME);
    let second = commit_at(repo, "second", BASE_TIME + 10);
    let first_short = first.chars().take(7).collect::<String>();
    let second_short = second.chars().take(7).collect::<String>();

    let db = PromptDb::new(repo);
    db.session("ses_root", None);
    db.prompt(
        "ses_root",
        "msg_p0",
        1,
        BASE_TIME * 1000 - 5_000,
        "first prompt",
    );
    db.shell(
        "ses_root",
        "msg_call1",
        BASE_TIME * 1000 - 1_000,
        BASE_TIME * 1000 + 1_000,
        "git commit -m first",
        0,
        &format!("[main {first_short}] first"),
    );
    db.prompt(
        "ses_root",
        "msg_p1",
        2,
        (BASE_TIME + 5) * 1000,
        "second prompt",
    );
    db.shell(
        "ses_root",
        "msg_call2",
        (BASE_TIME + 10) * 1000 - 1_000,
        (BASE_TIME + 10) * 1000 + 1_000,
        "git commit -m second",
        0,
        &format!("[main {second_short}] second"),
    );
    let home = db.close();

    let result = recall_with_home(
        repo,
        &[
            "--prompts",
            "--commit",
            &second,
            "--format",
            "json",
            "--max-bytes",
            "0",
        ],
        home.path(),
    );
    assert_eq!(
        record(&result, &second)["prompts"],
        json!(["second prompt"])
    );
    assert!(prompt_note(repo, &first).is_none());
}

// The output budget applies to prompts included by default as well as to
// explicit --prompts, omitting whole older prompts first and reporting the
// omission.

#[test]
fn recall_prompts_find_sessions_in_linked_worktrees() {
    let directory = repository();
    let repo = directory.path();
    fs::write(repo.join("base.txt"), "base\n").unwrap();
    commit_at(repo, "initial", BASE_TIME);
    let worktree_root = tempfile::tempdir().expect("create worktree root");
    let destination = worktree_root.path().join("feature-worktree");
    run_git(
        repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature/x",
            destination.to_str().expect("UTF-8 worktree path"),
            "main",
        ],
    );
    fs::write(destination.join("worktree.txt"), "worktree\n").unwrap();
    let commit = commit_at(&destination, "worktree change", BASE_TIME + 10);
    let short = commit.chars().take(7).collect::<String>();

    let db = PromptDb::new(repo);
    db.session_in("ses_root", None, &destination);
    db.prompt(
        "ses_root",
        "msg_p1",
        1,
        (BASE_TIME + 10) * 1000 - 5_000,
        "worktree prompt",
    );
    db.shell_in(
        "ses_root",
        "msg_call",
        &destination,
        (BASE_TIME + 10) * 1000 - 1_000,
        (BASE_TIME + 10) * 1000 + 1_000,
        "git commit -m 'worktree change'",
        0,
        &format!("[feature/x {short}] worktree change"),
    );
    let home = db.close();

    let result = recall_with_home(
        &destination,
        &[
            "--prompts",
            "--commit",
            &commit,
            "--format",
            "json",
            "--max-bytes",
            "0",
        ],
        home.path(),
    );
    assert_eq!(
        record(&result, &commit)["prompts"],
        json!(["worktree prompt"])
    );
}
