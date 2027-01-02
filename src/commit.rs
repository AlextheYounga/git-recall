use anyhow::{Context, Result, bail};

pub(crate) fn parse_commit_ids(output: &[u8]) -> Result<Vec<String>> {
    let text = std::str::from_utf8(output).context("git returned a non-UTF-8 object ID")?;
    Ok(text
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

pub(crate) fn commit_timestamp(commit: &str) -> Result<i64> {
    let headers = commit
        .split_once("\n\n")
        .map_or(commit, |(headers, _)| headers);
    let committer = headers
        .lines()
        .find(|line| line.starts_with("committer "))
        .context("commit has no committer")?;
    let mut fields = committer
        .split_whitespace()
        .collect::<Vec<_>>()
        .into_iter()
        .rev();
    let _timezone = fields.next();
    let timestamp = fields.next().context("commit has no committer timestamp")?;
    timestamp
        .parse::<i64>()
        .context("invalid committer timestamp")
}

pub(crate) fn commit_subject(message: &str) -> String {
    let mut subject = String::new();
    let mut first_line = true;
    for line in message.lines() {
        if line.trim().is_empty() {
            break;
        }
        if !first_line {
            subject.push(' ');
        }
        subject.push_str(line);
        first_line = false;
    }
    subject.trim().to_owned()
}

pub(crate) fn ensure_success(
    output: std::process::Output,
    operation: &str,
) -> Result<std::process::Output> {
    if output.status.success() {
        return Ok(output);
    }
    let detail = String::from_utf8_lossy(&output.stderr);
    let detail = detail.trim();
    if detail.is_empty() {
        bail!("{operation} failed with status {}", output.status);
    }
    bail!("{operation} failed: {detail}");
}
