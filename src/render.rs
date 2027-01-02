use anyhow::Result;
use clap::ValueEnum;

use crate::chronology::format_timestamp;
use crate::model::RecallOutput;
use crate::path::PathLevel;

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
pub(crate) enum OutputFormat {
    #[default]
    Text,
    Json,
}

pub(crate) fn render(
    mut output: RecallOutput,
    format: OutputFormat,
    max_bytes: usize,
) -> Result<String> {
    let unlimited = max_bytes == 0;
    if !unlimited {
        output.coverage.budget_bytes = Some(max_bytes);
    }
    let rendered = render_once(&output, format)?;
    if unlimited || rendered.len() <= max_bytes {
        return Ok(rendered);
    }

    let original_records = output.commits.clone();
    let record_count = original_records.len();
    if record_count == 0 {
        return Ok(rendered);
    }
    let base_omitted_records = output.coverage.omitted_records;
    output.coverage.truncated = true;

    let mut best: Option<(usize, String)> = None;
    let mut low = 0usize;
    let mut high = record_count;
    while low <= high {
        let kept = low + (high - low) / 2;
        output.commits = original_records[..kept].to_vec();
        output.coverage.omitted_records = base_omitted_records + (record_count - kept);
        output.coverage.omitted_evidence = 0;
        let candidate = render_once(&output, format)?;
        if candidate.len() <= max_bytes {
            best = Some((kept, candidate));
            low = kept + 1;
        } else if kept == 0 {
            break;
        } else {
            high = kept - 1;
        }
    }

    if let Some((kept, candidate)) = &best
        && *kept > 0
    {
        return Ok(candidate.clone());
    }

    if record_count > 0 {
        let first = &original_records[0];
        let mut attempts = Vec::new();
        for prompt_count in (0..=first.prompts.len()).rev() {
            for model_count in (0..=first.models.len()).rev() {
                attempts.push((first.evidence.len(), prompt_count, model_count));
            }
        }
        for evidence_count in (0..first.evidence.len()).rev() {
            attempts.push((evidence_count, 0, 0));
        }
        for (evidence_count, prompt_count, model_count) in attempts {
            let mut record = first.clone();
            record.evidence.truncate(evidence_count);
            record.prompts.truncate(prompt_count);
            record.models.truncate(model_count);
            output.commits = vec![record];
            output.coverage.omitted_records = base_omitted_records + record_count - 1;
            output.coverage.omitted_evidence = first.evidence.len() - evidence_count;
            output.coverage.omitted_prompts = first.prompts.len() - prompt_count;
            output.coverage.omitted_models = first.models.len() - model_count;
            let candidate = render_once(&output, format)?;
            if candidate.len() <= max_bytes {
                return Ok(candidate);
            }
        }
    }

    if let Some((_, candidate)) = best {
        return Ok(candidate);
    }
    output.commits = Vec::new();
    output.coverage.omitted_records = base_omitted_records + record_count;
    output.coverage.omitted_evidence = 0;
    render_once(&output, format)
}

fn render_once(output: &RecallOutput, format: OutputFormat) -> Result<String> {
    match format {
        OutputFormat::Text => Ok(render_text(output)),
        OutputFormat::Json => Ok(format!("{}\n", serde_json::to_string_pretty(output)?)),
    }
}

fn render_text(output: &RecallOutput) -> String {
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
    for search in &output.coverage.path_searches {
        let levels = search
            .levels
            .iter()
            .map(path_level_label)
            .collect::<Vec<_>>()
            .join(", ");
        rendered.push_str(&format!(
            "path {} ({}, locality {}): {levels}\n",
            search.path,
            search.kind.as_str(),
            search.locality.as_str()
        ));
    }
    if output.coverage.shallow_history {
        rendered.push_str("coverage: shallow history; older commits may be unavailable\n");
    }
    for path in &output.changed_paths {
        rendered.push_str(&format!("changed {} [{}]\n", path.path, path.status));
    }
    for record in &output.commits {
        rendered.push_str(&format!(
            "\n{} [{}] {} {} {}\n",
            record.short_id,
            record.matched_by.join(", "),
            record.reachability.as_str(),
            format_timestamp(record.updated_at),
            record.subject
        ));
        for evidence in &record.evidence {
            let kind = evidence.kind.map_or_else(
                || "context".to_owned(),
                |kind| format!("{kind:?}").to_lowercase(),
            );
            let source = format!("{:?}", evidence.source).to_lowercase();
            rendered.push_str(&format!("  {source}/{kind}: {}\n", evidence.text));
        }
        for prompt in &record.prompts {
            rendered.push_str(&format!("  prompt: {prompt}\n"));
        }
        for model in &record.models {
            rendered.push_str(&format!("  model: {model}\n"));
        }
    }
    if output.coverage.truncated {
        let mut omitted = Vec::new();
        if output.coverage.omitted_records > 0 {
            omitted.push(format!(
                "{} commit records",
                output.coverage.omitted_records
            ));
        }
        if output.coverage.omitted_evidence > 0 {
            omitted.push(format!(
                "{} evidence blocks",
                output.coverage.omitted_evidence
            ));
        }
        if output.coverage.omitted_prompts > 0 {
            omitted.push(format!("{} prompts", output.coverage.omitted_prompts));
        }
        if output.coverage.omitted_models > 0 {
            omitted.push(format!("{} models", output.coverage.omitted_models));
        }
        rendered.push_str(&format!("\ntruncated: {} omitted", omitted.join(" and ")));
        if let Some(budget) = output.coverage.budget_bytes {
            rendered.push_str(&format!(
                " to stay within --max-bytes {budget}; increase --max-bytes/--limit or narrow the query\n"
            ));
        } else {
            rendered.push_str("; increase or remove --limit\n");
        }
    }
    rendered
}

fn path_level_label(level: &PathLevel) -> String {
    if level.target {
        format!("{} {}", level.kind.as_str(), level.path)
    } else {
        format!("parent-directory {}", level.path)
    }
}
