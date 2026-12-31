mod cli;
mod git;
mod model;
mod path;
mod reachability;
mod recall;
mod render;

fn main() -> anyhow::Result<()> {
    cli::run()
}
