use std::fs;
use std::path::PathBuf;

use pollster::block_on;

use super::*;
use crate::model::OptionsError;

mod frames;

pub(crate) fn fixture(name: &str) -> Vec<u8> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    fs::read(folder.join(name)).unwrap()
}

fn named(name: &str) -> OpenOptions<'static> {
    OpenOptions {
        name: Some(name.to_owned()),
        ..OpenOptions::default()
    }
}

pub(crate) fn spark() -> Flight {
    open(fixture("v11_spark.txt"), OpenOptions::default()).unwrap()
}

#[test]
fn a_flight_file_opens_like_its_log_and_keeps_its_hash() {
    let bytes = fixture("v11_spark.txt");
    let hash = sha256(&bytes);
    let flight = spark();
    assert_eq!(flight.meta.source.sha256, Some(hash));
    let file = flight.export(Format::Refly).unwrap();
    // Whatever its name
    for name in ["flight.refly", "flight.parquet", "flight.txt"] {
        let again = open(file.clone(), named(name)).unwrap();
        assert_eq!(again.meta, flight.meta);
        assert_eq!(again.summary, flight.summary);
    }
}

/// The keychains of the encrypted fixture, as the DJI API gives them
struct Fixture;

impl KeychainProvider for Fixture {
    fn fetch<'a>(
        &'a self,
        requests: &'a [KeychainsRequest],
    ) -> BoxFuture<'a, Result<Keychains, KeychainError>> {
        Box::pin(async move {
            assert!(!requests.is_empty());
            let keychains = fixture("v14_mini4pro.keychains.json");
            Ok(serde_json::from_slice(&keychains).unwrap())
        })
    }
}

#[test]
fn an_encrypted_log_opens_with_its_keychains_only() {
    let log = || fixture("v14_mini4pro.txt");
    let error = open(log(), OpenOptions::default()).unwrap_err();
    assert_eq!(error.code, ErrorCode::KeychainsNeeded);
    let error = block_on(open_with(log(), OpenOptions::default(), &NoKeychains)).unwrap_err();
    assert_eq!(error.code, ErrorCode::KeychainsNeeded);
    let flight = block_on(open_with(log(), OpenOptions::default(), &Fixture)).unwrap();
    assert_eq!(flight.meta.aircraft.model.as_deref(), Some("Mini 4 Pro"));
    // With those kept
    let kept = fixture("v14_mini4pro.keychains.json");
    let options = OpenOptions {
        keychains: Some(serde_json::from_slice(&kept).unwrap()),
        ..OpenOptions::default()
    };
    assert_eq!(open(log(), options).unwrap().summary, flight.summary);
    // And its flight file without them
    let file = flight.export(Format::Refly).unwrap();
    assert!(open(file, OpenOptions::default()).is_ok());

    let step_by_step = Log::new("log.txt", fixture("v14_mini4pro.txt")).unwrap();
    assert!(!step_by_step.requests().unwrap().is_empty());
    let error = step_by_step.import(None).unwrap_err();
    assert_eq!(error.code, ErrorCode::KeychainsNeeded);
}

#[test]
fn each_kind_of_wrong_file_has_its_code_and_words() {
    let error = |name: &str, bytes: &[u8]| Log::new(name, bytes.to_vec()).err().unwrap();
    let unknown = error("notes.md", b"# Notes");
    assert_eq!(unknown.code, ErrorCode::UnknownFormat);
    assert!(unknown.message.contains("notes.md") && unknown.message.contains(".refly"));
    assert_eq!(error("x", b"PAR1 and nothing").code, ErrorCode::Damaged);
    let newer = FileError::TooRecent {
        found: (2, 0),
        supported: (1, 0),
    };
    assert_eq!(Error::from(newer).code, ErrorCode::UnsupportedVersion);
    let refused = Error::from(KeychainError::Api("refused".into()));
    assert_eq!(refused.code, ErrorCode::KeychainsFailed);
    assert!(refused.message.contains("refused"));
}

#[test]
fn a_flight_exports_to_each_format() {
    let flight = spark();
    for format in Format::ALL {
        assert!(!flight.export(format).unwrap().is_empty());
    }
    let part = Export {
        rows: Rows::Rate(1.0),
        from: Some(5.0),
        to: Some(9.0),
        channels: Some(vec![Channel::Latitude]),
        ..Export::new(Format::Csv)
    };
    let csv = String::from_utf8(flight.export(part).unwrap()).unwrap();
    assert_eq!(csv.lines().count(), 6);
}

#[cfg(feature = "time-zones-bundled")]
#[test]
fn the_local_time_is_found_from_the_takeoff() {
    let bytes = fixture("v11_mavic2enterprise.txt");
    let log = Log::new("log.txt", bytes.clone()).unwrap();
    let mut step_by_step = log.import(None).unwrap();
    assert!(needs_local_time(&step_by_step));
    find_local_time(&mut step_by_step, TimeZones::bundled());
    assert_eq!(step_by_step.meta.utc_offset, Some(-7 * 3600));
    let flight = open(bytes, OpenOptions::default()).unwrap();
    assert_eq!(flight.meta, step_by_step.meta);
}

#[test]
fn a_format_given_is_not_guessed() {
    let given = |format| OpenOptions {
        format: Some(format),
        ..OpenOptions::default()
    };
    let bytes = fixture("v11_spark.txt");
    let flight = open(bytes.clone(), given(LogFormat::Dji)).unwrap();
    assert_eq!(flight.meta.aircraft.model.as_deref(), Some("Spark"));
    // Of another format: told, not guessed again
    let wrong = open(bytes.clone(), given(LogFormat::Px4)).unwrap_err();
    assert_eq!(wrong.code, ErrorCode::Damaged);
    let refly = open(bytes, given(LogFormat::Refly)).unwrap_err();
    assert_eq!(refly.code, ErrorCode::UnknownFormat);
}

#[test]
fn the_id_of_a_log_is_that_of_its_flight_files() {
    let log = fixture("v11_spark.txt");
    let id = log_id(&log);
    assert_eq!(id, sha256(&log));
    let flight = spark();
    assert_eq!(flight.meta.source.sha256.as_ref(), Some(&id));
    let shared = Export {
        compact: true,
        serials: false,
        images: false,
        ..Export::new(Format::Refly)
    };
    assert_eq!(log_id(&flight.export(shared).unwrap()), id);
    // An encrypted log needs no keychains, nor a file to be a flight
    let encrypted = fixture("v14_mini4pro.txt");
    assert_eq!(log_id(&encrypted), sha256(&encrypted));
    assert_eq!(log_id(b"PAR1 and nothing"), sha256(b"PAR1 and nothing"));
    // A flight file that doesn't tell its log has its own, as once open
    let mut untold = flight;
    untold.meta.source.sha256 = None;
    let untold = untold.export(Format::Refly).unwrap();
    let opened = open(untold.clone(), OpenOptions::default()).unwrap();
    assert_eq!(opened.meta.source.sha256, Some(log_id(&untold)));
}

#[test]
fn the_keys_are_in_camel_case() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");
    let bytes = std::fs::read(format!("{folder}/v11_spark.txt")).unwrap();
    let flight = crate::Log::new("spark.txt", bytes)
        .unwrap()
        .import(None)
        .unwrap();
    let meta = json::meta(&flight.meta);
    assert_eq!(meta["aircraft"]["model"], "Spark");
    assert_eq!(meta["id"].as_str().map(str::len), Some(64));
    assert!(meta["batteries"][0].get("cellCount").is_some());
    assert!(meta.get("source").is_none() && meta.get("utcOffset").is_some());
    let summary = json::summary(&flight.summary);
    assert!(summary["takeoffPosition"][0].is_number());
    assert!(summary["maxHorizontalSpeed"].is_number());
    let analysis = json::analysis(&flight.analysis());
    assert!(analysis["flightModes"][0]["time"].is_number());
    assert!(analysis["batteries"][0].get("cellImbalance").is_some());
}

#[test]
fn the_channels_and_the_events_are_listed() {
    let flight = spark();
    let channels = json::channels(&flight);
    let channels = channels.as_array().unwrap();
    let of = |id: &str| channels.iter().find(|channel| channel["id"] == id).unwrap();
    assert_eq!(of("height_above_takeoff")["unit"], "m");
    assert_eq!(of("flight_mode")["kind"], "state");
    assert!(of("flight_mode")["unit"].is_null());
    let events = json::events(&flight);
    let events = events.as_array().unwrap();
    assert!(events.iter().any(|event| event["kind"] == "takeoff"));
    let mut messages = events.iter().filter_map(|event| event["message"].as_str());
    assert!(messages.all(|message| !message.contains("{}")));
}
