//! `dronerefly info`: what a flight holds, for people, or in JSON as `@dronerefly/flight-log` gives it.

use clap::Args;
use dronerefly_flight_log::json;
use dronerefly_model::{Flight, LogMeta};
use serde_json::Value;

use crate::{open, report, Logs};

#[derive(Args)]
pub(crate) struct InfoArgs {
    #[command(flatten)]
    logs: Logs,

    /// A line of JSON a log: its `file`, `meta` and `summary`
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(args: &InfoArgs) -> bool {
    let mut ok = true;
    for (i, path) in args.logs.paths.iter().enumerate() {
        match open::flight(path, &args.logs) {
            Ok(flight) if args.json => {
                let fields = [
                    ("file", Value::from(path.display().to_string())),
                    ("meta", json::meta(&flight.meta)),
                    ("summary", json::summary(&flight.summary)),
                ];
                let fields = fields
                    .into_iter()
                    .map(|(name, value)| (name.to_owned(), value));
                println!("{}", Value::Object(fields.collect()));
            }
            Ok(flight) => {
                if i > 0 {
                    println!();
                }
                println!("{}", path.display());
                for (label, value) in lines(&flight) {
                    println!("  {label:<10}{value}");
                }
            }
            Err(error) => {
                report(path, &error);
                ok = false;
            }
        }
    }
    ok
}

/// The lines of a flight, those it has
fn lines(flight: &Flight) -> Vec<(&'static str, String)> {
    let meta = &flight.meta;
    let summary = &flight.summary;
    let mut lines = Vec::new();
    let mut line = |label, value: Option<String>| {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            lines.push((label, value));
        }
    };

    line("Aircraft", aircraft(meta));
    let source = &meta.source;
    let version = source
        .format_version
        .as_deref()
        .map(|version| format!(" {version}"));
    let read = format!(
        "{}{}, by {}",
        source.format_label(),
        version.unwrap_or_default(),
        source.importer
    );
    line("Format", Some(read));
    let start = summary.start.map(|start| {
        let at = meta.local_time(start).strftime("%Y-%m-%d %H:%M:%S");
        format!("{at} {}", meta.zone())
    });
    line("Start", start);
    let air = summary
        .air_time
        .map(|air| format!(", {} in the air", clock(air)));
    line(
        "Duration",
        Some(format!(
            "{}{}",
            clock(summary.duration),
            air.unwrap_or_default()
        )),
    );
    line("Place", meta.address.clone());
    let farthest = summary
        .max_distance_to_home
        .or(summary.max_distance_to_takeoff);
    line(
        "Distance",
        join([
            summary
                .distance_traveled
                .map(|d| format!("{} traveled", meters(d))),
            farthest.map(|d| format!("{} away at most", meters(d))),
        ]),
    );
    line(
        "Height",
        summary
            .max_height
            .map(|h| format!("{h:.1} m above takeoff at most")),
    );
    line(
        "Speed",
        join([
            summary
                .max_horizontal_speed
                .map(|v| format!("{v:.1} m/s at most")),
            summary.max_ascent_speed.map(|v| format!("{v:.1} m/s up")),
            summary
                .max_descent_speed
                .map(|v| format!("{v:.1} m/s down")),
        ]),
    );
    line(
        "Battery",
        join([
            summary
                .charge_used
                .map(|charge| format!("{charge:.0} % used")),
            summary
                .lowest_cell_voltage
                .map(|v| format!("lowest cell {v:.2} V")),
        ]),
    );
    line(
        "Media",
        join([
            count(summary.photos, "photo", "photos"),
            count(summary.videos, "video", "videos"),
            count(
                flight.media().len() as u32,
                "image in the log",
                "images in the log",
            ),
        ]),
    );
    line(
        "Warnings",
        (summary.warnings > 0).then(|| summary.warnings.to_string()),
    );
    line(
        "Values",
        source
            .rounded
            .then(|| "rounded to the precision of the sensors".to_owned()),
    );
    line("Id", source.sha256.clone());
    lines
}

/// Its maker and model, else its shape, its name, its serial number
fn aircraft(meta: &LogMeta) -> Option<String> {
    let aircraft = &meta.aircraft;
    let model = join([aircraft.manufacturer.clone(), aircraft.model.clone()]);
    let model = model.map(|model| model.replace(", ", " "));
    let model = model.or_else(|| Some(aircraft.airframe?.name().to_owned()));
    let name = aircraft
        .name
        .as_ref()
        .filter(|name| Some(*name) != model.as_ref());
    let serial = aircraft
        .serial
        .as_ref()
        .map(|serial| format!("serial {serial}"));
    join([model, name.map(|name| format!("\"{name}\"")), serial])
}

fn join<const N: usize>(parts: [Option<String>; N]) -> Option<String> {
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn count(n: u32, one: &str, many: &str) -> Option<String> {
    match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    }
}

/// 4:05, or 1:02:05
fn clock(seconds: f64) -> String {
    let s = seconds.round() as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

fn meters(m: f64) -> String {
    if m < 1000.0 {
        format!("{m:.0} m")
    } else {
        format!("{:.2} km", m / 1000.0)
    }
}
