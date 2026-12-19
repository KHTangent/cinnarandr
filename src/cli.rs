//! Command-line argument parsing.

use std::ffi::OsString;

use clap::Parser;

/// List connected displays and the current layout on Cinnamon Wayland.
#[derive(Debug, Clone, PartialEq, Eq, Parser)]
#[command(
    name = "cinnarandr",
    version,
    about = "An xrandr-style CLI for configuring displays on Cinnamon Wayland",
    long_about = "An xrandr-style CLI for configuring displays on Cinnamon Wayland by talking to Muffin's DisplayConfig D-Bus service.\n\nWith no arguments, or with --query, cinnarandr lists connected outputs, their available modes, and the current logical layout."
)]
pub struct Cli {
    /// List connected outputs and the current layout
    #[arg(short = 'q', long = "query")]
    pub query: bool,
}

/// The action selected by the parsed command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    List,
}

impl Cli {
    /// Select the command to run.
    ///
    /// In F1 both no arguments and `--query` select the listing action. Later
    /// configuration flags will select a different action here; per-output
    /// clauses can be parsed in order from clap's argument indices.
    pub fn action(&self) -> Action {
        Action::List
    }
}

/// Parse command-line arguments in a way that is testable without exiting.
pub fn parse_from<I, T>(args: I) -> Result<Cli, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    Cli::try_parse_from(args)
}

/// Parse arguments and select the resulting action.
pub fn parse_action_from<I, T>(args: I) -> Result<Action, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    parse_from(args).map(|cli| cli.action())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::error::ErrorKind;

    #[test]
    fn no_arguments_select_list() {
        let cli = parse_from(["cinnarandr"]).expect("no arguments should parse");
        assert!(!cli.query);
        assert_eq!(cli.action(), Action::List);
        assert_eq!(
            parse_action_from(["cinnarandr"]).expect("action should parse"),
            Action::List
        );
    }

    #[test]
    fn query_flag_selects_list() {
        for args in [vec!["cinnarandr", "--query"], vec!["cinnarandr", "-q"]] {
            let cli = parse_from(args).expect("query should parse");
            assert!(cli.query);
            assert_eq!(cli.action(), Action::List);
        }
    }

    #[test]
    fn help_is_reported_as_clap_display_help() {
        for args in [vec!["cinnarandr", "--help"], vec!["cinnarandr", "-h"]] {
            let error = parse_from(args).expect_err("help is returned as a clap error");
            assert_eq!(error.kind(), ErrorKind::DisplayHelp);
            assert_eq!(error.exit_code(), 0);
            let text = error.to_string();
            assert!(text.contains("cinnarandr"));
            assert!(text.contains("--query"));
        }
    }

    #[test]
    fn version_is_reported_as_clap_display_version() {
        for args in [vec!["cinnarandr", "--version"], vec!["cinnarandr", "-V"]] {
            let error = parse_from(args).expect_err("version is returned as a clap error");
            assert_eq!(error.kind(), ErrorKind::DisplayVersion);
            assert_eq!(error.exit_code(), 0);
            assert!(error.to_string().contains(env!("CARGO_PKG_VERSION")));
        }
    }

    #[test]
    fn unknown_arguments_are_usage_errors() {
        for args in [
            vec!["cinnarandr", "--bogus"],
            vec!["cinnarandr", "--output"],
            vec!["cinnarandr", "extra"],
        ] {
            let error = parse_from(args).expect_err("unknown argument should fail");
            assert_eq!(error.exit_code(), 2);
            assert_ne!(error.kind(), ErrorKind::DisplayHelp);
            assert_ne!(error.kind(), ErrorKind::DisplayVersion);
        }
    }
}
