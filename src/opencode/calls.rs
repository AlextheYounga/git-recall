use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use rusqlite::{Connection, params_from_iter, types::Value};

use super::sessions::{SESSION_BATCH, SessionRow};
use crate::authorship::AuthorRecord;
use crate::harness::{command_may_create_commit, path_in_roots};

const SHELL_TOOLS: &str = "('shell', 'bash')";

pub(super) struct ShellCall {
    pub(super) session_id: String,
    pub(super) message_id: String,
    pub(super) ordinal: i64,
    pub(super) command: String,
    pub(super) start_ms: i64,
    pub(super) end_ms: i64,
    pub(super) succeeded: bool,
    pub(super) provider: Option<String>,
    pub(super) model: Option<String>,
    pub(super) variant: Option<String>,
    pub(super) agent: Option<String>,
    pub(super) message_time: Option<i64>,
}

impl ShellCall {
    pub(super) fn author_record(&self) -> Option<AuthorRecord> {
        let provider = self.provider.as_deref()?.trim();
        let model = self.model.as_deref()?.trim();
        if provider.is_empty() || model.is_empty() {
            return None;
        }
        Some(AuthorRecord {
            harness: "opencode".to_owned(),
            session_id: self.session_id.clone(),
            message_id: self.message_id.clone(),
            time: self.message_time.unwrap_or(self.start_ms),
            provider: provider.to_owned(),
            model: model.to_owned(),
            variant: self
                .variant
                .as_deref()
                .unwrap_or_default()
                .trim()
                .to_owned(),
            agent: self.agent.as_deref().unwrap_or_default().trim().to_owned(),
        })
    }
}

pub(super) fn load_shell_calls(
    connection: &Connection,
    session_ids: &[&String],
    sessions: &BTreeMap<String, SessionRow>,
    worktrees: &[PathBuf],
    min_time_ms: i64,
    max_time_ms: i64,
) -> Vec<ShellCall> {
    let mut calls = Vec::new();
    for batch in session_ids.chunks(SESSION_BATCH) {
        let placeholders = vec!["?"; batch.len()].join(",");
        let sql = format!(
            "SELECT p.session_id, p.message_id, p.ordinal, \
                    COALESCE(json_extract(p.data, '$.time.ran'), p.time_created), \
                    COALESCE(json_extract(p.data, '$.time.completed'), p.time_updated), \
                    json_extract(p.data, '$.state.input.command'), \
                    json_extract(p.data, '$.state.input.workdir'), \
                    json_extract(p.data, '$.state.metadata.exit'), \
                    json_extract(p.data, '$.state.error'), \
                    json_extract(m.data, '$.model.providerID'), \
                    json_extract(m.data, '$.model.id'), \
                    json_extract(m.data, '$.model.variant'), \
                    json_extract(m.data, '$.agent'), \
                    m.time_created \
             FROM session_part p \
             LEFT JOIN session_message m ON m.id = p.message_id AND m.type = 'assistant' \
             WHERE p.session_id IN ({placeholders}) \
               AND p.type = 'tool' \
               AND json_extract(p.data, '$.name') IN {SHELL_TOOLS} \
               AND p.time_updated >= ? \
               AND p.time_created <= ?"
        );
        let Ok(mut statement) = connection.prepare(&sql) else {
            continue;
        };
        let mut parameters: Vec<Value> =
            batch.iter().map(|id| Value::Text((*id).clone())).collect();
        parameters.push(Value::Integer(min_time_ms));
        parameters.push(Value::Integer(max_time_ms));
        let Ok(rows) = statement.query_map(params_from_iter(parameters), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<i64>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<String>>(9)?,
                row.get::<_, Option<String>>(10)?,
                row.get::<_, Option<String>>(11)?,
                row.get::<_, Option<String>>(12)?,
                row.get::<_, Option<i64>>(13)?,
            ))
        }) else {
            continue;
        };
        for (
            session_id,
            message_id,
            ordinal,
            start_ms,
            end_ms,
            command,
            workdir,
            exit_code,
            error,
            provider,
            model,
            variant,
            agent,
            message_time,
        ) in rows.flatten()
        {
            let Some(command) = command else {
                continue;
            };
            if command.trim().is_empty() {
                continue;
            }
            let Some(session) = sessions.get(&session_id) else {
                continue;
            };
            let effective_directory = effective_directory(&session.directory, workdir);
            if !path_in_roots(&effective_directory, worktrees) {
                continue;
            }
            calls.push(ShellCall {
                session_id,
                message_id,
                ordinal,
                command,
                start_ms,
                end_ms,
                succeeded: error.is_none() && exit_code.is_none_or(|code| code == 0),
                provider,
                model,
                variant,
                agent,
                message_time,
            });
        }
    }
    calls
}

pub(super) fn effective_directory(session_directory: &str, workdir: Option<String>) -> PathBuf {
    match workdir.filter(|value| !value.trim().is_empty()) {
        Some(workdir) => {
            let workdir = Path::new(&workdir);
            if workdir.is_absolute() {
                workdir.to_path_buf()
            } else {
                Path::new(session_directory).join(workdir)
            }
        }
        None => PathBuf::from(session_directory),
    }
}

/// Find the start time of the latest commit-producing shell call in the given
/// sessions that began before `before_ms`.
pub(super) fn previous_commit_call_start(
    connection: &Connection,
    session_ids: &[&String],
    sessions: &BTreeMap<String, SessionRow>,
    worktrees: &[PathBuf],
    before_ms: i64,
) -> Option<i64> {
    for batch in session_ids.chunks(SESSION_BATCH) {
        let placeholders = vec!["?"; batch.len()].join(",");
        let sql = format!(
            "SELECT COALESCE(json_extract(p.data, '$.time.ran'), p.time_created), \
                    json_extract(p.data, '$.state.input.workdir'), \
                    json_extract(p.data, '$.state.input.command'), \
                    json_extract(p.data, '$.state.metadata.exit'), \
                    json_extract(p.data, '$.state.error'), \
                    p.session_id \
             FROM session_part p \
             WHERE p.session_id IN ({placeholders}) \
               AND p.type = 'tool' \
               AND json_extract(p.data, '$.name') IN {SHELL_TOOLS} \
               AND p.time_created <= ? \
             ORDER BY 1 DESC"
        );
        let Ok(mut statement) = connection.prepare(&sql) else {
            continue;
        };
        let mut parameters: Vec<Value> =
            batch.iter().map(|id| Value::Text((*id).clone())).collect();
        parameters.push(Value::Integer(before_ms));
        let Ok(mut rows) = statement.query(params_from_iter(parameters)) else {
            continue;
        };
        while let Ok(Some(row)) = rows.next() {
            let start_ms: i64 = row.get(0).unwrap_or(0);
            let workdir: Option<String> = row.get(1).unwrap_or(None);
            let command: Option<String> = row.get(2).unwrap_or(None);
            let exit_code: Option<i64> = row.get(3).unwrap_or(None);
            let error: Option<String> = row.get(4).unwrap_or(None);
            let session_id: String = row.get(5).unwrap_or_default();
            if start_ms >= before_ms {
                continue;
            }
            let Some(command) = command else {
                continue;
            };
            if !command_may_create_commit(&command) {
                continue;
            }
            if error.is_some() || !exit_code.is_none_or(|code| code == 0) {
                continue;
            }
            let Some(session) = sessions.get(&session_id) else {
                continue;
            };
            let effective = effective_directory(&session.directory, workdir);
            if !path_in_roots(&effective, worktrees) {
                continue;
            }
            return Some(start_ms);
        }
    }
    None
}

pub(super) fn part_output_contains(
    connection: &Connection,
    call: &ShellCall,
    needle: &str,
) -> Result<bool, String> {
    let output: String = connection
        .query_row(
            "SELECT COALESCE(json_extract(data, '$.state.output'), '') || \
                    COALESCE(json_extract(data, '$.state.content'), '') \
             FROM session_part WHERE message_id = ?1 AND ordinal = ?2",
            rusqlite::params![call.message_id, call.ordinal],
            |row| row.get(0),
        )
        .map_err(|error| format!("read OpenCode tool output: {error}"))?;
    Ok(output.contains(needle))
}
