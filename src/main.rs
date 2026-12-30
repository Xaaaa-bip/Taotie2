//! Taotie2 unified launcher.
//!
//! Default (no arguments) launches the native desktop client; the `cli`
//! subcommand forwards into the command line toolkit
//! (`gen` / `storage` / `serve` / `mcp` / `list`).

mod cli;

use anyhow::Result;

const USAGE: &str = "Taotie2 unified launcher

USAGE:
    Taotie2                   launch the desktop client (default)
    Taotie2 desktop           launch the desktop client
    Taotie2 cli <COMMAND>     run the command line toolkit
                              (gen / storage / serve / mcp / list)

OPTIONS:
    -h, --help                print this help
    -V, --version             print version";

enum Mode {
    Desktop,
    Cli(Vec<String>),
    Help,
    Version,
    Unknown(String),
}

fn parse_mode(args: &[String]) -> Mode {
    match args.first().map(String::as_str) {
        None | Some("desktop") => Mode::Desktop,
        Some("cli") => Mode::Cli(args[1..].to_vec()),
        Some("-h") | Some("--help") => Mode::Help,
        Some("-V") | Some("--version") => Mode::Version,
        Some(other) => Mode::Unknown(other.to_string()),
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_mode(&args) {
        Mode::Desktop => match ws_next_desktop_lib::run() {
            Ok(()) => Ok(()),
            // cpui errors are runtime failures (window setup / font load); report
            // them directly instead of routing through anyhow.
            Err(err) => {
                eprintln!("desktop client error: {err}");
                std::process::exit(1);
            }
        },
        Mode::Cli(rest) => cli::run(&rest),
        Mode::Help => {
            println!("{USAGE}");
            Ok(())
        }
        Mode::Version => {
            println!("Taotie2 {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Mode::Unknown(other) => {
            eprintln!("error: unexpected argument `{other}`\n\n{USAGE}");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_args_launches_desktop() {
        assert!(matches!(parse_mode(&[]), Mode::Desktop));
    }

    #[test]
    fn desktop_arg_launches_desktop() {
        assert!(matches!(parse_mode(&args(&["desktop"])), Mode::Desktop));
    }

    #[test]
    fn cli_arg_forwards_remaining_args() {
        let Mode::Cli(rest) = parse_mode(&args(&["cli", "list", "codecs"])) else {
            panic!("expected cli mode");
        };
        assert_eq!(rest, vec!["list".to_string(), "codecs".to_string()]);
    }

    #[test]
    fn cli_arg_alone_yields_empty_rest() {
        let Mode::Cli(rest) = parse_mode(&args(&["cli"])) else {
            panic!("expected cli mode");
        };
        assert!(rest.is_empty());
    }

    #[test]
    fn help_and_version_flags() {
        assert!(matches!(parse_mode(&args(&["-h"])), Mode::Help));
        assert!(matches!(parse_mode(&args(&["--help"])), Mode::Help));
        assert!(matches!(parse_mode(&args(&["-V"])), Mode::Version));
        assert!(matches!(parse_mode(&args(&["--version"])), Mode::Version));
    }

    #[test]
    fn unknown_arg_is_rejected() {
        assert!(matches!(parse_mode(&args(&["gen"])), Mode::Unknown(_)));
    }
}
