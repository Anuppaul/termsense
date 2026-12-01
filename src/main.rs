mod diagnosis;

use clap::{Parser, Subcommand};
use std::process::ExitCode;

#[derive(Parser, Debug)]
#[command(
    name = "termsense",
    version,
    about = "Offline terminal error diagnosis for Linux"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Classify a supplied command outcome; reads bounded UTF-8 output from stdin.
    Diagnose {
        /// Executable name, not a shell command line.
        program: String,
        #[arg(long)]
        status: i32,
        /// Mark output as incomplete; suppress diagnostic hypotheses.
        #[arg(long)]
        incomplete: bool,
    },
    /// Report the diagnostic engine's current capabilities.
    Status,
    /// Check whether the diagnostic engine can run.
    Doctor,
}

fn main() -> ExitCode {
    if !cfg!(target_os = "linux") {
        eprintln!("TermSense is Linux-only.");
        return ExitCode::FAILURE;
    }

    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("termsense: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), String> {
    match cli.command {
        Command::Diagnose {
            program,
            status,
            incomplete,
        } => {
            use std::io::Read;
            const MAX_OUTPUT: usize = 64 * 1024;
            if !(0..=255).contains(&status) {
                return Err("shell exit status must be between 0 and 255".into());
            }
            let mut bytes = Vec::new();
            std::io::stdin()
                .lock()
                .take((MAX_OUTPUT + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.len() > MAX_OUTPUT {
                return Err("diagnostic input exceeds 64 KiB".into());
            }
            let output = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
            let result = if incomplete {
                diagnosis::incomplete()
            } else {
                diagnosis::classify(&program, status, output)
            };
            println!(
                "{}",
                serde_json::to_string(&result).map_err(|e| e.to_string())?
            );
        }
        Command::Status => {
            println!("TermSense {}", env!("CARGO_PKG_VERSION"));
            println!("platform: linux");
            println!("engine: deterministic diagnostics");
            println!("network required: no");
            println!("automatic capture: unavailable");
            println!("AI inference: unavailable");
        }
        Command::Doctor => {
            println!("TermSense doctor");
            println!("  Linux: ok");
            println!("  Manual diagnostic CLI: available");
        }
    }
    Ok(())
}
