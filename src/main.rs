mod chronology;
mod cli;
mod commit;
mod git;
mod model;
mod objects;
mod path;
mod reachability;
mod recall;
mod render;
mod repository;
mod reviews;
mod status;

fn main() -> anyhow::Result<()> {
    cli::run()
}
