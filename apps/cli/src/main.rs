//! `dronerefly`: flight logs of any format to .refly, GPX, KML, GeoJSON or CSV, and what a flight
//! holds, its images included, from the command line. The conversion is `dronerefly-flight-log`'s, the same as the app's
//! and the package's.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

mod convert;
mod exif;
mod images;
mod info;
mod open;

#[derive(Parser)]
#[command(
    name = "dronerefly",
    version,
    about = "Flight logs of DJI, ArduPilot, Betaflight, Parrot and more to .refly, GPX, KML, \
             GeoJSON or CSV",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Convert logs to a flight file (.refly) or another format, beside each log by default
    Convert(convert::ConvertArgs),
    /// Show what a flight holds: its aircraft, time, place and totals
    Info(info::InfoArgs),
    /// Write the images some DJI logs hold, a file each, with their date and place
    Images(images::ImagesArgs),
}

/// The logs to read, and the keys of the encrypted DJI ones
#[derive(Args)]
pub(crate) struct Logs {
    /// Flight logs, or flight files (.refly)
    #[arg(value_name = "LOG", required = true)]
    paths: Vec<PathBuf>,

    /// Key of the DJI developer program, to fetch the keys of the encrypted DJI logs (version 13
    /// and later)
    #[arg(long, env = "DJI_API_KEY", hide_env_values = true, value_name = "KEY")]
    dji_api_key: Option<String>,

    /// Folder where the keys of the encrypted DJI logs are kept: read from it when there, written
    /// to it once fetched, to read the logs again offline
    #[arg(long, value_name = "DIR")]
    keychains: Option<PathBuf>,
}

/// Tells why a log failed, after its path; the others go on
pub(crate) fn report(path: &std::path::Path, error: &str) {
    // The converter's messages are sentences: here they follow a colon
    let mut chars = error.chars();
    let lower = match (chars.next(), chars.next()) {
        (Some(first), Some(second)) if second.is_lowercase() || second == ' ' => first
            .to_lowercase()
            .chain(error[first.len_utf8()..].chars())
            .collect(),
        _ => error.to_owned(),
    };
    eprintln!("error: {}: {}", path.display(), lower.trim_end_matches('.'));
}

fn main() -> ExitCode {
    let ok = match Cli::parse().command {
        Command::Convert(args) => convert::run(&args),
        Command::Info(args) => info::run(&args),
        Command::Images(args) => images::run(&args),
    };
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
