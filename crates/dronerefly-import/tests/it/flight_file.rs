//! The flights of real logs, written in flight files and read back.

use std::fs;

use dronerefly_import::{open, sha256, ImportError, NoKeychains, Opened, Source};
use dronerefly_model::FlightLog;

use crate::fixtures::{fixtures, import};

/// What differs in a flight once written and read back, if anything
pub fn difference(flight: &FlightLog) -> Option<String> {
    let again =
        match dronerefly_parquet::write(flight).and_then(|file| dronerefly_parquet::read(&file)) {
            Ok(again) => again,
            Err(error) => return Some(error.to_string()),
        };
    // Debug tells the missing values from each other's, which are equal to none
    let series = |flight: &FlightLog| format!("{:?}", flight.series);
    let same = [
        ("metadata", again.meta == flight.meta),
        ("start", again.timeline.start == flight.timeline.start),
        ("times", again.timeline.t == flight.timeline.t),
        ("gaps", again.timeline.gaps == flight.timeline.gaps),
        ("series", series(&again) == series(flight)),
        ("computed channels", again.computed == flight.computed),
        ("states", again.states == flight.states),
        ("events", again.events == flight.events),
        ("traffic", again.traffic == flight.traffic),
        ("phases", again.phases == flight.phases),
        ("summary", again.summary == flight.summary),
    ];
    let other: Vec<_> = same
        .iter()
        .filter(|(_, same)| !same)
        .map(|(what, _)| *what)
        .collect();
    (!other.is_empty()).then(|| format!("other {}", other.join(", ")))
}

#[test]
fn a_flight_file_keeps_the_whole_flight() {
    for name in ["v4", "v8_mavicpro", "v11_spark", "v14_mini4pro"] {
        assert_eq!(difference(&import(name)), None, "{name}");
    }
}

/// Opens a file as the app does, without a key
fn opened(name: &str, bytes: Vec<u8>) -> Result<FlightLog, ImportError> {
    let name = name.to_owned();
    match pollster::block_on(open(&Source { name, bytes }, None, &NoKeychains))? {
        Opened::Flight { log, .. } => Ok(*log),
        Opened::Waiting(error) => panic!("{error}"),
    }
}

#[test]
fn a_flight_file_opens_like_its_log_and_keeps_its_hash() {
    let bytes = fs::read(fixtures().join("v11_spark.txt")).unwrap();
    let hash = sha256(&bytes);
    let log = opened("log.txt", bytes).unwrap();
    assert_eq!(log.meta.source.sha256, Some(hash));

    let file = dronerefly_parquet::write(&log).unwrap();
    // Whatever its name
    for name in ["flight.refly", "flight.parquet", "flight.txt"] {
        let again = opened(name, file.clone()).unwrap();
        assert_eq!(again.meta, log.meta);
        assert_eq!(again.summary, log.summary);
    }
}

#[test]
fn the_flight_of_an_encrypted_log_needs_no_key() {
    let file = dronerefly_parquet::write(&import("v14_mini4pro")).unwrap();
    assert!(opened("flight.refly", file).is_ok());
}

#[test]
fn the_hash_is_that_of_other_tools() {
    assert_eq!(
        sha256(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
