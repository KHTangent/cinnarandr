use std::process::ExitCode;

use cinnarandr::cli::{self, Action, Cli};
use cinnarandr::muffin::{self, MuffinError};
use cinnarandr::render;

fn main() -> ExitCode {
    let cli = match cli::parse_from(std::env::args_os()) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    };
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("cinnarandr: {error}");
            ExitCode::from(1)
        }
    }
}

fn run(cli: &Cli) -> Result<(), MuffinError> {
    match cli.action() {
        Action::List => {
            let connection = muffin::connect_session()?;
            let state = muffin::get_current_state(&connection)?;
            print!("{}", render::render_state(&state));
            Ok(())
        }
    }
}
