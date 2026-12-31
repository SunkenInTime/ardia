#[cfg_attr(windows, path = "platform/command/windows.rs")]
#[cfg_attr(not(windows), path = "platform/command/unsupported.rs")]
mod platform;

use std::process::ExitCode;

use serde_json::Value;
use shell_migration::cli::{self, Command, Environment};

fn environment() -> Environment {
    let read = |name: &str| std::env::var(name).ok();
    Environment {
        local_app_data: read("LOCALAPPDATA"),
        roaming_app_data: read("APPDATA"),
        ardia_data_dir: read("ARDIA_DATA_DIR"),
    }
}

fn finish(ran: Result<(Value, u8), &'static str>) -> ExitCode {
    match ran {
        Ok((report, code)) => {
            println!("{report}");
            ExitCode::from(code)
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(64)
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match cli::parse(&args, &environment()) {
        Ok(Command::Help) => {
            println!("{}", cli::USAGE);
            ExitCode::SUCCESS
        }
        Ok(Command::Migrate(layout)) => finish(platform::run(&layout)),
        Ok(Command::MigrateChromium(layout)) => finish(platform::run_chromium(&layout)),
        Err(message) => {
            eprintln!("{message}\n{}", cli::USAGE);
            ExitCode::from(64)
        }
    }
}
