mod common;

use common::{commit_at, recall, recall_output, repository};
use serde_json::Value;

const DIRECT_PARAGRAPH: &str = "decision: Keep the direct target reasoning intact so an agent can inspect a complete paragraph without receiving a partial sentence about how files in this package are structured.";
const SIBLING_PARAGRAPH: &str = "constraint: Sibling directory reasoning is useful only when explicitly requested and must never displace the direct target evidence ahead of it.";

fn setup(directory: &std::path::Path) -> (String, String) {
    std::fs::create_dir_all(directory.join("src")).unwrap();
    std::fs::write(directory.join("src/target.rs"), "target\n").unwrap();
    let direct = commit_at(
        directory,
        &format!("feat(target): add direct target\n\n{DIRECT_PARAGRAPH}"),
        1_700_000_100,
    );
    std::fs::write(directory.join("src/sibling.rs"), "sibling\n").unwrap();
    let sibling = commit_at(
        directory,
        &format!("feat(sibling): add sibling\n\n{SIBLING_PARAGRAPH}"),
        1_700_000_200,
    );
    (direct, sibling)
}

// An output budget must omit whole older records first, keep the most recent
// changes, report the omissions, and never split an evidence paragraph.
#[test]
fn max_bytes_omits_records_and_reports_the_budget() {
    let directory = repository();
    let (_, sibling) = setup(directory.path());
    let base_args = [
        "--path",
        "src/target.rs",
        "--locality",
        "nearest",
        "--format",
        "json",
    ];

    let full = recall_output(
        directory.path(),
        &[&base_args[..], &["--max-bytes", "0"]].concat(),
    );
    let sibling_only = recall_output(
        directory.path(),
        &[
            &base_args[..],
            &["--kind", "constraint", "--max-bytes", "0"],
        ]
        .concat(),
    );
    let budget = sibling_only.stdout.len() + 100;
    assert!(
        budget < full.stdout.len(),
        "test setup must leave room to omit the older record"
    );

    let budget_arg = budget.to_string();
    let output = recall_output(
        directory.path(),
        &[&base_args[..], &["--max-bytes", &budget_arg]].concat(),
    );
    let budgeted: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.stdout.len() <= budget);
    assert_eq!(budgeted["commits"].as_array().unwrap().len(), 1);
    assert_eq!(budgeted["commits"][0]["id"], sibling);
    assert_eq!(budgeted["coverage"]["truncated"], true);
    assert_eq!(budgeted["coverage"]["omitted_records"], 1);
    assert_eq!(budgeted["coverage"]["omitted_evidence"], 0);
    assert_eq!(budgeted["coverage"]["budget_bytes"], budget);
    assert_eq!(
        budgeted["commits"][0]["evidence"][0]["text"],
        SIBLING_PARAGRAPH
    );

    let unlimited = recall(
        directory.path(),
        &[&base_args[..], &["--max-bytes", "0"]].concat(),
    );
    assert_eq!(unlimited["commits"].as_array().unwrap().len(), 2);
    assert_eq!(unlimited["coverage"]["truncated"], false);
    assert!(unlimited["coverage"]["budget_bytes"].is_null());
}

// When a single record cannot fit with its evidence, the record metadata stays
// visible and the evidence block is omitted whole rather than clipped.
#[test]
fn max_bytes_can_omit_an_evidence_block_without_splitting_it() {
    let directory = repository();
    let (direct, _) = setup(directory.path());
    let direct_only_args = [
        "--path",
        "src/target.rs",
        "--kind",
        "decision",
        "--format",
        "json",
        "--max-bytes",
        "0",
    ];
    let direct_only = recall_output(directory.path(), &direct_only_args);
    let budget = direct_only.stdout.len() - 100;
    let budget_arg = budget.to_string();

    let result = recall(
        directory.path(),
        &[
            "--path",
            "src/target.rs",
            "--kind",
            "decision",
            "--format",
            "json",
            "--max-bytes",
            &budget_arg,
        ],
    );
    assert_eq!(result["commits"].as_array().unwrap().len(), 1);
    assert_eq!(result["commits"][0]["id"], direct);
    assert!(
        result["commits"][0]["evidence"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(result["coverage"]["omitted_records"], 0);
    assert_eq!(result["coverage"]["omitted_evidence"], 1);
    assert_eq!(result["coverage"]["truncated"], true);
}

// Text output must also stay within the budget and explain how to retrieve
// omitted context rather than silently cutting it.
#[test]
fn text_output_reports_budget_omissions() {
    let directory = repository();
    setup(directory.path());
    let base_args = [
        "--path",
        "src/target.rs",
        "--locality",
        "nearest",
        "--format",
        "text",
    ];
    let full = recall_output(
        directory.path(),
        &[&base_args[..], &["--max-bytes", "0"]].concat(),
    );
    let sibling_only = recall_output(
        directory.path(),
        &[
            &base_args[..],
            &["--kind", "constraint", "--max-bytes", "0"],
        ]
        .concat(),
    );
    let budget = sibling_only.stdout.len() + 150;
    assert!(budget < full.stdout.len());
    let budget_arg = budget.to_string();

    let output = recall_output(
        directory.path(),
        &[&base_args[..], &["--max-bytes", &budget_arg]].concat(),
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.len() <= budget);
    assert!(text.contains("feat(sibling): add sibling"));
    assert!(text.contains(SIBLING_PARAGRAPH));
    assert!(text.contains("truncated:"));
    assert!(text.contains("--max-bytes"));
    assert!(!text.contains(DIRECT_PARAGRAPH));
}
