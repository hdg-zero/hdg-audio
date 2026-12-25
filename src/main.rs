use std::process::ExitCode;

use clap::Parser;
use hdg_audio::cli::Cli;

fn main() -> ExitCode {
    Cli::parse().run().unwrap_or_else(|error| {
        eprintln!("hdg-audio : {error:#}");
        ExitCode::FAILURE
    })
}
