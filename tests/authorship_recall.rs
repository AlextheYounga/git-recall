mod common;

use common::{
    PromptDb, authorship_note, commit_at, models, notes_ref_exists, recall,
    recall_output_with_home, recall_with_home, record, repository, run_git,
};

const BASE_TIME: i64 = 1_700_000_000;

// Plain recall derives model authorship in notes mode and keeps it in the local
// authorship note ref. Coauthor and none modes hide or skip derivation for
// plain recall, while explicit --authorship still reads stored notes and never
// derives new ones when notes mode is disabled.
#[test]
fn plain_recall_derives_authorship_and_honors_mode_configuration() {
    let directory = repository();
    let repo = directory.path();
    let first = commit_at(repo, "first", BASE_TIME);
    let second = commit_at(repo, "second", BASE_TIME + 10);
    let first_short = first.chars().take(7).collect::<String>();
    let second_short = second.chars().take(7).collect::<String>();

    let db = PromptDb::new(repo);
    db.session("ses_root", None);
    db.assistant(
        "ses_root",
        "msg_call1",
        "openai",
        "gpt-5.6-sol",
        "medium",
        "build",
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
    db.assistant(
        "ses_root",
        "msg_call2",
        "anthropic",
        "claude-4",
        "medium",
        "build",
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

    let first_default = recall_with_home(
        repo,
        &["--commit", &first, "--format", "json", "--max-bytes", "0"],
        home.path(),
    );
    assert_eq!(
        models(record(&first_default, &first)),
        vec!["openai/gpt-5.6-sol"]
    );
    assert!(authorship_note(repo, &first).is_some());
    assert!(authorship_note(repo, &second).is_none());

    run_git(repo, &["config", "gitflow.authorship.mode", "coauthor"]);
    let first_coauthor = recall_with_home(
        repo,
        &["--commit", &first, "--format", "json", "--max-bytes", "0"],
        home.path(),
    );
    assert_eq!(
        models(record(&first_coauthor, &first)),
        vec!["openai/gpt-5.6-sol"]
    );
    let second_coauthor = recall_with_home(
        repo,
        &[
            "--authorship",
            "--commit",
            &second,
            "--format",
            "json",
            "--max-bytes",
            "0",
        ],
        home.path(),
    );
    assert!(models(record(&second_coauthor, &second)).is_empty());
    assert!(authorship_note(repo, &second).is_none());

    run_git(repo, &["config", "gitflow.authorship.mode", "none"]);
    let plain_none = recall_with_home(
        repo,
        &["--commit", &first, "--format", "json", "--max-bytes", "0"],
        home.path(),
    );
    assert!(models(record(&plain_none, &first)).is_empty());
    let explicit_none = recall_with_home(
        repo,
        &[
            "--authorship",
            "--commit",
            &first,
            "--format",
            "json",
            "--max-bytes",
            "0",
        ],
        home.path(),
    );
    assert_eq!(
        models(record(&explicit_none, &first)),
        vec!["openai/gpt-5.6-sol"]
    );
    let second_none = recall_with_home(
        repo,
        &[
            "--authorship",
            "--commit",
            &second,
            "--format",
            "json",
            "--max-bytes",
            "0",
        ],
        home.path(),
    );
    assert!(models(record(&second_none, &second)).is_empty());
    assert!(authorship_note(repo, &second).is_none());
}

// Co-authored-by model trailers are displayed as models without leaking into
// body evidence or writing private authorship notes; release version bumps are
// not lazily attributed even when OpenCode has a matching commit call.
#[test]
fn recall_reads_coauthor_trailers_and_skips_release_bump_attribution() {
    let directory = repository();
    let repo = directory.path();
    let coauthored = commit_at(
        repo,
        "feat: coauthored\n\nintent: Keep the body intact.\n\nCo-authored-by: openai/gpt-5.6-sol <openai.gpt-5.6-sol@models.invalid>",
        BASE_TIME,
    );
    run_git(repo, &["config", "gitflow.authorship.mode", "coauthor"]);
    let output = recall(repo, &["--format", "json", "--max-bytes", "0"]);
    let coauthored_record = record(&output, &coauthored);
    assert_eq!(models(coauthored_record), vec!["openai/gpt-5.6-sol"]);
    assert_eq!(coauthored_record["evidence"][0]["kind"], "intent");
    assert!(
        !coauthored_record["evidence"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Co-authored-by")
    );
    assert!(!notes_ref_exists(repo, "refs/notes/authorship"));

    let bump_dir = repository();
    let bump_repo = bump_dir.path();
    let bump = commit_at(bump_repo, "build: bump version to 1.2.3", BASE_TIME);
    let short = bump.chars().take(7).collect::<String>();
    let db = PromptDb::new(bump_repo);
    db.session("ses_root", None);
    db.assistant(
        "ses_root",
        "msg_call",
        "openai",
        "gpt-5.6-sol",
        "medium",
        "build",
    );
    db.shell(
        "ses_root",
        "msg_call",
        BASE_TIME * 1000 - 1_000,
        BASE_TIME * 1000 + 1_000,
        "git commit -m 'build: bump version to 1.2.3'",
        0,
        &format!("[main {short}] build: bump version to 1.2.3"),
    );
    let home = db.close();
    let recalled = recall_with_home(
        bump_repo,
        &["--commit", &bump, "--format", "json", "--max-bytes", "0"],
        home.path(),
    );
    assert!(models(record(&recalled, &bump)).is_empty());
    assert!(!notes_ref_exists(bump_repo, "refs/notes/authorship"));
}

// Prompt derivation searches all worktrees belonging to the repository, so a
// commit made in a linked worktree can be attributed from a session run there.

// The output budget omits whole model lines rather than truncating an entry,
// reports the omitted model count, and leaves the record's evidence intact.
#[test]
fn recall_authorship_respects_the_output_budget() {
    let directory = repository();
    let repo = directory.path();
    let commit = commit_at(
        repo,
        "feat: two models\n\ndecision: Keep both models.\n\nCo-authored-by: openai-long-provider/very-long-model-name-for-budget-test-alpha <openai@models.invalid>\nCo-authored-by: anthropic-long-provider/very-long-model-name-for-budget-test-beta <anthropic@models.invalid>",
        BASE_TIME,
    );

    run_git(repo, &["config", "gitflow.authorship.mode", "none"]);
    let empty_base = tempfile::tempdir().expect("empty data");
    let base = recall_output_with_home(
        repo,
        &["--commit", &commit, "--format", "json", "--max-bytes", "0"],
        empty_base.path(),
    );
    run_git(repo, &["config", "gitflow.authorship.mode", "coauthor"]);
    let empty_full = tempfile::tempdir().expect("empty data");
    let full = recall_output_with_home(
        repo,
        &["--commit", &commit, "--format", "json", "--max-bytes", "0"],
        empty_full.path(),
    );
    assert!(full.stdout.len() > base.stdout.len());

    let budget = full.stdout.len() - 20;
    let budget_arg = budget.to_string();
    let limited = recall_output_with_home(
        repo,
        &[
            "--commit",
            &commit,
            "--format",
            "json",
            "--max-bytes",
            &budget_arg,
        ],
        empty_full.path(),
    );
    assert!(limited.stdout.len() <= budget);
    let limited: serde_json::Value = serde_json::from_slice(&limited.stdout).unwrap();
    assert_eq!(limited["coverage"]["truncated"], true);
    assert_eq!(limited["coverage"]["omitted_models"], 1);
    let record = record(&limited, &commit);
    assert_eq!(models(record).len(), 1);
    assert_eq!(record["evidence"][0]["kind"], "decision");
}
