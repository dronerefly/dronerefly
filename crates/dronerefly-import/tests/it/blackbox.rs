//! Blackbox logs out of the repository, in a folder `BLACKBOX_LOGS_DIR` names: they belong to the
//! people who flew them. Checks relations every flight must keep, that those without a GPS are
//! refused for it, and writes what each tells to `flights.json` in that folder.
//!
//! ```sh
//! BLACKBOX_LOGS_DIR=… cargo test -p dronerefly-import --release -- --ignored --nocapture blackbox
//! ```

use std::env;
use std::fs;
use std::path::Path;
use std::time::Instant;

use dronerefly_import::blackbox::BlackboxImporter;
use dronerefly_import::{Confidence, ImportContext, Importer};
use dronerefly_model::{Angle, Channel, FlightLog};
use serde_json::json;

#[test]
#[ignore = "needs Blackbox logs"]
fn blackbox() {
    let folder = env::var_os("BLACKBOX_LOGS_DIR").expect("BLACKBOX_LOGS_DIR");
    let mut names: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();

    let mut flights = Vec::new();
    let mut failures = Vec::new();
    for name in names {
        let bytes = fs::read(Path::new(&folder).join(&name)).unwrap();
        if BlackboxImporter.sniff(&name, &bytes[..bytes.len().min(4096)]) != Confidence::Sure {
            continue;
        }
        let started = Instant::now();
        let log = match BlackboxImporter.import(&bytes, &ImportContext::default()) {
            Ok(log) => log,
            Err(error) => {
                let error = error.to_string();
                failures.push(format!("{name}: {error}"));
                flights.push(json!({ "name": name, "refused": error }));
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
        // Worked out from the accelerometer, which a helicopter's controller may not log: its
        // gyro then
        check(
            log.has(Channel::Attitude(Angle::Roll)) || log.has(Channel::Rate(Angle::Roll)),
            "no attitude nor gyro",
        );
        check(log.has(Channel::MotorsOn), "no arming");
        check(log.meta.aircraft.firmware.is_some(), "no firmware");
        let again = FlightLog::try_new(log.data()).unwrap();
        check(
            again.summary == log.summary,
            "other summary when built again",
        );
        flights.push(json!({
            "name": name,
            "megabytes": bytes.len() as f64 / 1e6,
            "seconds_to_import": seconds,
            "frames": log.main_timeline().map_or(0, |t| t.len()),
            "date": log.date_time(0.0),
            "model": log.meta.aircraft.model,
            "firmware": log.meta.aircraft.firmware,
            "summary": s,
            "channels": log.channels().map(|c| c.id()).collect::<Vec<_>>(),
        }));
    }
    fs::write(
        Path::new(&folder).join("flights.json"),
        serde_json::to_vec_pretty(&flights).unwrap(),
    )
    .unwrap();
    for flight in &flights {
        match flight.get("refused") {
            Some(why) => println!("{}: refused, {why}", flight["name"]),
            None => println!(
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
            ),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
