use std::fs;
use std::path::PathBuf;

use dronerefly_import::BoxFuture;
use pollster::block_on;

use super::*;

fn fixture(name: &str) -> Vec<u8> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    fs::read(folder.join(name)).unwrap()
}

fn source(name: &str, bytes: Vec<u8>) -> Source {
    let name = name.to_owned();
    Source { name, bytes }
}

fn spark() -> FlightLog {
    block_on(open(
        &source("log.txt", fixture("v11_spark.txt")),
        &NoKeychains,
    ))
    .unwrap()
}

#[test]
fn a_flight_file_opens_like_its_log_and_keeps_its_hash() {
    let bytes = fixture("v11_spark.txt");
    let hash = sha256(&bytes);
    let flight = spark();
    assert_eq!(flight.meta.source.sha256, Some(hash));
    let file = export(&Export::new(Format::Refly), &flight).unwrap();
    // Whatever its name
    for name in ["flight.refly", "flight.parquet", "flight.txt"] {
        let again = block_on(open(&source(name, file.clone()), &NoKeychains)).unwrap();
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
    let log = source("log.txt", fixture("v14_mini4pro.txt"));
    let error = block_on(open(&log, &NoKeychains)).unwrap_err();
    assert_eq!(error.code, ErrorCode::KeychainsNeeded);
    let flight = block_on(open(&log, &Fixture)).unwrap();
    assert_eq!(flight.meta.aircraft.model.as_deref(), Some("Mini 4 Pro"));
    // And its flight file without them
    let file = export(&Export::new(Format::Refly), &flight).unwrap();
    assert!(block_on(open(&source("flight.refly", file), &NoKeychains)).is_ok());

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
fn a_flight_file_exports_to_another_format() {
    let file = export(&Export::new(Format::Refly), &spark()).unwrap();
    let gpx = export_file(&file, &Export::new(Format::Gpx)).unwrap();
    assert!(String::from_utf8(gpx).unwrap().contains("<trkpt"));
    let error = export_file(b"not a flight", &Export::new(Format::Gpx)).unwrap_err();
    assert_eq!(error.code, ErrorCode::UnknownFormat);
}

#[cfg(feature = "time-zones-bundled")]
#[test]
fn the_local_time_is_found_from_the_takeoff() {
    let log = source("log.txt", fixture("v11_mavic2enterprise.txt"));
    let mut flight = block_on(open(&log, &NoKeychains)).unwrap();
    assert!(needs_local_time(&flight));
    find_local_time(&mut flight, TimeZones::bundled());
    assert_eq!(flight.meta.utc_offset, Some(-7 * 3600));
    assert!(!needs_local_time(&flight));
}
