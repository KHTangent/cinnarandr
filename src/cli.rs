//! Command-line argument parsing.

use std::ffi::OsString;

use clap::error::ErrorKind;
use clap::{ArgGroup, CommandFactory, Parser};

use crate::model::Transform;
use crate::planner::{ModeRequest, OutputRequest, Placement, RelativePosition};

const LONG_ABOUT: &str = "\
An xrandr-style CLI for configuring displays on Cinnamon Wayland by talking to \
Muffin's DisplayConfig D-Bus service.

With no arguments, or with --query, cinnarandr lists connected outputs, their \
available modes, and the current logical layout.

To configure displays, repeat --output <OUTPUT> and follow each output with its \
options. Per-output options apply to the preceding --output clause. --persistent \
and --dry-run are global and may appear before, between, or after output clauses.

Changes are temporary by default (Muffin method 1). --persistent saves the layout \
(Muffin method 2; Cinnamon asks for confirmation). --dry-run validates without \
applying (Muffin method 0).

Conflicts and requirements:
  --persistent and --dry-run cannot be combined; either requires at least one \
--output clause.
  --query cannot be combined with --output.
  Within an output clause, placement options (--same-as, --left-of, --right-of, \
--above, --below, --pos) are mutually exclusive.
  --off cannot be combined with any other per-output option.
  --rate requires --mode without @RATE; --auto conflicts with --mode and --rate.";

const USAGE: &str = "\
cinnarandr [--query]
       cinnarandr [--persistent | --dry-run] --output <OUTPUT> [PER-OUTPUT OPTIONS] [--output <OUTPUT> [PER-OUTPUT OPTIONS]]...";

const EXAMPLES: &str = "\
Examples:
  cinnarandr --output DP-1 --same-as DP-2
  cinnarandr --output DP-1 --right-of DP-2
  cinnarandr --output DP-1 --mode 1920x1080 --primary
  cinnarandr --output HDMI-1 --off
  cinnarandr --persistent --output DP-1 --same-as DP-2
  cinnarandr --dry-run --output DP-1 --mode 1920x1080@60";

/// Command definition used for help text, version text, and formatted usage
/// errors. Parsing itself is handled by the order-sensitive clause splitter
/// below.
#[derive(Debug, Parser)]
#[command(
    name = "cinnarandr",
    version,
    about = "An xrandr-style CLI for configuring displays on Cinnamon Wayland",
    long_about = LONG_ABOUT,
    override_usage = USAGE,
    after_long_help = EXAMPLES
)]
struct HelpArgs {
    /// List connected outputs, available modes, and the current layout (default with no arguments)
    #[arg(short = 'q', long = "query", help_heading = "Global options")]
    query: bool,

    /// Save the configuration persistently (Muffin method 2; asks for confirmation; default is temporary)
    #[arg(long = "persistent", help_heading = "Global options")]
    persistent: bool,

    /// Validate without applying (Muffin method 0; cannot be combined with --persistent)
    #[arg(long = "dry-run", help_heading = "Global options")]
    dry_run: bool,

    /// Begin a configuration clause for OUTPUT; repeat for multiple outputs
    #[arg(
        long = "output",
        value_name = "OUTPUT",
        action = clap::ArgAction::Append,
        help_heading = "Configuration form"
    )]
    output: Vec<String>,

    /// Mode as WIDTHxHEIGHT or WIDTHxHEIGHT@RATE (for example 1920x1080@59.94)
    #[arg(long, value_name = "WxH[@HZ]", help_heading = "Per-output options")]
    mode: Option<String>,

    /// Refresh rate in Hz (requires --mode without @RATE)
    #[arg(long, value_name = "HZ", help_heading = "Per-output options")]
    rate: Option<String>,

    /// Use the preferred mode
    #[arg(long, help_heading = "Per-output options")]
    auto: bool,

    /// Disable this output
    #[arg(long, help_heading = "Per-output options")]
    off: bool,

    /// Mirror this output with OUTPUT
    #[arg(long, value_name = "OUTPUT", help_heading = "Per-output options")]
    same_as: Option<String>,

    /// Place this output immediately to the left of OUTPUT
    #[arg(long, value_name = "OUTPUT", help_heading = "Per-output options")]
    left_of: Option<String>,

    /// Place this output immediately to the right of OUTPUT
    #[arg(long, value_name = "OUTPUT", help_heading = "Per-output options")]
    right_of: Option<String>,

    /// Place this output immediately above OUTPUT
    #[arg(long, value_name = "OUTPUT", help_heading = "Per-output options")]
    above: Option<String>,

    /// Place this output immediately below OUTPUT
    #[arg(long, value_name = "OUTPUT", help_heading = "Per-output options")]
    below: Option<String>,

    /// Position this output at signed coordinates XxY (for example -100x0)
    #[arg(long, value_name = "XxY", help_heading = "Per-output options")]
    pos: Option<String>,

    /// Make this output's logical monitor primary
    #[arg(long, help_heading = "Per-output options")]
    primary: bool,

    /// Rotate this output: normal, left, right, or inverted
    #[arg(
        long,
        value_name = "normal|left|right|inverted",
        help_heading = "Per-output options"
    )]
    rotate: Option<String>,

    /// Scale factor (finite positive number, for example 1.5)
    #[arg(long, value_name = "FACTOR", help_heading = "Per-output options")]
    scale: Option<String>,
}

/// Per-output clause options parsed by Clap after the command line is split on
/// `--output` markers.
#[derive(Debug, Parser)]
#[command(
    name = "cinnarandr",
    disable_help_flag = true,
    disable_version_flag = true,
    override_usage = "cinnarandr --output <OUTPUT> [OPTIONS]",
    group = ArgGroup::new("placement")
        .args(["same_as", "left_of", "right_of", "above", "below", "pos"])
        .multiple(false)
)]
struct ClauseArgs {
    #[arg(value_name = "OUTPUT", value_parser = parse_connector_name)]
    output: String,

    #[arg(long, value_name = "WxH[@HZ]", value_parser = parse_mode)]
    mode: Option<Resolution>,

    #[arg(
        long,
        value_name = "HZ",
        value_parser = parse_positive_number,
        requires = "mode",
        allow_hyphen_values = true
    )]
    rate: Option<f64>,

    #[arg(long, conflicts_with_all = ["mode", "rate"])]
    auto: bool,

    #[arg(
        long,
        conflicts_with_all = [
            "mode", "rate", "auto", "same_as", "left_of", "right_of", "above", "below", "pos",
            "primary", "rotate", "scale"
        ]
    )]
    off: bool,

    #[arg(long, value_name = "OUTPUT", value_parser = parse_connector_name)]
    same_as: Option<String>,

    #[arg(long, value_name = "OUTPUT", value_parser = parse_connector_name)]
    left_of: Option<String>,

    #[arg(long, value_name = "OUTPUT", value_parser = parse_connector_name)]
    right_of: Option<String>,

    #[arg(long, value_name = "OUTPUT", value_parser = parse_connector_name)]
    above: Option<String>,

    #[arg(long, value_name = "OUTPUT", value_parser = parse_connector_name)]
    below: Option<String>,

    #[arg(long, value_name = "XxY", value_parser = parse_pos, allow_hyphen_values = true)]
    pos: Option<Position>,

    #[arg(long)]
    primary: bool,

    #[arg(
        long,
        value_name = "normal|left|right|inverted",
        value_parser = parse_rotation
    )]
    rotate: Option<Transform>,

    #[arg(
        long,
        value_name = "FACTOR",
        value_parser = parse_positive_number,
        allow_hyphen_values = true
    )]
    scale: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Resolution {
    width: u32,
    height: u32,
    refresh_rate: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Position {
    x: i32,
    y: i32,
}

/// The action selected by the parsed command line.
#[derive(Debug, Clone, PartialEq)]
pub enum CliAction {
    /// List connected outputs and the current logical layout.
    List,
    /// Apply (or verify) one or more output clauses.
    Configure(ConfigCommand),
}

/// Parsed command line.
#[derive(Debug, Clone, PartialEq)]
pub struct Cli {
    action: CliAction,
}

impl Cli {
    /// Borrow the selected action.
    pub fn action(&self) -> &CliAction {
        &self.action
    }

    /// Consume the parsed command line and return its action.
    pub fn into_action(self) -> CliAction {
        self.action
    }
}

/// A complete configuration command with ordered output clauses and global
/// flags.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigCommand {
    /// Output clauses in command-line order.
    pub outputs: Vec<OutputClause>,
    /// Apply persistently with Muffin method 2.
    pub persistent: bool,
    /// Verify only with Muffin method 0.
    pub dry_run: bool,
}

impl ConfigCommand {
    /// Convert the parsed clauses to planner requests.
    pub fn requests(&self) -> Vec<OutputRequest> {
        self.outputs.iter().map(OutputClause::to_request).collect()
    }
}

/// One `--output OUTPUT [OPTIONS]` clause.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputClause {
    pub output: String,
    pub mode: Option<ModeRequest>,
    pub off: bool,
    pub placement: Option<Placement>,
    pub primary: bool,
    pub rotate: Option<Transform>,
    pub scale: Option<f64>,
}

impl OutputClause {
    /// Convert this clause to a planner request.
    pub fn to_request(&self) -> OutputRequest {
        OutputRequest {
            output: self.output.clone(),
            mode: self.mode.clone(),
            off: self.off,
            placement: self.placement.clone(),
            primary: self.primary,
            rotate: self.rotate,
            scale: self.scale,
        }
    }
}

impl ClauseArgs {
    fn into_output_clause(self) -> Result<OutputClause, clap::Error> {
        if self.rate.is_some()
            && self
                .mode
                .as_ref()
                .is_some_and(|resolution| resolution.refresh_rate.is_some())
        {
            let mut command = ClauseArgs::command();
            return Err(command.error(
                ErrorKind::ArgumentConflict,
                format!(
                    "the argument '--rate <HZ>' cannot be used with a refresh rate in '--mode' for output {:?}",
                    self.output
                ),
            ));
        }

        let mode = if self.auto {
            Some(ModeRequest::Auto)
        } else {
            self.mode.map(|resolution| ModeRequest::Resolution {
                width: resolution.width,
                height: resolution.height,
                refresh_rate: resolution.refresh_rate.or(self.rate),
            })
        };

        let placement = if let Some(anchor) = self.same_as {
            Some(Placement::SameAs(anchor))
        } else if let Some(anchor) = self.left_of {
            Some(Placement::Relative {
                anchor,
                direction: RelativePosition::LeftOf,
            })
        } else if let Some(anchor) = self.right_of {
            Some(Placement::Relative {
                anchor,
                direction: RelativePosition::RightOf,
            })
        } else if let Some(anchor) = self.above {
            Some(Placement::Relative {
                anchor,
                direction: RelativePosition::Above,
            })
        } else if let Some(anchor) = self.below {
            Some(Placement::Relative {
                anchor,
                direction: RelativePosition::Below,
            })
        } else {
            self.pos.map(|position| Placement::Absolute {
                x: position.x,
                y: position.y,
            })
        };

        Ok(OutputClause {
            output: self.output,
            mode,
            off: self.off,
            placement,
            primary: self.primary,
            rotate: self.rotate,
            scale: self.scale,
        })
    }
}

fn build_command() -> clap::Command {
    HelpArgs::command()
}

fn command_error(kind: ErrorKind, message: impl Into<String>) -> clap::Error {
    let mut command = build_command();
    command.error(kind, message.into())
}

fn display_help_error(long: bool) -> clap::Error {
    let mut command = build_command();
    let flag = if long { "--help" } else { "-h" };
    match command.try_get_matches_from_mut(["cinnarandr", flag]) {
        Err(error) => error,
        Ok(_) => {
            let help = if long {
                command.render_long_help().to_string()
            } else {
                command.render_help().to_string()
            };
            clap::Error::raw(ErrorKind::DisplayHelp, help)
        }
    }
}

fn display_version_error() -> clap::Error {
    let mut command = build_command();
    match command.try_get_matches_from_mut(["cinnarandr", "--version"]) {
        Err(error) => error,
        Ok(_) => clap::Error::raw(
            ErrorKind::DisplayVersion,
            format!("cinnarandr {}", env!("CARGO_PKG_VERSION")),
        ),
    }
}

fn is_version_flag(token: &str) -> bool {
    token == "--version" || token == "-V"
}

fn is_output_marker(token: &str) -> bool {
    token == "--output" || token.starts_with("--output=")
}

fn is_per_output_option(token: &str) -> bool {
    let name = token.split_once('=').map_or(token, |(name, _value)| name);
    matches!(
        name,
        "--mode"
            | "--rate"
            | "--auto"
            | "--off"
            | "--same-as"
            | "--left-of"
            | "--right-of"
            | "--above"
            | "--below"
            | "--pos"
            | "--primary"
            | "--rotate"
            | "--scale"
    )
}

fn validate_output_name(name: &str) -> Result<(), clap::Error> {
    check_connector_name(name).map_err(|message| command_error(ErrorKind::InvalidValue, message))
}

fn parse_clauses(tokens: &[String]) -> Result<Vec<OutputClause>, clap::Error> {
    let mut raw_clauses: Vec<(String, Vec<String>)> = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        if token == "--output" {
            let Some(name) = tokens.get(index + 1) else {
                return Err(command_error(
                    ErrorKind::InvalidValue,
                    "a value is required for '--output <OUTPUT>' but none was supplied",
                ));
            };
            validate_output_name(name)?;
            raw_clauses.push((name.clone(), Vec::new()));
            index += 2;
        } else if let Some(name) = token.strip_prefix("--output=") {
            validate_output_name(name)?;
            raw_clauses.push((name.to_string(), Vec::new()));
            index += 1;
        } else if let Some((_name, clause_tokens)) = raw_clauses.last_mut() {
            clause_tokens.push(token.clone());
            index += 1;
        } else {
            return Err(command_error(
                ErrorKind::UnknownArgument,
                format!("unexpected argument '{token}' found before '--output <OUTPUT>'"),
            ));
        }
    }

    let mut outputs = Vec::with_capacity(raw_clauses.len());
    for (name, clause_tokens) in raw_clauses {
        let args = ClauseArgs::try_parse_from(
            std::iter::once("cinnarandr".to_string())
                .chain(std::iter::once(name))
                .chain(clause_tokens),
        )?;
        outputs.push(args.into_output_clause()?);
    }
    Ok(outputs)
}

/// Parse command-line arguments in a way that is testable without exiting.
///
/// Usage errors have `exit_code() == 2`; help and version are returned as
/// Clap's `DisplayHelp` / `DisplayVersion` errors with `exit_code() == 0`.
pub fn parse_from<I, T>(args: I) -> Result<Cli, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let raw: Vec<OsString> = args.into_iter().map(Into::into).collect();
    let tokens = raw
        .into_iter()
        .skip(1)
        .map(|arg| {
            arg.into_string().map_err(|_| {
                command_error(
                    ErrorKind::InvalidUtf8,
                    "command-line arguments must be valid UTF-8",
                )
            })
        })
        .collect::<Result<Vec<String>, clap::Error>>()?;

    let has_long_help = tokens.iter().any(|token| token == "--help");
    let has_short_help = tokens.iter().any(|token| token == "-h");
    if has_long_help || has_short_help {
        return Err(display_help_error(has_long_help));
    }
    if tokens.iter().any(|token| is_version_flag(token)) {
        return Err(display_version_error());
    }

    let mut persistent = false;
    let mut dry_run = false;
    let mut query = false;
    let mut rest = Vec::with_capacity(tokens.len());
    for token in tokens {
        match token.as_str() {
            "--persistent" => persistent = true,
            "--dry-run" => dry_run = true,
            "--query" | "-q" => query = true,
            _ => rest.push(token),
        }
    }

    if persistent && dry_run {
        return Err(command_error(
            ErrorKind::ArgumentConflict,
            "the argument '--persistent' cannot be used with '--dry-run'",
        ));
    }

    let Some(first_output_index) = rest.iter().position(|token| is_output_marker(token)) else {
        if persistent || dry_run {
            return Err(command_error(
                ErrorKind::MissingRequiredArgument,
                "the argument '--output <OUTPUT>' is required when using --persistent or --dry-run",
            ));
        }
        if let Some(token) = rest.first() {
            let message = if is_per_output_option(token) {
                format!("the argument '{token}' requires a preceding '--output <OUTPUT>'")
            } else {
                format!("unexpected argument '{token}' found")
            };
            return Err(command_error(ErrorKind::UnknownArgument, message));
        }
        return Ok(Cli {
            action: CliAction::List,
        });
    };

    if query {
        return Err(command_error(
            ErrorKind::ArgumentConflict,
            "the argument '--query' cannot be used with '--output <OUTPUT>'",
        ));
    }

    if first_output_index > 0 {
        if let Some(token) = rest.first() {
            let message = if is_per_output_option(token) {
                format!("the argument '{token}' requires a preceding '--output <OUTPUT>'")
            } else {
                format!("unexpected argument '{token}' found before '--output <OUTPUT>'")
            };
            return Err(command_error(ErrorKind::UnknownArgument, message));
        }
    }

    let outputs = parse_clauses(&rest)?;
    Ok(Cli {
        action: CliAction::Configure(ConfigCommand {
            outputs,
            persistent,
            dry_run,
        }),
    })
}

/// Parse arguments and select the resulting action.
pub fn parse_action_from<I, T>(args: I) -> Result<CliAction, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    parse_from(args).map(Cli::into_action)
}

fn check_connector_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("output name must not be empty".to_string());
    }
    if name.starts_with('-') {
        return Err(format!("output name {name:?} must not start with '-'"));
    }
    Ok(())
}

fn parse_connector_name(value: &str) -> Result<String, String> {
    check_connector_name(value)?;
    Ok(value.to_string())
}

fn parse_positive_number(value: &str) -> Result<f64, String> {
    let parsed: f64 = value
        .parse()
        .map_err(|_| format!("expected a finite positive number, got {value:?}"))?;
    if !parsed.is_finite() || parsed <= 0.0 {
        return Err(format!("expected a finite positive number, got {value:?}"));
    }
    Ok(parsed)
}

fn parse_mode(value: &str) -> Result<Resolution, String> {
    let (resolution_text, rate_text) = match value.split_once('@') {
        Some((resolution, rate)) => (resolution, Some(rate)),
        None => (value, None),
    };
    let (width_text, height_text) = resolution_text.split_once('x').ok_or_else(|| {
        format!("invalid mode {value:?}: expected WIDTHxHEIGHT or WIDTHxHEIGHT@RATE")
    })?;
    let width = parse_dimension(width_text, value)?;
    let height = parse_dimension(height_text, value)?;
    let refresh_rate = match rate_text {
        Some(text) => {
            if text.is_empty()
                || !text
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte == b'.')
                || !text.bytes().any(|byte| byte.is_ascii_digit())
            {
                return Err(format!(
                    "invalid mode {value:?}: refresh rate must be a positive number without signs or spaces"
                ));
            }
            let parsed: f64 = text.parse().map_err(|_| {
                format!("invalid mode {value:?}: refresh rate is not a valid number")
            })?;
            if !parsed.is_finite() || parsed <= 0.0 {
                return Err(format!(
                    "invalid mode {value:?}: refresh rate must be a finite positive number"
                ));
            }
            Some(parsed)
        }
        None => None,
    };
    Ok(Resolution {
        width,
        height,
        refresh_rate,
    })
}

fn parse_dimension(text: &str, whole: &str) -> Result<u32, String> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!(
            "invalid mode {whole:?}: expected WIDTHxHEIGHT with positive decimal integers"
        ));
    }
    let value: u32 = text
        .parse()
        .map_err(|_| format!("invalid mode {whole:?}: dimension {text:?} is out of range"))?;
    if value == 0 {
        return Err(format!(
            "invalid mode {whole:?}: width and height must be greater than zero"
        ));
    }
    Ok(value)
}

fn parse_pos(value: &str) -> Result<Position, String> {
    let (x_text, y_text) = value
        .split_once('x')
        .ok_or_else(|| format!("invalid position {value:?}: expected XxY"))?;
    Ok(Position {
        x: parse_coordinate(x_text, value)?,
        y: parse_coordinate(y_text, value)?,
    })
}

fn parse_coordinate(text: &str, whole: &str) -> Result<i32, String> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!(
            "invalid position {whole:?}: expected signed decimal integers XxY"
        ));
    }
    text.parse::<i32>()
        .map_err(|_| format!("invalid position {whole:?}: coordinate {text:?} is out of range"))
}

fn parse_rotation(value: &str) -> Result<Transform, String> {
    Transform::from_cli_name(value)
        .ok_or_else(|| format!("rotation must be normal, left, right, or inverted, got {value:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planner::ModeRequest;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        parse_from(args.iter().copied())
    }

    fn expect_usage_error(args: &[&str]) -> clap::Error {
        let error = parse(args).expect_err("expected a usage error");
        assert_eq!(
            error.exit_code(),
            2,
            "args {args:?} should be a usage error, got: {error}"
        );
        assert_ne!(error.kind(), ErrorKind::DisplayHelp);
        assert_ne!(error.kind(), ErrorKind::DisplayVersion);
        error
    }

    fn configure(args: &[&str]) -> ConfigCommand {
        match parse(args).expect("arguments should parse").into_action() {
            CliAction::Configure(command) => command,
            CliAction::List => panic!("expected configuration action"),
        }
    }

    fn single_clause(args: &[&str]) -> OutputClause {
        let command = configure(args);
        assert_eq!(command.outputs.len(), 1, "expected one output clause");
        command
            .outputs
            .into_iter()
            .next()
            .expect("single clause exists")
    }

    #[test]
    fn no_arguments_query_and_short_query_select_list() {
        for args in [
            &["cinnarandr"][..],
            &["cinnarandr", "--query"],
            &["cinnarandr", "-q"],
            &["cinnarandr", "-q", "--query"],
        ] {
            let cli = parse(args).expect("list arguments should parse");
            assert_eq!(cli.action(), &CliAction::List);
            assert_eq!(
                parse_action_from(args.iter().copied()).expect("action should parse"),
                CliAction::List
            );
        }
    }

    #[test]
    fn help_and_version_are_clap_display_errors_with_exit_zero() {
        for args in [&["cinnarandr", "--help"][..], &["cinnarandr", "-h"]] {
            let error = parse(args).expect_err("help is returned as a clap error");
            assert_eq!(error.kind(), ErrorKind::DisplayHelp);
            assert_eq!(error.exit_code(), 0);
            let text = error.to_string();
            assert!(text.contains("cinnarandr"));
            assert!(text.contains("--query"));
        }

        for args in [&["cinnarandr", "--version"][..], &["cinnarandr", "-V"]] {
            let error = parse(args).expect_err("version is returned as a clap error");
            assert_eq!(error.kind(), ErrorKind::DisplayVersion);
            assert_eq!(error.exit_code(), 0);
            assert!(error.to_string().contains(env!("CARGO_PKG_VERSION")));
        }

        // Help and version work anywhere, and help wins when both are present.
        for args in [
            &["cinnarandr", "--output", "DP-1", "--help"][..],
            &["cinnarandr", "--version", "--help"],
            &["cinnarandr", "--help", "--version"],
        ] {
            let error = parse(args).expect_err("help should win");
            assert_eq!(error.kind(), ErrorKind::DisplayHelp);
            assert_eq!(error.exit_code(), 0);
        }

        let error = parse(&["cinnarandr", "--output", "DP-1", "--version"])
            .expect_err("version should work anywhere");
        assert_eq!(error.kind(), ErrorKind::DisplayVersion);
        assert_eq!(error.exit_code(), 0);
    }

    #[test]
    fn long_help_lists_options_usage_conflicts_and_examples() {
        let error = parse(&["cinnarandr", "--help"]).expect_err("help is an error");
        assert_eq!(error.kind(), ErrorKind::DisplayHelp);
        assert_eq!(error.exit_code(), 0);
        let text = error.to_string();
        for expected in [
            "Usage:",
            "cinnarandr [--query]",
            "--persistent | --dry-run",
            "--output <OUTPUT>",
            "--query",
            "--persistent",
            "--dry-run",
            "--mode <WxH[@HZ]>",
            "--rate <HZ>",
            "--auto",
            "--off",
            "--same-as <OUTPUT>",
            "--left-of <OUTPUT>",
            "--right-of <OUTPUT>",
            "--above <OUTPUT>",
            "--below <OUTPUT>",
            "--pos <XxY>",
            "--primary",
            "--rotate <normal|left|right|inverted>",
            "--scale <FACTOR>",
            "temporary by default",
            "Muffin method 1",
            "Muffin method 2",
            "Muffin method 0",
            "cannot be combined",
            "requires at least one --output",
            "--query cannot be combined with --output",
            "mutually exclusive",
            "cannot be combined with any other per-output option",
            "--rate requires --mode without @RATE",
            "--auto conflicts with --mode and --rate",
            "Examples:",
            "cinnarandr --output DP-1 --same-as DP-2",
            "cinnarandr --output DP-1 --right-of DP-2",
            "cinnarandr --output DP-1 --mode 1920x1080 --primary",
            "cinnarandr --output HDMI-1 --off",
            "cinnarandr --persistent --output DP-1 --same-as DP-2",
            "cinnarandr --dry-run --output DP-1 --mode 1920x1080@60",
        ] {
            assert!(
                text.contains(expected),
                "long help should contain {expected:?}:\n{text}"
            );
        }
    }

    #[test]
    fn short_help_is_a_real_overview_not_the_long_help() {
        let error = parse(&["cinnarandr", "-h"]).expect_err("short help is an error");
        assert_eq!(error.kind(), ErrorKind::DisplayHelp);
        assert_eq!(error.exit_code(), 0);
        let text = error.to_string();
        for expected in [
            "Usage:",
            "cinnarandr [--query]",
            "--output <OUTPUT>",
            "--query",
            "--persistent",
            "--dry-run",
            "--mode <WxH[@HZ]>",
            "--rate <HZ>",
            "--auto",
            "--off",
            "--same-as <OUTPUT>",
            "--left-of <OUTPUT>",
            "--right-of <OUTPUT>",
            "--above <OUTPUT>",
            "--below <OUTPUT>",
            "--pos <XxY>",
            "--primary",
            "--rotate <normal|left|right|inverted>",
            "--scale <FACTOR>",
            "default with no arguments",
            "default is temporary",
            "cannot be combined with --persistent",
        ] {
            assert!(
                text.contains(expected),
                "short help should contain {expected:?}:\n{text}"
            );
        }
        assert!(
            !text.contains("see a summary with '-h'"),
            "short help must not point back to itself:\n{text}"
        );
        assert!(
            !text.contains("Examples:"),
            "examples are long-help only:\n{text}"
        );
        assert!(
            !text.contains("Changes are temporary by default"),
            "-h should render short help, not long_about:\n{text}"
        );

        // Both help spellings together prefer the long help, and help wins
        // over version regardless of order.
        for args in [
            &["cinnarandr", "-h", "--help"][..],
            &["cinnarandr", "--help", "-h"],
        ] {
            let error = parse(args).expect_err("help should win");
            assert_eq!(error.kind(), ErrorKind::DisplayHelp);
            assert_eq!(error.exit_code(), 0);
            let text = error.to_string();
            assert!(
                text.contains("Examples:"),
                "args {args:?} should produce long help:\n{text}"
            );
        }

        let error = parse(&["cinnarandr", "-h", "--version"]).expect_err("help should win");
        assert_eq!(error.kind(), ErrorKind::DisplayHelp);
        assert_eq!(error.exit_code(), 0);
        let text = error.to_string();
        assert!(
            !text.contains("cinnarandr 0."),
            "short help should win over --version:\n{text}"
        );
    }

    #[test]
    fn unknown_arguments_and_bad_output_names_are_usage_errors() {
        for args in [
            &["cinnarandr", "--bogus"][..],
            &["cinnarandr", "extra"],
            &["cinnarandr", "--output"],
            &["cinnarandr", "--output", ""],
            &["cinnarandr", "--output="],
            &["cinnarandr", "--output", "-DP-1"],
            &["cinnarandr", "--output=-DP-1"],
            &["cinnarandr", "--output", "   "],
            &["cinnarandr", "--output", "DP-1", "--bogus"],
            &["cinnarandr", "--output", "DP-1", "extra"],
            &["cinnarandr", "--output", "DP-1", "--mode"],
        ] {
            expect_usage_error(args);
        }

        let missing = expect_usage_error(&["cinnarandr", "--output"]);
        assert!(missing.to_string().contains("--output"));
    }

    #[test]
    fn options_before_first_output_are_usage_errors() {
        for args in [
            &["cinnarandr", "--mode", "1920x1080"][..],
            &["cinnarandr", "--primary"],
            &["cinnarandr", "--mode", "1920x1080", "--output", "DP-1"],
            &["cinnarandr", "--primary", "--output", "DP-1"],
            &["cinnarandr", "--rotate", "left", "--output", "DP-1"],
            &["cinnarandr", "--mode=1920x1080", "--output", "DP-1"],
        ] {
            let error = expect_usage_error(args);
            assert!(
                error.to_string().contains("requires a preceding")
                    || error.to_string().contains("before '--output"),
                "unexpected error for {args:?}: {error}"
            );
        }
    }

    #[test]
    fn non_utf8_arguments_are_usage_errors() {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;

            let bad = OsString::from_vec(vec![b'D', b'P', 0xff]);
            let error = parse_from(vec![OsString::from("cinnarandr"), bad])
                .expect_err("non-UTF-8 should fail");
            assert_eq!(error.exit_code(), 2);
            assert_eq!(error.kind(), ErrorKind::InvalidUtf8);
        }
    }

    #[test]
    fn basic_config_parses_into_planner_request() {
        let command = configure(&["cinnarandr", "--output", "DP-1", "--same-as", "DP-2"]);
        assert!(!command.persistent);
        assert!(!command.dry_run);
        assert_eq!(command.outputs.len(), 1);
        let clause = &command.outputs[0];
        assert_eq!(clause.output, "DP-1");
        assert_eq!(
            clause.placement,
            Some(Placement::SameAs("DP-2".to_string()))
        );
        assert_eq!(clause.mode, None);
        assert!(!clause.off);
        assert!(!clause.primary);
        assert_eq!(clause.rotate, None);
        assert_eq!(clause.scale, None);
        assert_eq!(
            command.requests(),
            vec![OutputRequest {
                output: "DP-1".to_string(),
                mode: None,
                off: false,
                placement: Some(Placement::SameAs("DP-2".to_string())),
                primary: false,
                rotate: None,
                scale: None,
            }]
        );
    }

    #[test]
    fn multi_clause_order_output_equals_and_bare_clause() {
        let command = configure(&[
            "cinnarandr",
            "--output",
            "DP-1",
            "--mode",
            "1920x1080",
            "--primary",
            "--output=HDMI-1",
            "--off",
            "--output",
            "DP-3",
            "--right-of",
            "DP-1",
            "--scale",
            "2",
            "--rotate",
            "left",
            "--output",
            "DP-4",
        ]);
        assert_eq!(command.outputs.len(), 4);
        assert_eq!(command.outputs[0].output, "DP-1");
        assert_eq!(
            command.outputs[0].mode,
            Some(ModeRequest::Resolution {
                width: 1920,
                height: 1080,
                refresh_rate: None,
            })
        );
        assert!(command.outputs[0].primary);
        assert!(!command.outputs[0].off);

        assert_eq!(command.outputs[1].output, "HDMI-1");
        assert!(command.outputs[1].off);
        assert!(!command.outputs[1].primary);

        assert_eq!(command.outputs[2].output, "DP-3");
        assert_eq!(
            command.outputs[2].placement,
            Some(Placement::Relative {
                anchor: "DP-1".to_string(),
                direction: RelativePosition::RightOf,
            })
        );
        assert_eq!(command.outputs[2].scale, Some(2.0));
        assert_eq!(command.outputs[2].rotate, Some(Transform::Left));

        let bare = &command.outputs[3];
        assert_eq!(bare.output, "DP-4");
        assert_eq!(bare.to_request().output, "DP-4");
        assert_eq!(bare.mode, None);
        assert!(!bare.off);
        assert_eq!(bare.placement, None);
        assert!(!bare.primary);
        assert_eq!(bare.rotate, None);
        assert_eq!(bare.scale, None);
    }

    #[test]
    fn duplicate_output_clauses_are_allowed_for_the_planner_to_reject() {
        let command = configure(&[
            "cinnarandr",
            "--output",
            "DP-1",
            "--off",
            "--output",
            "DP-1",
            "--primary",
        ]);
        assert_eq!(command.outputs.len(), 2);
        let requests = command.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].output, "DP-1");
        assert_eq!(requests[1].output, "DP-1");
    }

    #[test]
    fn globals_work_in_any_position_and_repeat_harmlessly() {
        for args in [
            &[
                "cinnarandr",
                "--persistent",
                "--output",
                "A",
                "--same-as",
                "B",
            ][..],
            &[
                "cinnarandr",
                "--output",
                "A",
                "--persistent",
                "--same-as",
                "B",
            ],
            &[
                "cinnarandr",
                "--output",
                "A",
                "--same-as",
                "B",
                "--persistent",
            ],
            &[
                "cinnarandr",
                "--persistent",
                "--output",
                "A",
                "--persistent",
                "--same-as",
                "B",
            ],
        ] {
            let command = configure(args);
            assert!(command.persistent, "args {args:?}");
            assert!(!command.dry_run, "args {args:?}");
            assert_eq!(command.outputs.len(), 1);
            assert_eq!(
                command.outputs[0].placement,
                Some(Placement::SameAs("B".to_string()))
            );
        }

        for args in [
            &["cinnarandr", "--dry-run", "--output", "A", "--same-as", "B"][..],
            &["cinnarandr", "--output", "A", "--dry-run", "--same-as", "B"],
            &["cinnarandr", "--output", "A", "--same-as", "B", "--dry-run"],
            &[
                "cinnarandr",
                "--dry-run",
                "--output",
                "A",
                "--dry-run",
                "--same-as",
                "B",
            ],
        ] {
            let command = configure(args);
            assert!(command.dry_run, "args {args:?}");
            assert!(!command.persistent, "args {args:?}");
            assert_eq!(command.outputs.len(), 1);
            assert_eq!(
                command.outputs[0].placement,
                Some(Placement::SameAs("B".to_string()))
            );
        }
    }

    #[test]
    fn global_flag_conflicts_and_missing_output_are_usage_errors() {
        for args in [
            &["cinnarandr", "--persistent", "--dry-run", "--output", "A"][..],
            &["cinnarandr", "--output", "A", "--dry-run", "--persistent"],
            &["cinnarandr", "--persistent", "--dry-run"],
            &["cinnarandr", "--persistent"],
            &["cinnarandr", "--dry-run"],
            &["cinnarandr", "--query", "--persistent"],
            &["cinnarandr", "-q", "--dry-run"],
            &["cinnarandr", "--query", "--output", "A"],
            &["cinnarandr", "-q", "--output", "A", "--off"],
            &["cinnarandr", "--output", "A", "--query"],
        ] {
            expect_usage_error(args);
        }
    }

    #[test]
    fn every_placement_option_maps_to_planner_placement() {
        let cases: [(&[&str], Placement); 9] = [
            (
                &["--same-as", "DP-2"],
                Placement::SameAs("DP-2".to_string()),
            ),
            (
                &["--left-of", "DP-2"],
                Placement::Relative {
                    anchor: "DP-2".to_string(),
                    direction: RelativePosition::LeftOf,
                },
            ),
            (
                &["--right-of", "DP-2"],
                Placement::Relative {
                    anchor: "DP-2".to_string(),
                    direction: RelativePosition::RightOf,
                },
            ),
            (
                &["--above", "DP-2"],
                Placement::Relative {
                    anchor: "DP-2".to_string(),
                    direction: RelativePosition::Above,
                },
            ),
            (
                &["--below", "DP-2"],
                Placement::Relative {
                    anchor: "DP-2".to_string(),
                    direction: RelativePosition::Below,
                },
            ),
            (&["--pos", "1920x0"], Placement::Absolute { x: 1920, y: 0 }),
            (&["--pos", "-100x0"], Placement::Absolute { x: -100, y: 0 }),
            (&["--pos", "0x-20"], Placement::Absolute { x: 0, y: -20 }),
            (
                &["--pos", "-100x-20"],
                Placement::Absolute { x: -100, y: -20 },
            ),
        ];
        for (options, expected) in cases {
            let mut args = vec!["cinnarandr", "--output", "DP-1"];
            args.extend_from_slice(options);
            let clause = single_clause(&args);
            assert_eq!(clause.placement, Some(expected.clone()), "args {options:?}");
            assert_eq!(clause.to_request().placement, Some(expected));
        }
    }

    #[test]
    fn pairwise_placement_conflicts_are_usage_errors() {
        let placements: [(&str, &str); 6] = [
            ("--same-as", "B"),
            ("--left-of", "B"),
            ("--right-of", "B"),
            ("--above", "B"),
            ("--below", "B"),
            ("--pos", "0x0"),
        ];
        for first in 0..placements.len() {
            for second in (first + 1)..placements.len() {
                let (first_option, first_value) = placements[first];
                let (second_option, second_value) = placements[second];
                let args = [
                    "cinnarandr",
                    "--output",
                    "A",
                    first_option,
                    first_value,
                    second_option,
                    second_value,
                ];
                expect_usage_error(&args);
            }
        }
    }

    #[test]
    fn invalid_pos_mode_rate_scale_rotate_and_anchor_values_are_usage_errors() {
        for value in [
            "1920",
            "1920x",
            "x1080",
            "1920x0x0",
            "1.5x0",
            "+10x0",
            " 10x0",
            "10x 0",
            "999999999999x0",
            "10x999999999999",
            "",
        ] {
            expect_usage_error(&["cinnarandr", "--output", "DP-1", "--pos", value]);
        }

        for value in [
            "1920",
            "1920x",
            "x1080",
            "0x1080",
            "1920x0",
            "0x0",
            "-1920x1080",
            "1920x1080@",
            "@60",
            "1920x1080@0",
            "1920x1080@0.0",
            "1920x1080@-60",
            "1920x1080@+60",
            "1920x1080@NaN",
            "1920x1080@inf",
            "1920x1080@60@60",
            "1920x1080@ 60",
            "1920x1080@1e2",
            "4294967296x1080",
            "1920x4294967296",
            "",
        ] {
            expect_usage_error(&["cinnarandr", "--output", "DP-1", "--mode", value]);
        }

        for value in ["0", "0.0", "-60", "NaN", "nan", "inf", "-inf", "abc", ""] {
            expect_usage_error(&[
                "cinnarandr",
                "--output",
                "DP-1",
                "--mode",
                "1920x1080",
                "--rate",
                value,
            ]);
        }

        for value in ["0", "0.0", "-1", "NaN", "inf", "abc", ""] {
            expect_usage_error(&["cinnarandr", "--output", "DP-1", "--scale", value]);
        }

        for value in [
            "flipped",
            "flipped-left",
            "flipped-inverted",
            "flipped-right",
            "sideways",
            "",
        ] {
            expect_usage_error(&["cinnarandr", "--output", "DP-1", "--rotate", value]);
        }

        for args in [
            &["cinnarandr", "--output", "DP-1", "--same-as", ""][..],
            &["cinnarandr", "--output", "DP-1", "--same-as=-DP-2"],
            &["cinnarandr", "--output", "DP-1", "--left-of", ""],
            &["cinnarandr", "--output", "DP-1", "--right-of=-DP-2"],
            &["cinnarandr", "--output", "DP-1", "--above", "-DP-2"],
            &["cinnarandr", "--output", "DP-1", "--below", ""],
        ] {
            expect_usage_error(args);
        }
    }

    #[test]
    fn rotate_accepts_cli_names_case_insensitively_and_trimmed() {
        for (value, expected) in [
            ("normal", Transform::Normal),
            ("NORMAL", Transform::Normal),
            (" left ", Transform::Left),
            ("Right", Transform::Right),
            ("inverted", Transform::Inverted),
        ] {
            let clause = single_clause(&["cinnarandr", "--output", "DP-1", "--rotate", value]);
            assert_eq!(clause.rotate, Some(expected));
            assert_eq!(clause.to_request().rotate, Some(expected));
        }
    }

    #[test]
    fn mode_forms_rate_merging_and_auto_conversion() {
        let cases: [(&[&str], ModeRequest); 4] = [
            (
                &["--mode", "1920x1080"],
                ModeRequest::Resolution {
                    width: 1920,
                    height: 1080,
                    refresh_rate: None,
                },
            ),
            (
                &["--mode", "1920x1080@59.94"],
                ModeRequest::Resolution {
                    width: 1920,
                    height: 1080,
                    refresh_rate: Some(59.94),
                },
            ),
            (
                &["--mode", "1920x1080", "--rate", "75.5"],
                ModeRequest::Resolution {
                    width: 1920,
                    height: 1080,
                    refresh_rate: Some(75.5),
                },
            ),
            (&["--auto"], ModeRequest::Auto),
        ];
        for (options, expected) in cases {
            let mut args = vec!["cinnarandr", "--output", "DP-1"];
            args.extend_from_slice(options);
            let clause = single_clause(&args);
            assert_eq!(clause.mode, Some(expected.clone()), "options {options:?}");
            assert_eq!(clause.to_request().mode, Some(expected));
        }

        for options in [
            &["--rate", "60"][..],
            &["--mode", "1920x1080@60", "--rate", "60"],
            &["--mode", "1920x1080@59.94", "--rate", "60"],
            &["--auto", "--mode", "1920x1080"],
            &["--auto", "--rate", "60"],
            &["--auto", "--mode", "1920x1080", "--rate", "60"],
        ] {
            let mut args = vec!["cinnarandr", "--output", "DP-1"];
            args.extend_from_slice(options);
            expect_usage_error(&args);
        }
    }

    #[test]
    fn off_conflicts_with_every_other_option_and_bare_off_converts() {
        let options: [&[&str]; 12] = [
            &["--mode", "1920x1080"],
            &["--mode", "1920x1080", "--rate", "60"],
            &["--auto"],
            &["--same-as", "B"],
            &["--left-of", "B"],
            &["--right-of", "B"],
            &["--above", "B"],
            &["--below", "B"],
            &["--pos", "0x0"],
            &["--primary"],
            &["--rotate", "left"],
            &["--scale", "2"],
        ];
        for option in options {
            let mut args = vec!["cinnarandr", "--output", "DP-1", "--off"];
            args.extend_from_slice(option);
            expect_usage_error(&args);
        }

        let clause = single_clause(&["cinnarandr", "--output", "DP-1", "--off"]);
        assert!(clause.off);
        let request = clause.to_request();
        assert!(request.off);
        assert_eq!(request.output, "DP-1");
        assert_eq!(request.mode, None);
        assert_eq!(request.placement, None);
        assert!(!request.primary);
        assert_eq!(request.rotate, None);
        assert_eq!(request.scale, None);
    }

    #[test]
    fn repeated_options_in_a_clause_are_usage_errors() {
        for options in [
            &["--mode", "1920x1080", "--mode", "1280x720"][..],
            &["--mode", "1920x1080", "--rate", "60", "--rate", "75"],
            &["--auto", "--auto"],
            &["--off", "--off"],
            &["--same-as", "B", "--same-as", "C"],
            &["--left-of", "B", "--left-of", "C"],
            &["--pos", "0x0", "--pos", "1x1"],
            &["--primary", "--primary"],
            &["--rotate", "left", "--rotate", "right"],
            &["--scale", "1", "--scale", "2"],
        ] {
            let mut args = vec!["cinnarandr", "--output", "DP-1"];
            args.extend_from_slice(options);
            expect_usage_error(&args);
        }
    }

    #[test]
    fn conversion_covers_all_request_fields_and_multiple_clauses() {
        let command = configure(&[
            "cinnarandr",
            "--output",
            "DP-1",
            "--mode",
            "1920x1080",
            "--rate",
            "59.94",
            "--right-of",
            "DP-2",
            "--primary",
            "--rotate",
            "inverted",
            "--scale",
            "1.5",
            "--output",
            "HDMI-1",
            "--auto",
            "--output",
            "DP-3",
            "--off",
        ]);
        assert_eq!(
            command.requests(),
            vec![
                OutputRequest {
                    output: "DP-1".to_string(),
                    mode: Some(ModeRequest::Resolution {
                        width: 1920,
                        height: 1080,
                        refresh_rate: Some(59.94),
                    }),
                    off: false,
                    placement: Some(Placement::Relative {
                        anchor: "DP-2".to_string(),
                        direction: RelativePosition::RightOf,
                    }),
                    primary: true,
                    rotate: Some(Transform::Inverted),
                    scale: Some(1.5),
                },
                OutputRequest {
                    output: "HDMI-1".to_string(),
                    mode: Some(ModeRequest::Auto),
                    off: false,
                    placement: None,
                    primary: false,
                    rotate: None,
                    scale: None,
                },
                OutputRequest {
                    output: "DP-3".to_string(),
                    mode: None,
                    off: true,
                    placement: None,
                    primary: false,
                    rotate: None,
                    scale: None,
                },
            ]
        );
    }
}
