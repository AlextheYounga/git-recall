mod common;

use common::{
    PromptDb, commit_at, notes_ref_exists, prompt_note, recall_output_with_home, recall_with_home,
    record, repository, run_git,
};
use serde_json::{Value, json};

const BASE_TIME: i64 = 1_700_000_000;

// Prompt notes store complete prompt text, mask basic secrets before writing,
// cap display at 4 KiB, and lift that cap for --commit --full. Recall must not
// alter refs/notes/commits or the working tree while deriving these notes.
#[test]
fn recall_prompts_store_full_redacted_text_and_bound_display() {
    let directory = repository();
    let repo = directory.path();
    let long_prompt = format!("{}END-MARKER", "x".repeat(5_000));
    let commit = commit_at(repo, "feat: change", BASE_TIME);
    let short = commit.chars().take(7).collect::<String>();
    let db = PromptDb::new(repo);
    db.session("ses_root", None);
    db.prompt(
        "ses_root",
        "msg_p1",
        1,
        BASE_TIME * 1000 - 5_000,
        &long_prompt,
    );
    db.shell(
        "ses_root",
        "msg_call",
        BASE_TIME * 1000 - 1_000,
        BASE_TIME * 1000 + 1_000,
        "git commit -m 'feat: change'",
        0,
        &format!("[main {short}] feat: change"),
    );
    let home = db.close();

    let before_status = run_git(repo, &["status", "--porcelain"]).stdout;
    let plain = recall_with_home(repo, &["--format", "json", "--max-bytes", "0"], home.path());
    let displayed = record(&plain, &commit)["prompts"][0]
        .as_str()
        .expect("prompt string");
    assert!(
        displayed.len() <= 4096,
        "displayed prompt was {}",
        displayed.len()
    );
    assert!(displayed.ends_with("… [truncated]"));
    assert!(!displayed.contains("END-MARKER"));
    assert!(!notes_ref_exists(repo, "refs/notes/commits"));
    assert_eq!(
        run_git(repo, &["status", "--porcelain"]).stdout,
        before_status
    );

    let stored = prompt_note(repo, &commit).expect("prompt note must be stored");
    assert!(
        stored.contains(&long_prompt),
        "stored note must keep full text"
    );
    let full = recall_with_home(
        repo,
        &[
            "--prompts",
            "--commit",
            &commit,
            "--full",
            "--format",
            "json",
            "--max-bytes",
            "0",
        ],
        home.path(),
    );
    assert_eq!(record(&full, &commit)["prompts"][0], long_prompt);

    let second_dir = repository();
    let second_repo = second_dir.path();
    let commit = commit_at(second_repo, "feat: secret", BASE_TIME);
    let short = commit.chars().take(7).collect::<String>();
    let prompt = "openai sk-ant-abcdefghijklmnopqrstuvwxyz123456 aws AKIAABCDEFGHIJKLMNOP github ghp_abcdefghijklmnopqrstuvwxyz0123456789 jwt eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U\n-----BEGIN RSA PRIVATE KEY-----\nMIIEow\n-----END RSA PRIVATE KEY-----\nkeep sk-short and normal text";
    let db = PromptDb::new(second_repo);
    db.session("ses_root", None);
    db.prompt("ses_root", "msg_p1", 1, BASE_TIME * 1000 - 5_000, prompt);
    db.shell(
        "ses_root",
        "msg_call",
        BASE_TIME * 1000 - 1_000,
        BASE_TIME * 1000 + 1_000,
        "git commit -m 'feat: secret'",
        0,
        &format!("[main {short}] feat: secret"),
    );
    let home = db.close();
    let _ = recall_with_home(second_repo, &["--prompts", "--format", "json"], home.path());
    let stored = prompt_note(second_repo, &commit).expect("prompt note");
    assert_eq!(stored.matches("[redacted]").count(), 5, "note: {stored}");
    for secret in [
        "sk-ant-abcdef",
        "AKIAABCDEFGHIJKLMNOP",
        "ghp_abcdef",
        "eyJhbGciOiJIUzI1NiJ9",
        "BEGIN RSA PRIVATE KEY",
        "MIIEow",
    ] {
        assert!(!stored.contains(secret), "secret leaked: {secret}");
    }
    assert!(stored.contains("keep sk-short and normal text"));
    let connection =
        rusqlite::Connection::open(home.path().join("opencode").join("opencode.db")).unwrap();
    let original: String = connection
        .query_row(
            "SELECT json_extract(data, '$.text') FROM session_message WHERE id = 'msg_p1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(original, prompt);
}

// Plain recall derives and shows prompts by default, storing them only in the
// local prompts note ref. Disabling prompt recording hides them from plain
// recall and blocks new derivation, while explicit --prompts still reads
// already-stored notes.
#[test]
fn plain_recall_derives_prompts_and_honors_configuration() {
    let directory = repository();
    let repo = directory.path();
    let first = commit_at(repo, "first prompt", BASE_TIME);
    let second = commit_at(repo, "second prompt", BASE_TIME + 10);
    let first_short = first.chars().take(7).collect::<String>();
    let second_short = second.chars().take(7).collect::<String>();

    let db = PromptDb::new(repo);
    db.session("ses_root", None);
    db.prompt(
        "ses_root",
        "msg_p0",
        1,
        BASE_TIME * 1000 - 5_000,
        "first prompt text",
    );
    db.shell(
        "ses_root",
        "msg_call1",
        BASE_TIME * 1000 - 1_000,
        BASE_TIME * 1000 + 1_000,
        "git commit -m first",
        0,
        &format!("[main {first_short}] first prompt"),
    );
    db.prompt(
        "ses_root",
        "msg_p1",
        2,
        (BASE_TIME + 5) * 1000,
        "second prompt text",
    );
    db.shell(
        "ses_root",
        "msg_call2",
        (BASE_TIME + 10) * 1000 - 1_000,
        (BASE_TIME + 10) * 1000 + 1_000,
        "git commit -m second",
        0,
        &format!("[main {second_short}] second prompt"),
    );
    let home = db.close();

    let first_default = recall_with_home(
        repo,
        &["--commit", &first, "--format", "json", "--max-bytes", "0"],
        home.path(),
    );
    assert_eq!(
        record(&first_default, &first)["prompts"],
        json!(["first prompt text"])
    );
    assert!(prompt_note(repo, &first).is_some());
    assert!(prompt_note(repo, &second).is_none());

    run_git(repo, &["config", "gitflow.prompts.enabled", "false"]);
    let disabled = recall_with_home(
        repo,
        &["--commit", &first, "--format", "json", "--max-bytes", "0"],
        home.path(),
    );
    assert!(record(&disabled, &first).get("prompts").is_none());
    assert!(prompt_note(repo, &second).is_none());
    let explicit_first = recall_with_home(
        repo,
        &[
            "--prompts",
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
        record(&explicit_first, &first)["prompts"],
        json!(["first prompt text"])
    );
    let explicit_second = recall_with_home(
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
    assert!(record(&explicit_second, &second).get("prompts").is_none());
    assert!(prompt_note(repo, &second).is_none());

    run_git(repo, &["config", "--unset", "gitflow.prompts.enabled"]);
    run_git(
        repo,
        &[
            "config",
            "--file",
            ".gitflow",
            "gitflow.prompts.enabled",
            "false",
        ],
    );
    let shared_disabled = recall_with_home(
        repo,
        &["--commit", &second, "--format", "json", "--max-bytes", "0"],
        home.path(),
    );
    assert!(record(&shared_disabled, &second).get("prompts").is_none());
    assert!(prompt_note(repo, &second).is_none());
    std::fs::remove_file(repo.join(".gitflow")).expect("remove shared config");

    let plain = recall_with_home(
        repo,
        &["--commit", &first, "--format", "json", "--max-bytes", "0"],
        home.path(),
    );
    assert_eq!(
        record(&plain, &first)["prompts"],
        json!(["first prompt text"])
    );
}

#[test]
fn recall_prompts_respect_the_output_budget() {
    let directory = repository();
    let repo = directory.path();
    let commit = commit_at(repo, "budgeted", BASE_TIME);
    let short = commit.chars().take(7).collect::<String>();
    let first = format!("{}ONE", "p".repeat(200));
    let second = format!("{}TWO", "q".repeat(200));

    let db = PromptDb::new(repo);
    db.session("ses_root", None);
    db.prompt("ses_root", "msg_p1", 1, BASE_TIME * 1000 - 4_000, &first);
    db.prompt("ses_root", "msg_p2", 2, BASE_TIME * 1000 - 3_000, &second);
    db.shell(
        "ses_root",
        "msg_call",
        BASE_TIME * 1000 - 1_000,
        BASE_TIME * 1000 + 1_000,
        "git commit -m budgeted",
        0,
        &format!("[main {short}] budgeted"),
    );
    let home = db.close();

    recall_with_home(repo, &["--format", "json", "--max-bytes", "0"], home.path());
    run_git(repo, &["config", "gitflow.prompts.enabled", "false"]);
    let base =
        recall_output_with_home(repo, &["--format", "json", "--max-bytes", "0"], home.path());
    run_git(repo, &["config", "--unset", "gitflow.prompts.enabled"]);
    let full =
        recall_output_with_home(repo, &["--format", "json", "--max-bytes", "0"], home.path());
    assert!(full.stdout.len() > base.stdout.len());
    let budget = base.stdout.len() + 320;
    let budget_arg = budget.to_string();
    let limited = recall_output_with_home(
        repo,
        &["--format", "json", "--max-bytes", &budget_arg],
        home.path(),
    );
    assert!(limited.stdout.len() <= budget);
    let limited: Value = serde_json::from_slice(&limited.stdout).unwrap();
    assert_eq!(limited["coverage"]["truncated"], true);
    assert_eq!(limited["coverage"]["omitted_prompts"], 1);
    assert_eq!(record(&limited, &commit)["prompts"], json!([second]));

    let explicit = recall_output_with_home(
        repo,
        &["--prompts", "--format", "json", "--max-bytes", &budget_arg],
        home.path(),
    );
    assert!(explicit.stdout.len() <= budget);
    let explicit: Value = serde_json::from_slice(&explicit.stdout).unwrap();
    assert_eq!(explicit["coverage"]["omitted_prompts"], 1);
    assert_eq!(record(&explicit, &commit)["prompts"], json!([second]));
}

// Co-authored-by model trailers are displayed as models without leaking into
// body evidence or writing private authorship notes; release version bumps are
// not lazily attributed even when OpenCode has a matching commit call.
