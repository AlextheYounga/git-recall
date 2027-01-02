use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use rusqlite::{Connection, params_from_iter};

use crate::{git::Repo, harness::worktree_roots};

pub(super) const SESSION_BATCH: usize = 500;

pub(super) struct SessionRow {
    pub(super) parent_id: Option<String>,
    pub(super) directory: String,
}

pub(super) fn worktree_paths(repo: &Repo) -> Vec<PathBuf> {
    worktree_roots(repo)
}

pub(super) fn project_ids(connection: &Connection, worktrees: &[PathBuf]) -> Vec<String> {
    let mut ids = BTreeSet::new();
    for root in worktrees {
        let root = root.to_string_lossy();
        if let Ok(mut statement) = connection.prepare("SELECT id FROM project WHERE worktree = ?1")
            && let Ok(rows) = statement.query_map([root.as_ref()], |row| row.get::<_, String>(0))
        {
            ids.extend(rows.flatten());
        }
        if let Ok(mut statement) =
            connection.prepare("SELECT project_id FROM project_directory WHERE directory = ?1")
            && let Ok(rows) = statement.query_map([root.as_ref()], |row| row.get::<_, String>(0))
        {
            ids.extend(rows.flatten());
        }
    }
    ids.into_iter().collect()
}

pub(super) fn load_sessions(
    connection: &Connection,
    project_ids: &[String],
    worktrees: &[PathBuf],
) -> BTreeMap<String, SessionRow> {
    let mut sessions = BTreeMap::new();
    if !project_ids.is_empty() {
        let placeholders = vec!["?"; project_ids.len()].join(",");
        let sql = format!(
            "SELECT id, parent_id, directory FROM session_v2 WHERE project_id IN ({placeholders})"
        );
        if let Ok(mut statement) = connection.prepare(&sql)
            && let Ok(rows) = statement.query_map(params_from_iter(project_ids.iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    SessionRow {
                        parent_id: row.get(1)?,
                        directory: row.get(2)?,
                    },
                ))
            })
        {
            for (id, session) in rows.flatten() {
                sessions.insert(id, session);
            }
        }
    }
    for root in worktrees {
        let root = root.to_string_lossy();
        if let Ok(mut statement) = connection
            .prepare("SELECT id, parent_id, directory FROM session_v2 WHERE directory = ?1")
            && let Ok(rows) = statement.query_map([root.as_ref()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    SessionRow {
                        parent_id: row.get(1)?,
                        directory: row.get(2)?,
                    },
                ))
            })
        {
            for (id, session) in rows.flatten() {
                sessions.insert(id, session);
            }
        }
    }
    sessions
}

pub(super) fn root_session_id(sessions: &BTreeMap<String, SessionRow>, session_id: &str) -> String {
    let mut current = session_id;
    for _ in 0..32 {
        match sessions
            .get(current)
            .and_then(|session| session.parent_id.as_deref())
        {
            Some(parent) if sessions.contains_key(parent) => current = parent,
            _ => break,
        }
    }
    current.to_owned()
}

pub(super) fn session_user_messages(
    connection: &Connection,
    session_id: &str,
) -> Vec<(i64, String, String)> {
    let Ok(mut statement) = connection.prepare(
        "SELECT id, time_created, json_extract(data, '$.text') \
         FROM session_message \
         WHERE session_id = ?1 AND type = 'user' \
         ORDER BY seq, time_created, id",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = statement.query_map([session_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    }) else {
        return Vec::new();
    };
    rows.flatten()
        .filter_map(|(id, time, text)| {
            let text = text?;
            (!text.is_empty()).then_some((time, id, text))
        })
        .collect()
}
