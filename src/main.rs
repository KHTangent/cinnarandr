use std::process::ExitCode;

use cinnarandr::app;
use cinnarandr::cli;

fn main() -> ExitCode {
    let cli = match cli::parse_from(std::env::args_os()) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    };
    match app::run(cli.into_action()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("cinnarandr: {error}");
            ExitCode::from(1)
        }
    }
}
