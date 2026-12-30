use crate::model::RecallOutput;

pub(crate) fn text(output: &RecallOutput) -> String {
    let mut rendered = String::new();
    let branch = output.branch.as_deref().unwrap_or("detached");
    let head = output
        .head
        .as_deref()
        .map(|id| id.chars().take(7).collect::<String>())
        .unwrap_or_else(|| "unborn".to_owned());
    rendered.push_str(&format!(
        "branch {branch} · HEAD {head} · {} changed paths · {} commits\n",
        output.changed_paths.len(),
        output.commits.len()
    ));
    rendered.push_str(&format!(
        "coverage: {} mode · {} candidates · {} refs searched\n",
        output.coverage.mode,
        output.coverage.candidates_examined,
        output.coverage.refs_searched.len()
    ));
    if let Some(window) = &output.coverage.selection_window {
        rendered.push_str(&format!("selection: {window}\n"));
    }
    if output.coverage.shallow_history {
        rendered.push_str("coverage: shallow history; older commits may be unavailable\n");
    }
    for path in &output.changed_paths {
        rendered.push_str(&format!("changed {} [{}]\n", path.path, path.status));
    }
    for record in &output.commits {
        rendered.push_str(&format!(
            "\n{} [{}] {}\n",
            record.short_id,
            record.matched_by.join(", "),
            record.subject
        ));
        for evidence in &record.evidence {
            let kind = evidence
                .kind
                .map(|kind| format!("{kind:?}").to_lowercase())
                .unwrap_or_else(|| "context".to_owned());
            let source = format!("{:?}", evidence.source).to_lowercase();
            rendered.push_str(&format!("  {source}/{kind}: {}\n", evidence.text));
        }
    }
    if output.coverage.truncated {
        rendered.push_str(&format!(
            "\ntruncated: {} commit records omitted; increase or remove --limit\n",
            output.coverage.omitted_records
        ));
    }
    rendered
}
