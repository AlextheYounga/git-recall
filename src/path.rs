use clap::ValueEnum;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
#[value(rename_all = "snake_case")]
pub(crate) enum Locality {
    /// Search only the requested path.
    #[default]
    Exact,
    /// Also search the requested path's immediate containing directory.
    Nearest,
    /// Also search every ancestor directory below the repository root.
    Directory,
}

impl Locality {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Nearest => "nearest",
            Self::Directory => "directory",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PathKind {
    File,
    Directory,
}

impl PathKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Directory => "directory",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ResolvedPath {
    pub relative: String,
    pub kind: PathKind,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct PathLevel {
    pub kind: PathKind,
    pub path: String,
    pub target: bool,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct PathSearch {
    pub path: String,
    pub kind: PathKind,
    pub locality: Locality,
    pub levels: Vec<PathLevel>,
}

pub(crate) fn levels_for(path: &ResolvedPath, locality: Locality) -> Vec<PathLevel> {
    let mut levels = vec![PathLevel {
        kind: path.kind,
        path: path.relative.clone(),
        target: true,
    }];
    if path.relative == "." {
        return levels;
    }

    let ancestors = ancestor_directories(&path.relative);
    let selected = match locality {
        Locality::Exact => Vec::new(),
        Locality::Nearest => ancestors.into_iter().take(1).collect(),
        Locality::Directory => ancestors,
    };
    for directory in selected {
        if !levels
            .iter()
            .any(|level| level.kind == PathKind::Directory && level.path == directory)
        {
            levels.push(PathLevel {
                kind: PathKind::Directory,
                path: directory,
                target: false,
            });
        }
    }
    levels
}

fn ancestor_directories(relative: &str) -> Vec<String> {
    let mut components: Vec<&str> = relative
        .split('/')
        .filter(|component| !component.is_empty() && *component != ".")
        .collect();
    let mut directories = Vec::new();
    while components.len() > 1 {
        components.pop();
        if components.is_empty() {
            break;
        }
        directories.push(components.join("/"));
    }
    directories
}
