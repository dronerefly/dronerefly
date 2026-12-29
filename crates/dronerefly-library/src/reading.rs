//! What is read of a log, the same for every library that reads them itself.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use dronerefly_flight_log::{
    find_local_time, needs_local_time, sha256, ErrorCode, Flight, Keychains, Log, TimeZones,
};
use dronerefly_import::{BoxFuture, KeychainProvider, NoKeychains};
use dronerefly_model::{LogMeta, Summary};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{track, AircraftRef, BatteryRef, FlightRow, FlightState, Form, LibraryError};

/// What reading a log needs beside it
#[derive(Clone)]
pub struct Readers {
    /// Asked for the keychains of an encrypted log that comes without
    pub keychains: Arc<dyn KeychainProvider>,
    pub time_zones: Zones,
}

/// The map of the time zones, for the local time of the flights
#[derive(Clone, Copy, Default)]
pub enum Zones {
    /// Only the few logs that tell their local time have one
    #[default]
    None,
    Here(&'static TimeZones),
    /// Had when a log first needs it: none when it can't be
    Later(fn() -> BoxFuture<'static, Option<&'static TimeZones>>),
}

impl Zones {
    async fn get(self) -> Option<&'static TimeZones> {
        match self {
            Zones::None => None,
            Zones::Here(zones) => Some(zones),
            Zones::Later(ask) => ask().await,
        }
    }
}

impl Default for Readers {
    /// Nothing is fetched: encrypted logs wait
    fn default() -> Self {
        Readers {
            keychains: Arc::new(NoKeychains),
            time_zones: Zones::None,
        }
    }
}

/// What is kept of a flight to show its panel
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Detail {
    pub meta: LogMeta,
    pub summary: Summary,
}

/// What was read of a file
pub struct Reading {
    pub form: Form,
    pub state: FlightState,
    pub error: Option<String>,
    /// Those that opened it
    pub keychains: Option<Keychains>,
    pub detail: Detail,
    /// An encoded polyline
    pub track: Option<String>,
}

impl Reading {
    /// Reads a file. One that waits for keychains, or that can't be read, is a reading too: only
    /// a format that isn't known is an error.
    pub async fn of(
        name: &str,
        bytes: Vec<u8>,
        keychains: Option<Keychains>,
        readers: &Readers,
    ) -> Result<Reading, LibraryError> {
        let form = form_of(&bytes);
        let without = |state, error: String| Reading {
            form,
            state,
            error: Some(error),
            keychains: None,
            detail: Detail::default(),
            track: None,
        };
        let failed = |error: dronerefly_flight_log::Error| match error.code {
            ErrorCode::UnknownFormat => Err(LibraryError::UnknownFormat),
            ErrorCode::KeychainsNeeded => Ok(without(FlightState::Waiting, error.message)),
            _ => Ok(without(FlightState::Failed, error.message)),
        };
        let broken = || {
            let error = format!("{name} can't be read: its data is damaged.");
            Ok(without(FlightState::Failed, error))
        };

        let opened = catch_unwind(AssertUnwindSafe(|| {
            let log = Log::new(name, bytes)?;
            let requests = log.requests()?;
            Ok((log, requests))
        }));
        let (log, requests) = match opened {
            Ok(Ok(opened)) => opened,
            Ok(Err(error)) => return failed(error),
            Err(_) => return broken(),
        };
        let keychains = match keychains {
            _ if requests.is_empty() => None,
            Some(kept) => Some(kept),
            None => match readers.keychains.fetch(&requests).await {
                Ok(fetched) => Some(fetched),
                Err(error) => {
                    let error = dronerefly_flight_log::Error::from(error);
                    return Ok(without(FlightState::Waiting, error.message));
                }
            },
        };
        let read = catch_unwind(AssertUnwindSafe(|| {
            let flight = log.import(keychains.clone())?;
            Ok((small_track(&flight), flight))
        }));
        let (track, mut flight) = match read {
            Ok(Ok(read)) => read,
            Ok(Err(error)) => return failed(error),
            Err(_) => return broken(),
        };
        if needs_local_time(&flight) {
            if let Some(zones) = readers.time_zones.get().await {
                find_local_time(&mut flight, zones);
            }
        }
        Ok(Reading {
            form,
            state: FlightState::Ready,
            error: None,
            keychains,
            track,
            detail: Detail {
                meta: flight.meta,
                summary: flight.summary,
            },
        })
    }

    /// What is told of a flight that was already read of a file, its local time found
    pub fn of_flight(form: Form, flight: &Flight, keychains: Option<Keychains>) -> Reading {
        Reading {
            form,
            state: FlightState::Ready,
            error: None,
            keychains,
            track: small_track(flight),
            detail: Detail {
                meta: flight.meta.clone(),
                summary: flight.summary.clone(),
            },
        }
    }

    pub fn is_ready(&self) -> bool {
        self.state == FlightState::Ready
    }

    /// What the row of a flight tells of its log
    pub fn row(&self) -> FlightRow {
        let (meta, summary) = (&self.detail.meta, &self.detail.summary);
        let ready = self.is_ready();
        // Not known, rather than none, of a log that couldn't be read
        let count = |count: u32| ready.then_some(count);
        let number = |value: Option<f64>| value.filter(|value| value.is_finite());
        let start = summary.start.map(|start| start.as_millisecond());
        let farthest = summary
            .max_distance_to_home
            .or(summary.max_distance_to_takeoff);
        FlightRow {
            state: self.state,
            error: self.error.clone(),
            // To the millisecond, as all the dates of a library
            start: start.and_then(|start| Timestamp::from_millisecond(start).ok()),
            utc_offset: meta.utc_offset,
            duration: ready.then_some(summary.duration),
            air_time: number(summary.air_time),
            distance: number(summary.distance_traveled),
            max_distance: number(farthest),
            max_height: number(summary.max_height),
            max_speed: number(summary.max_horizontal_speed),
            photos: count(summary.photos),
            videos: count(summary.videos),
            warnings: count(summary.warnings),
            takeoff: summary.takeoff_position,
            track: self.track.clone(),
            place: meta.address.clone(),
            aircraft: AircraftRef {
                model: meta.aircraft.model.clone(),
                serial: meta.aircraft.serial.clone(),
            },
            batteries: (meta.batteries.iter())
                .map(|battery| BatteryRef {
                    serial: battery.serial.clone(),
                    cycles: battery.cycle_count,
                })
                .collect(),
            ..FlightRow::default()
        }
    }
}

/// A flight file starts as any Parquet file, and no log does
pub fn form_of(bytes: &[u8]) -> Form {
    match bytes.starts_with(b"PAR1") {
        true => Form::Refly,
        false => Form::Log,
    }
}

fn small_track(flight: &Flight) -> Option<String> {
    let track = flight.track().into_iter();
    let points = track::simplify(track.map(|point| [point.latitude, point.longitude]));
    (!points.is_empty()).then(|| track::encode(&points))
}

/// The hashes of a file
pub struct Hashes {
    /// Of its bytes
    pub file: String,
    /// Of the log it is, or was made from
    pub log: Option<String>,
}

impl Hashes {
    pub fn of(bytes: &[u8]) -> Hashes {
        let file = sha256(bytes);
        let log = match form_of(bytes) {
            Form::Log => Some(file.clone()),
            // Written by who knows what: only a hash is taken for one
            Form::Refly => dronerefly_flight_log::read_header(bytes)
                .ok()
                .and_then(|header| header.meta.source.sha256)
                .filter(|hash| {
                    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
                    hash.len() == 64 && hash.bytes().all(hex)
                }),
        };
        Hashes { file, log }
    }

    /// Those of a file already read, without hashing again a log that was as it was read
    pub fn of_read(bytes: &[u8], reading: &Reading) -> Hashes {
        match (&reading.form, &reading.detail.meta.source.sha256) {
            (Form::Log, Some(hash)) => Hashes {
                file: hash.clone(),
                log: Some(hash.clone()),
            },
            _ => Hashes::of(bytes),
        }
    }

    /// The id of the flight
    pub fn id(&self) -> &str {
        self.log.as_deref().unwrap_or(&self.file)
    }
}
