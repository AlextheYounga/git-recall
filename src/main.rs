mod authorship;
mod chronology;
mod cli;
mod commit;
mod config;
mod git;
mod harness;
mod model;
mod objects;
mod opencode;
mod path;
mod prompts;
mod provenance;
mod provenance_attach;
mod reachability;
mod recall;
mod render;
mod repository;
mod reviews;
mod status;

fn main() -> anyhow::Result<()> {
    cli::run()
}
