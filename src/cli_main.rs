//! Taotie2 CLI launcher.
//!
//! Console subsystem: prints to the terminal, no GUI. Subcommands:
//! `gen` / `storage` / `serve` / `mcp` / `list`.

#[path = "cli.rs"]
mod cli;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    cli::run(&args)
}
