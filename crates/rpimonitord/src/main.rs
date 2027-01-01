#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process;

mod cli;
// Temporary exception approved for this PR until configuration loading is
// fully wired into the binary in #480.
#[allow(dead_code)]
mod config;
mod modules;
mod show;

use config::loader;

const VERSION: &str = "{DEVELOPMENT}";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    let options = match cli::parse_cli(&args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            process::exit(1);
        }
    };

    if options.help {
        cli::print_help();
        return;
    }

    if options.version {
        let executable = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("rpimonitord"));
        eprintln!("{} version {}", executable.display(), VERSION);
        return;
    }

    if !options.show {
        let outcome = loader::load_files(cli::configuration_paths(&options));
        if let Some(event) = outcome.events.into_iter().next() {
            eprintln!("{}", show::CommandError::Load(event));
            process::exit(1);
        }
        eprintln!("rpimonitord: no Rust implementation for this option yet");
        return;
    }

    let host_time = show::host_time();
    let mut diagnostics = match show::prepare_diagnostics(&options) {
        Ok(diagnostics) => diagnostics,
        Err(error) => {
            eprintln!("{error}");
            process::exit(1);
        }
    };
    if let Err(error) = show::run_show(&options, host_time, &mut diagnostics) {
        show::report(&mut diagnostics, &error.to_string());
        process::exit(1);
    }
}
