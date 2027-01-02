use std::ffi::OsString;
use std::path::Path;

use crate::git::Repo;

pub(crate) fn parse_bool(value: &str) -> bool {
    match value.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" => true,
        "false" | "no" | "off" | "0" | "" => false,
        _ => value.parse::<i64>().is_ok_and(|number| number != 0),
    }
}

/// Read a Git config setting from the normal config scopes, falling back to
/// the repository's shared `.gitflow` file when present. Both settings default
/// to enabled when absent.
pub(crate) fn read_setting(repo: &Repo, key: &str) -> Option<String> {
    config_value(repo, key, None).or_else(|| {
        let shared = repo.work_tree().join(".gitflow");
        shared
            .is_file()
            .then(|| config_value(repo, key, Some(&shared)))
            .flatten()
    })
}

fn config_value(repo: &Repo, key: &str, file: Option<&Path>) -> Option<String> {
    let mut args = vec![OsString::from("config")];
    if let Some(file) = file {
        args.push(OsString::from("--file"));
        args.push(file.as_os_str().to_owned());
    }
    args.push(OsString::from("--get"));
    args.push(OsString::from(key));
    let output = repo.output(args).ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
