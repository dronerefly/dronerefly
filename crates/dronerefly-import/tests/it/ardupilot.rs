//! The logs of autopilots out of the repository, in a folder `ARDUPILOT_LOGS_DIR` or
//! `PX4_LOGS_DIR` names: they belong to the people who flew them. Checks relations every flight
//! must keep, and writes what each tells to `flights.json` in that folder.
//!
//! ```sh
//! ARDUPILOT_LOGS_DIR=… cargo test -p dronerefly-import --release -- --ignored --nocapture ardupilot
//! PX4_LOGS_DIR=… cargo test -p dronerefly-import --release -- --ignored --nocapture px4_logs
//! ```

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::time::Instant;

use dronerefly_import::ardupilot::ArduPilotImporter;
use dronerefly_import::px4::Px4Importer;
use dronerefly_import::{ImportContext, Importer};
use dronerefly_model::{Channel, FlightLog};
use serde_json::json;

#[test]
#[ignore = "needs ArduPilot logs"]
fn ardupilot() {
    check("ARDUPILOT_LOGS_DIR", &[".bin", ".log"], &ArduPilotImporter);
}

#[test]
#[ignore = "needs PX4 logs"]
fn px4_logs() {
    check("PX4_LOGS_DIR", &[".ulg"], &Px4Importer);
}

fn check(folder: &str, extensions: &[&str], importer: &dyn Importer) {
    let folder = env::var_os(folder).expect(folder);
    let mut names: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| {
            let name = name.to_lowercase();
            extensions.iter().any(|extension| name.ends_with(extension))
        })
        .collect();
    names.sort();

    let mut flights = Vec::new();
    let mut failures = Vec::new();
    for name in names {
        let bytes = fs::read(std::path::Path::new(&folder).join(&name)).unwrap();
        let started = Instant::now();
        let log = match importer.import(&bytes, &ImportContext::default()) {
            Ok(log) => log,
            Err(error) => {
                failures.push(format!("{name}: {error}"));
                continue;
            }
        };
        let seconds = started.elapsed().as_secs_f64();
        let s = &log.summary;
        let mut check = |ok: bool, what: &str| {
            if !ok {
                failures.push(format!("{name}: {what}"));
            }
        };
        check(s.duration > 0.0, "no duration");
        check(log.has(Channel::FlightMode), "no flight mode");
        check(log.meta.aircraft.firmware.is_some(), "no firmware");
        check(
            s.charge_used.is_none_or(|c| (-100.0..=100.0).contains(&c)),
            "charge used out of range",
        );
        let again = FlightLog::try_new(log.data()).unwrap();
        check(
            again.summary == log.summary,
            "other summary when built again",
        );

        let modes: Vec<_> = log
            .states(Channel::FlightMode)
            .map(|states| {
                let changes = states.t.iter().zip(&states.changes);
                let label = |value: u16| states.values[value as usize].label.clone();
                changes
                    .map(|(t, value)| format!("{t:.1} {}", label(*value)))
                    .collect()
            })
            .unwrap_or_default();
        let messages: Vec<_> = log
            .events()
            .iter()
            .map(|e| {
                format!(
                    "{:.1} {:?} {:?} {}",
                    e.t,
                    e.kind,
                    e.severity,
                    e.message.as_deref().unwrap_or_default()
                )
            })
            .collect();
        let kinds = log.events().iter().fold(BTreeMap::new(), |mut counts, e| {
            *counts.entry(format!("{:?}", e.kind)).or_insert(0) += 1;
            counts
        });
        flights.push(json!({
            "name": name,
            "megabytes": bytes.len() as f64 / 1e6,
            "seconds_to_import": seconds,
            "frames": log.main_timeline().map_or(0, |t| t.len()),
            "model": log.meta.aircraft.model,
            "firmware": log.meta.aircraft.firmware,
            "summary": s,
            "channels": log.channels().map(|c| c.id()).collect::<Vec<_>>(),
            "modes": modes,
            "events": kinds,
            "messages": messages,
        }));
    }
    fs::write(
        std::path::Path::new(&folder).join("flights.json"),
        serde_json::to_vec_pretty(&flights).unwrap(),
    )
    .unwrap();
    for flight in &flights {
        println!(
            "{}: {:.1} MB in {:.2} s, {} frames, {} / {}, takeoffs {}, max height {}, distance {}",
            flight["name"],
            flight["megabytes"].as_f64().unwrap(),
            flight["seconds_to_import"].as_f64().unwrap(),
            flight["frames"],
            flight["model"],
            flight["firmware"],
            flight["summary"]["takeoffs"],
            flight["summary"]["max_height"],
            flight["summary"]["distance_traveled"],
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
