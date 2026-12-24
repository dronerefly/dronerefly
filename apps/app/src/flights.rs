//! Flights in and out of the app: the import of a log, whatever its format, with the local time of
//! its flight, and the exports. The viewer only knows flights.

use std::sync::Arc;

use dronerefly_flight_log::{
    find_local_time, needs_local_time, ErrorCode, Export, Format, KeychainProvider, OpenOptions,
    Source, TimeZones,
};
use dronerefly_model::FlightLog;
use dronerefly_session::Channels;

/// What opening a log gave
pub enum Opened {
    Flight(Arc<FlightLog>),
    /// It is encrypted, and its keys couldn't be had: why, or none without a key to ask them with
    Waiting(Option<String>),
}

/// Why a log didn't open
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failed {
    /// The file of this name is of none of the formats the app opens
    UnknownFormat(String),
    /// Anything else, in words for people
    Other(String),
}

/// Imports a log, off the UI thread, with its local time
pub async fn open(source: &Source, keychains: &dyn KeychainProvider) -> Result<Opened, Failed> {
    let options = OpenOptions {
        name: Some(source.name.clone()),
        ..OpenOptions::default()
    };
    match dronerefly_flight_log::open_with(source.bytes.clone(), options, keychains).await {
        Ok(flight) => {
            let mut flight = flight.into_log();
            if needs_local_time(&flight) {
                if let Some(zones) = time_zones().await {
                    find_local_time(&mut flight, zones);
                }
            }
            Ok(Opened::Flight(flight.into()))
        }
        Err(error) => match error.code {
            ErrorCode::KeychainsNeeded => Ok(Opened::Waiting(None)),
            ErrorCode::KeychainsFailed => Ok(Opened::Waiting(Some(error.message))),
            ErrorCode::UnknownFormat => Err(Failed::UnknownFormat(source.name.clone())),
            _ => Err(Failed::Other(error.message)),
        },
    }
}

/// The content of an export, off the UI thread: a long flight's CSV takes a while. The ground's
/// channels are in the CSV with the flight's, once its tiles came.
pub fn export(
    export: &Export,
    flight: &FlightLog,
    ground: Option<&FlightLog>,
) -> Result<Vec<u8>, String> {
    let merged = ground
        .filter(|_| export.format == Format::Csv)
        .map(|ground| {
            Channels {
                flight,
                ground: Some(ground),
            }
            .merged()
        });
    dronerefly_flight_log::export(export, merged.as_ref().unwrap_or(flight)).map_err(|e| e.message)
}

/// The map of the time zones, in the app
#[cfg(not(target_arch = "wasm32"))]
async fn time_zones() -> Option<&'static TimeZones> {
    Some(TimeZones::bundled())
}

/// The map of the time zones, a file beside the app fetched for the first flight that needs it.
/// Without it, the dates stay in UTC, and the next flight asks again.
#[cfg(target_arch = "wasm32")]
async fn time_zones() -> Option<&'static TimeZones> {
    use std::sync::OnceLock;
    use std::time::Duration;

    static ZONES: OnceLock<TimeZones> = OnceLock::new();
    if ZONES.get().is_none() {
        // The flight waits for it: not for long
        let request =
            ehttp::Request::get("timezones.tzb").with_timeout(Some(Duration::from_secs(10)));
        let response = ehttp::fetch_async(request).await.ok()?;
        if !response.ok {
            return None;
        }
        let _ = ZONES.set(TimeZones::from_bytes(response.bytes).ok()?);
    }
    ZONES.get()
}

/// Native only: the import is awaited with pollster
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use dronerefly_flight_log::NoKeychains;
    use dronerefly_model::{Channel, Derived, FlightData, Series, Stream};
    use pollster::block_on;

    use super::*;

    fn fixture(name: &str) -> Source {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name);
        block_on(crate::platform::files::read(path)).unwrap()
    }

    fn spark() -> Arc<FlightLog> {
        match block_on(open(&fixture("v11_spark.txt"), &NoKeychains)).unwrap() {
            Opened::Flight(flight) => flight,
            Opened::Waiting(_) => panic!("this log isn't encrypted"),
        }
    }

    #[test]
    fn a_log_opens_with_its_local_time_which_its_flight_file_keeps() {
        let flight = spark();
        assert!(flight.meta.utc_offset.is_some());
        let bytes = export(&Export::new(Format::Refly), &flight, None).unwrap();
        let name = "flight.refly".to_owned();
        match block_on(open(&Source { name, bytes }, &NoKeychains)).unwrap() {
            Opened::Flight(again) => assert_eq!(again.meta, flight.meta),
            Opened::Waiting(_) => panic!("a flight file needs no key"),
        }
    }

    #[test]
    fn an_encrypted_log_waits_for_a_key() {
        let opened = block_on(open(&fixture("v14_mini4pro.txt"), &NoKeychains));
        assert!(matches!(opened, Ok(Opened::Waiting(None))));
    }

    #[test]
    fn a_file_of_no_known_format_is_told_by_its_name() {
        let notes = Source {
            name: "notes.md".to_owned(),
            bytes: b"# Notes".to_vec(),
        };
        let error = block_on(open(&notes, &NoKeychains)).err().unwrap();
        assert_eq!(error, Failed::UnknownFormat("notes.md".to_owned()));
    }

    #[test]
    fn the_grounds_channels_are_in_the_csv() {
        let flight = spark();
        let above = Channel::Derived(Derived::HeightAboveGround);
        // On the flight's positions, as the ground is made
        let t = flight.timeline(Channel::Latitude).unwrap().t.clone();
        let heights = Series::F32(vec![12.0; t.len()]);
        let mut data = FlightData::default();
        data.streams.push(Stream::sampled(
            "ground",
            t,
            [(above, heights)].into_iter().collect(),
        ));
        let ground = FlightLog::new(data);
        let columns = |asked: &Export, ground| -> Vec<String> {
            let csv = String::from_utf8(export(asked, &flight, ground).unwrap()).unwrap();
            let header = csv.lines().next().unwrap();
            header.split(',').map(str::to_owned).collect()
        };
        let column = format!("{}_m", above.id());
        let mut csv = Export::new(Format::Csv);
        assert!(!columns(&csv, None).contains(&column));
        assert!(columns(&csv, Some(&ground)).contains(&column));
        csv.channels = Some(vec![Channel::HeightAboveTakeoff, above]);
        assert_eq!(columns(&csv, Some(&ground)).last(), Some(&column));
    }
}
