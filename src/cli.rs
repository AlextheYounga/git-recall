use std::io;
use std::path::PathBuf;

use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::{Shell, generate};

use crate::model::ContextKind;
use crate::path::Locality;
use crate::render::OutputFormat;
use crate::{recall, render};

const LONG_ABOUT: &str = "Find relevant project reasoning in Git history and notes.\n\n\
    With no selectors or filters, recall reports the current branch's commits after its \
    branch-note anchor, or up to its latest 20 first-parent commits when no anchor exists. \
    Plain recall includes user prompts when gitflow.prompts.enabled is true (the default) and \
    model authorship when gitflow.authorship.mode is notes or coauthor (notes is the default). \
    When those settings enable it, recall may lazily record missing prompt provenance in the \
    local-only refs/notes/prompts ref and missing model authorship in the local-only \
    refs/notes/authorship ref; neither ref is pushed or fetched automatically. With \
    gitflow.prompts.enabled=false plain recall omits prompts, and with \
    gitflow.authorship.mode=none plain recall omits model authorship; explicit --prompts or \
    --authorship still reads already-stored notes or trailers without deriving new records when \
    its setting is disabled. Recall never changes refs/notes/commits, the index, or the working \
    tree.";

#[derive(Debug, Parser)]
#[command(
    name = "git-recall",
    version,
    about = "Find relevant project reasoning in Git history and notes",
    long_about = LONG_ABOUT
)]
pub(crate) struct Cli {
    /// Include commits touching this path. May be repeated.
    #[arg(long, value_name = "PATH")]
    pub(crate) path: Vec<PathBuf>,

    /// How far to widen path queries: only the path, its parent, or ancestors.
    #[arg(long, value_enum, default_value_t = Locality::Exact)]
    pub(crate) locality: Locality,

    /// Include commits matching a conventional scope, legacy label, or path name.
    #[arg(long, value_name = "SCOPE", value_parser = parse_scope)]
    pub(crate) scope: Vec<String>,

    /// Keep only evidence with one of these context kinds.
    #[arg(long, value_enum, value_name = "KIND")]
    pub(crate) kind: Vec<ContextKind>,

    /// Keep evidence containing this case-insensitive literal text.
    #[arg(long, value_name = "TEXT")]
    pub(crate) search: Option<String>,

    /// Include commits touching staged, unstaged, and untracked paths.
    #[arg(long)]
    pub(crate) changed: bool,

    /// Select one commit or reference directly.
    #[arg(long, value_name = "REV", conflicts_with_all = ["path", "scope", "changed"])]
    pub(crate) commit: Option<String>,

    /// Include the complete commit message and note; requires --commit.
    #[arg(long, requires = "commit", conflicts_with = "kind")]
    pub(crate) full: bool,

    /// Limit the number of returned commits. Omitted records are reported.
    #[arg(long, value_name = "COUNT", value_parser = parse_limit)]
    pub(crate) limit: Option<usize>,

    /// Include recorded user prompts (automatic when gitflow.prompts.enabled is true).
    #[arg(long)]
    pub(crate) prompts: bool,

    /// Include recorded model authorship (automatic when gitflow.authorship.mode is notes or coauthor).
    #[arg(long)]
    pub(crate) authorship: bool,

    /// Output as compact text or structured JSON.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,

    /// Maximum output bytes (0 disables the budget). Evidence blocks are never split.
    #[arg(long, value_name = "BYTES", default_value_t = 12_000)]
    max_bytes: usize,

    #[command(subcommand)]
    command: Option<Command>,
}

fn parse_limit(value: &str) -> Result<usize, String> {
    let count = value
        .parse::<usize>()
        .map_err(|error| format!("expected a positive count: {error}"))?;
    if count == 0 {
        return Err("count must be greater than zero".to_owned());
    }
    Ok(count)
}

fn parse_scope(value: &str) -> Result<String, String> {
    if value.is_empty() {
        return Err("scope cannot be empty".to_owned());
    }
    Ok(value.to_owned())
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print shell completion definitions.
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();

    if let Some(Command::Completions { shell }) = &cli.command {
        generate(*shell, &mut Cli::command(), "git-recall", &mut io::stdout());
        return Ok(());
    }

    let result = recall::run(&cli)?;
    print!("{}", render::render(result, cli.format, cli.max_bytes)?);
    Ok(())
}
