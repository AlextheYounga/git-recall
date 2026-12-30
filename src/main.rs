mod cli;
mod git;
mod model;
mod recall;
mod render;

fn main() -> anyhow::Result<()> {
    cli::run()
}
