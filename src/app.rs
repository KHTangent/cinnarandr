//! Runtime orchestration: connect to Muffin, plan, and apply configurations.

use crate::cli::{CliAction, ConfigCommand};
use crate::muffin::{self, ApplyMethod, MuffinError};
use crate::planner::{self, PlanError, PlannedConfig};
use crate::render;

/// Maximum number of read-plan-apply attempts when Muffin reports a stale
/// serial (the initial attempt plus two retries).
const MAX_ATTEMPTS: u32 = 3;

/// Errors returned by the application orchestration layer.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(transparent)]
    Muffin(#[from] MuffinError),

    #[error(transparent)]
    Plan(Box<PlanError>),

    #[error(
        "display configuration kept changing (stale serial); gave up after {attempts} attempts: {last}"
    )]
    StaleSerialExhausted {
        attempts: u32,
        #[source]
        last: MuffinError,
    },
}

impl From<PlanError> for AppError {
    fn from(error: PlanError) -> Self {
        Self::Plan(Box::new(error))
    }
}

/// Run the selected command-line action.
pub fn run(action: CliAction) -> Result<(), AppError> {
    match action {
        CliAction::List => list(),
        CliAction::Configure(command) => configure(&command),
    }
}

fn list() -> Result<(), AppError> {
    let connection = muffin::connect_session()?;
    let state = muffin::get_current_state(&connection)?;
    print!("{}", render::render_state(&state));
    Ok(())
}

fn apply_method(command: &ConfigCommand) -> ApplyMethod {
    if command.dry_run {
        ApplyMethod::Verify
    } else if command.persistent {
        ApplyMethod::Persistent
    } else {
        ApplyMethod::Temporary
    }
}

fn configure(command: &ConfigCommand) -> Result<(), AppError> {
    let connection = muffin::connect_session()?;
    let method = apply_method(command);
    let requests = command.requests();
    let mut attempt = 0;
    loop {
        attempt += 1;
        let state = muffin::get_current_state(&connection)?;
        let planned = planner::plan(&state, &requests)?;
        if method == ApplyMethod::Temporary && planned.is_noop(&state) {
            println!("No changes.");
            return Ok(());
        }
        match muffin::apply_monitors_config(&connection, state.serial, method, &planned) {
            Ok(()) => {
                report_success(method, &planned);
                return Ok(());
            }
            Err(error) if error.is_stale_serial() => {
                if attempt >= MAX_ATTEMPTS {
                    return Err(AppError::StaleSerialExhausted {
                        attempts: attempt,
                        last: error,
                    });
                }
            }
            Err(error) => return Err(AppError::Muffin(error)),
        }
    }
}

fn report_success(method: ApplyMethod, planned: &PlannedConfig) {
    match method {
        ApplyMethod::Verify => {
            let summary = render::render_planned_config(planned);
            println!("{summary}Dry run: configuration is valid and was not applied.");
        }
        ApplyMethod::Temporary => println!("Configuration applied."),
        ApplyMethod::Persistent => println!(
            "Persistent configuration applied; confirm it in Cinnamon's \"Keep these display settings?\" dialog."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    fn command(persistent: bool, dry_run: bool) -> ConfigCommand {
        ConfigCommand {
            outputs: Vec::new(),
            persistent,
            dry_run,
        }
    }

    #[test]
    fn apply_method_selects_verify_temporary_and_persistent() {
        assert_eq!(apply_method(&command(false, false)), ApplyMethod::Temporary);
        assert_eq!(apply_method(&command(true, false)), ApplyMethod::Persistent);
        assert_eq!(apply_method(&command(false, true)), ApplyMethod::Verify);
    }

    #[test]
    fn stale_serial_exhausted_reports_attempts_and_underlying_error() {
        let last = MuffinError::Method {
            name: "org.freedesktop.DBus.Error.AccessDenied".to_string(),
            message: Some("The configuration is stale".to_string()),
        };
        let error = AppError::StaleSerialExhausted { attempts: 3, last };
        let text = error.to_string();
        assert!(text.contains("kept changing"));
        assert!(text.contains("stale serial"));
        assert!(text.contains("3 attempts"));
        assert!(text.contains("AccessDenied"));
        assert!(text.contains("The configuration is stale"));
        assert!(error.source().is_some());
    }
}
