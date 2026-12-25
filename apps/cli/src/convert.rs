//! `dronerefly convert`: each log to a file of each format asked, beside it, in a folder or to
//! the standard output.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use dronerefly_flight_log::{Export, ExportFlight, Format};
use dronerefly_model::table::{Rows, Table};
use dronerefly_model::Channel;

use crate::{open, report, Logs};

#[derive(Args)]
pub(crate) struct ConvertArgs {
    #[command(flatten)]
    logs: Logs,

    /// The formats to write, one file each: refly, gpx, kml, geojson, csv
    #[arg(short, long, value_name = "FORMAT", value_delimiter = ',', default_value = "refly", value_parser = format)]
    to: Vec<Format>,

    /// The file to write, or `-` for the standard output; a folder when there are several logs or
    /// formats. Without it, each file goes beside its log
    #[arg(short, long, value_name = "PATH")]
    output: Option<PathBuf>,

    /// Name of the track in GPX and KML: the aircraft's by default
    #[arg(long)]
    name: Option<String>,

    /// Leave out the serial numbers of the aircraft, the remote, the cameras, the gimbals and the
    /// batteries, to share a flight (refly, geojson)
    #[arg(long)]
    no_serials: bool,

    /// Leave out the images the log holds, to share a flight or for a smaller file (refly)
    #[arg(long)]
    no_images: bool,

    /// Round the values to the precision of the sensors, for a smaller file: about a third less
    /// for a log of PX4 or ArduPilot. They are no longer the log's to the last digit (refly)
    #[arg(long)]
    compact: bool,

    /// In CSV, only these channels, in this order: their ids, as `latitude,longitude,height_above_takeoff`
    #[arg(long, value_name = "IDS", value_delimiter = ',', value_parser = channel)]
    channels: Option<Vec<Channel>>,

    /// In CSV, the rows a second, up to those of the fastest stream: 1, or 0.1 for one every ten
    /// seconds
    #[arg(long, value_name = "HZ", default_value_t = 10.0, value_parser = rate, conflicts_with = "stream")]
    rate: f64,

    /// In CSV, a row per record of this stream, as recorded, instead of rows at a rate
    #[arg(long, value_name = "NAME")]
    stream: Option<String>,

    /// In CSV, only the rows from this time of the flight, in seconds, included
    #[arg(long, value_name = "SECONDS", value_parser = seconds)]
    start: Option<f64>,

    /// In CSV, only the rows up to this time of the flight, in seconds, included
    #[arg(long, value_name = "SECONDS", value_parser = seconds)]
    end: Option<f64>,
}

fn format(id: &str) -> Result<Format, String> {
    Format::from_id(id).ok_or_else(|| {
        let ids: Vec<_> = Format::ALL.iter().map(|format| format.id()).collect();
        format!("no format `{id}`: {}", ids.join(", "))
    })
}

fn channel(id: &str) -> Result<Channel, String> {
    Channel::from_id(id).ok_or_else(|| format!("no channel `{id}`"))
}

fn rate(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(rate) if rate.is_finite() && rate > 0.0 => Ok(rate),
        _ => Err("a number above 0".into()),
    }
}

fn seconds(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(t) if t.is_finite() && t >= 0.0 => Ok(t),
        _ => Err("a number of seconds".into()),
    }
}

/// Where the files go
enum Output {
    Beside,
    Stdout,
    File(PathBuf),
    Folder(PathBuf),
}

pub(crate) fn run(args: &ConvertArgs) -> bool {
    if matches!((args.start, args.end), (Some(start), Some(end)) if start > end) {
        eprintln!("error: --start is after --end");
        return false;
    }
    let several = args.logs.paths.len() * args.to.len() > 1;
    let output = match &args.output {
        None => Output::Beside,
        Some(path) if path.as_os_str() == "-" => {
            if several {
                eprintln!("error: one log and one format only go to the standard output");
                return false;
            }
            Output::Stdout
        }
        Some(path) if several || path.is_dir() => Output::Folder(path.clone()),
        Some(path) => Output::File(path.clone()),
    };
    let rows = match &args.stream {
        Some(stream) => Rows::Stream(stream.clone()),
        None => Rows::Rate(args.rate),
    };

    let mut ok = true;
    let mut written = HashSet::new();
    for path in &args.logs.paths {
        let flight = match open::flight(path, &args.logs) {
            Ok(flight) => flight,
            Err(error) => {
                report(path, &error);
                ok = false;
                continue;
            }
        };
        // A stream it doesn't have would give rows at the default rate
        if let (Some(stream), true) = (&args.stream, args.to.contains(&Format::Csv)) {
            let streams = Table::streams(&flight);
            if !streams.contains(&stream.as_str()) {
                report(
                    path,
                    &format!(
                        "no stream `{stream}`: its streams are {}",
                        streams.join(", ")
                    ),
                );
                ok = false;
                continue;
            }
        }
        for &format in &args.to {
            let to = Export {
                name: args.name.clone(),
                channels: args.channels.clone(),
                rows: rows.clone(),
                from: args.start,
                to: args.end,
                serials: !args.no_serials,
                images: !args.no_images,
                compact: args.compact,
                ..Export::new(format)
            };
            let result = flight
                .export(to)
                .map_err(|error| error.message)
                .and_then(|content| write(path, format, &output, &content, &mut written));
            if let Err(error) = result {
                report(path, &error);
                ok = false;
            }
        }
    }
    ok
}

/// Writes a file of a log, and tells where
fn write(
    log: &Path,
    format: Format,
    output: &Output,
    content: &[u8],
    written: &mut HashSet<PathBuf>,
) -> Result<(), String> {
    let name = format.file_name(&log.file_name().unwrap_or_default().to_string_lossy());
    let path = match output {
        Output::Stdout => {
            let mut stdout = std::io::stdout().lock();
            return match stdout.write_all(content).and_then(|()| stdout.flush()) {
                // A reader that has had enough, as `head`
                Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => {
                    Err(format!("the standard output: {error}"))
                }
                _ => Ok(()),
            };
        }
        Output::Beside => log.with_file_name(name),
        Output::File(path) => path.clone(),
        Output::Folder(folder) => {
            fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
            folder.join(name)
        }
    };
    // Never over the log itself, nor over the file of another log of the same name
    if same_file(&path, log) {
        return Err("its file would be written over it: write it to another --output".into());
    }
    if !written.insert(path.clone()) {
        return Err(format!(
            "{} is already written, from another log",
            path.display()
        ));
    }
    fs::write(&path, content).map_err(|error| format!("{}: {error}", path.display()))?;
    println!("{}", path.display());
    Ok(())
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}
