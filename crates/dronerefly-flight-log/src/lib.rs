//! The flight logs of any drone, read into one model: the format is found, or given, and the flight
//! gives its values at any rate and files of other formats. `@dronerefly/flight-log` is the same in
//! JavaScript, made of this crate, which the app and the CLI use too.
//!
//! ```
//! use dronerefly_flight_log::{open, Channel, Export, Format, FramesOptions, OpenOptions};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/v11_spark.txt");
//! let flight = open(std::fs::read(path)?, OpenOptions::default())?;
//! println!("{:?}, {:?} m", flight.meta.aircraft.model, flight.summary.max_height);
//!
//! // A row a second
//! let frames = flight.frames(&FramesOptions {
//!     rate: Some(1.0),
//!     channels: Some(vec![Channel::HeightAboveTakeoff, Channel::FlightMode]),
//!     ..FramesOptions::default()
//! })?;
//! for frame in frames.iter() {
//!     let height = frame.number(Channel::HeightAboveTakeoff);
//!     println!("{} s: {height:?} m, {:?}", frame.t(), frame.state(Channel::FlightMode));
//! }
//!
//! let gpx = flight.export(Format::Gpx)?;
//! let small = flight.export(Export { compact: true, ..Export::new(Format::Refly) })?;
//! # assert!(frames.len() > 100 && !gpx.is_empty() && !small.is_empty());
//! # Ok(())
//! # }
//! ```
//!
//! An encrypted DJI log needs its keychains: [`open_with`] asks a [`KeychainProvider`] for them, as
//! `DjiApi` with the feature `dji-api`. [`Log`] does it step by step, for a caller that fetches
//! them itself, as JavaScript does.
//!
//! The local time of a flight, which few logs tell, is found with a map of the time zones
//! ([`TimeZones`]): in the program with the feature `time-zones-bundled`, else given.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

mod frames;
mod log_format;

use dronerefly_format::FileError;
use dronerefly_import::{importer_for, importer_of, ImportContext, ImportError, Importer, Needs};

pub use dronerefly_format::{read_header, Header};
pub use dronerefly_model as model;
pub use dronerefly_model::analysis::Analysis;
pub use dronerefly_model::json;
pub use dronerefly_model::{
    Channel, ChannelInfo, ChannelKind, Event, EventKind, FlightLog, LogMeta, Severity, Summary,
};
pub use frames::{Column, Frame, Frames, FramesOptions, Series, SeriesOptions, SeriesSet};
pub use log_format::LogFormat;

pub use dronerefly_export::{Export, ExportError, Format};
pub use dronerefly_import::dji::{Keychains, KeychainsRequest};
pub use dronerefly_import::time_zone::{find_local_time, needs_local_time, TimeZones};
#[cfg(feature = "dji-api")]
pub use dronerefly_import::DjiApi;
pub use dronerefly_import::{
    sha256, BoxFuture, KeychainError, KeychainProvider, NoKeychains, Source,
};
pub use dronerefly_model::table::Rows;

/// Why a log couldn't be read or written, as a stable code
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorCode {
    UnknownFormat,
    Damaged,
    /// A flight file newer than what is read here
    UnsupportedVersion,
    /// An encrypted log, and no keychains to read it with
    KeychainsNeeded,
    /// An encrypted log, whose keychains couldn't be had
    KeychainsFailed,
    ExportFailed,
    /// A rate, a stream or a channel that can't be asked for
    InvalidOptions,
}

impl ErrorCode {
    /// In snake case, for JavaScript and JSON: never renamed
    pub fn id(self) -> &'static str {
        match self {
            ErrorCode::UnknownFormat => "unknown_format",
            ErrorCode::Damaged => "damaged",
            ErrorCode::UnsupportedVersion => "unsupported_version",
            ErrorCode::KeychainsNeeded => "keychains_needed",
            ErrorCode::KeychainsFailed => "keychains_failed",
            ErrorCode::ExportFailed => "export_failed",
            ErrorCode::InvalidOptions => "invalid_options",
        }
    }
}

/// Why a log couldn't be read or written: its code, and what to tell people
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub code: ErrorCode,
    pub message: String,
}

impl Error {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Error {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<FileError> for Error {
    fn from(error: FileError) -> Self {
        let code = match error {
            FileError::NotAFlight => ErrorCode::UnknownFormat,
            FileError::TooRecent { .. } => ErrorCode::UnsupportedVersion,
            _ => ErrorCode::Damaged,
        };
        Error::new(code, format!("{error}."))
    }
}

impl From<KeychainError> for Error {
    fn from(error: KeychainError) -> Self {
        match error {
            KeychainError::NoKey => Error::new(
                ErrorCode::KeychainsNeeded,
                "This log is encrypted, and its keys must be fetched from DJI.",
            ),
            KeychainError::Api(error) => Error::new(
                ErrorCode::KeychainsFailed,
                format!("The keys of this log could not be fetched from DJI: {error}."),
            ),
        }
    }
}

/// The formats a log may be in, for people
pub const FORMATS: &str = "a DJI flight record (.txt), a flight from Litchi or Airdata (.csv), a \
                           DroneDeploy log (.log), a flight from Parrot (.pud, .json, .gutma), an \
                           Autel log (autel_*), an ArduPilot log (.bin, .log), a PX4 log (.ulg), a Blackbox log of \
                           Betaflight or INAV (.bbl, .bfl, .txt), or a flight file (.refly)";

/// A log, and the importer of its format
pub struct Log {
    name: String,
    bytes: Vec<u8>,
    importer: &'static dyn Importer,
}

impl Log {
    /// Finds the format of a file, from its name and its first bytes
    pub fn new(name: &str, bytes: Vec<u8>) -> Result<Self, Error> {
        let head = &bytes[..bytes.len().min(4096)];
        let Some(importer) = importer_for(name, head) else {
            let message = format!("The format of {name} isn't known: open {FORMATS}.");
            return Err(Error::new(ErrorCode::UnknownFormat, message));
        };
        Self::of(name, bytes, importer)
    }

    /// A file of a format the caller knows: nothing is guessed
    pub fn with_format(name: &str, bytes: Vec<u8>, format: LogFormat) -> Result<Self, Error> {
        let Some(importer) = importer_of(format.id()) else {
            let message = format!("The format {} isn't read by this build.", format.id());
            return Err(Error::new(ErrorCode::UnknownFormat, message));
        };
        Self::of(name, bytes, importer)
    }

    fn of(name: &str, bytes: Vec<u8>, importer: &'static dyn Importer) -> Result<Self, Error> {
        // Its footer tells a flight file newer than this version from a damaged one
        if importer.id() == "refly" {
            dronerefly_format::read_header(&bytes)?;
        }
        Ok(Log {
            name: name.to_owned(),
            bytes,
            importer,
        })
    }

    /// What to ask the DJI API for, in order until it accepts one: its keychains for an encrypted
    /// log, nothing for the others
    pub fn requests(&self) -> Result<Vec<KeychainsRequest>, Error> {
        match self.importer.needs(&self.bytes) {
            Ok(Needs::Keychains(requests)) => Ok(requests),
            Ok(_) => Ok(Vec::new()),
            Err(error) => Err(self.error(error)),
        }
    }

    /// The flight of the log, with the hash of its file, or that of the log a flight file was made
    /// from. Its local time is found apart: see [`find_local_time`].
    pub fn import(&self, keychains: Option<Keychains>) -> Result<FlightLog, Error> {
        let ctx = ImportContext { keychains };
        let mut flight = self
            .importer
            .import(&self.bytes, &ctx)
            .map_err(|error| self.error(error))?;
        let hash = &mut flight.meta.source.sha256;
        hash.get_or_insert_with(|| sha256(&self.bytes));
        Ok(flight)
    }

    fn error(&self, error: ImportError) -> Error {
        let name = &self.name;
        match error {
            ImportError::UnknownFormat => Error::new(
                ErrorCode::UnknownFormat,
                format!("The format of {name} isn't known: open {FORMATS}."),
            ),
            ImportError::NeedsKeychains => KeychainError::NoKey.into(),
            error => Error::new(
                ErrorCode::Damaged,
                format!("{name} can't be read: {error}."),
            ),
        }
    }
}

/// How to open a log
#[derive(Debug, Clone, Default)]
pub struct OpenOptions<'a> {
    /// The format of the log, when it is known: found from the file with none
    pub format: Option<LogFormat>,
    /// The file's name: it helps to find the format, and is in the messages of errors
    pub name: Option<String>,
    /// The keychains of an encrypted DJI log, when they were kept
    pub keychains: Option<Keychains>,
    /// The map of the time zones, for the local time of the flight: with none, the one in the
    /// program with the feature `time-zones-bundled`, else that time stays unknown
    pub time_zones: Option<&'a TimeZones>,
}

impl OpenOptions<'_> {
    fn log(&self, bytes: Vec<u8>) -> Result<Log, Error> {
        let name = self.name.as_deref().unwrap_or("this file");
        match self.format {
            Some(format) => Log::with_format(name, bytes, format),
            None => Log::new(name, bytes),
        }
    }

    fn flight(&self, log: &Log, keychains: Option<Keychains>) -> Result<Flight, Error> {
        let mut flight = log.import(keychains)?;
        #[cfg(feature = "time-zones-bundled")]
        let zones = Some(self.time_zones.unwrap_or_else(|| TimeZones::bundled()));
        #[cfg(not(feature = "time-zones-bundled"))]
        let zones = self.time_zones;
        if let Some(zones) = zones {
            find_local_time(&mut flight, zones);
        }
        Ok(Flight(flight))
    }
}

/// The flight of a log of any format known, a flight file among them. An encrypted DJI log needs
/// its keychains in the options: see [`open_with`] to fetch them
pub fn open(bytes: Vec<u8>, options: OpenOptions) -> Result<Flight, Error> {
    let log = options.log(bytes)?;
    let keychains = options.keychains.clone();
    if keychains.is_none() && !log.requests()?.is_empty() {
        return Err(KeychainError::NoKey.into());
    }
    options.flight(&log, keychains)
}

/// As [`open`], with the keychains of an encrypted log fetched by `keychains` when the options
/// don't have them
pub async fn open_with(
    bytes: Vec<u8>,
    options: OpenOptions<'_>,
    keychains: &dyn KeychainProvider,
) -> Result<Flight, Error> {
    let log = options.log(bytes)?;
    let requests = log.requests()?;
    let keychains = match &options.keychains {
        Some(kept) => Some(kept.clone()),
        None if requests.is_empty() => None,
        None => Some(keychains.fetch(&requests).await?),
    };
    options.flight(&log, keychains)
}

/// The id of a log, without reading its flight: the SHA-256 of its file, or for a flight file that of
/// the log it was made from. It is the `meta.source.sha256` that [`open`] gives, which tells whether
/// a flight file comes from a log
pub fn log_id(bytes: &[u8]) -> String {
    let made_from = read_header(bytes).ok();
    let made_from = made_from.and_then(|header| header.meta.source.sha256);
    made_from.unwrap_or_else(|| sha256(bytes))
}

/// A flight read: all of [`FlightLog`], as its `meta`, its `summary`, its channels and its events,
/// and its values in rows, in series and in files
#[derive(Debug, Clone)]
pub struct Flight(FlightLog);

impl Flight {
    /// A channel by its id, as in a flight file: one of the flight, its own ones included, or one
    /// of the format it doesn't have
    pub fn channel(&self, id: &str) -> Option<Channel> {
        let own = self.channels().find(|channel| channel.id() == id);
        own.or_else(|| Channel::from_id(id))
    }

    /// A row per step of time with the value of each channel then, or the records of a stream
    pub fn frames(&self, options: &FramesOptions) -> Result<Frames, Error> {
        frames::frames(self, options)
    }

    /// The times and the values of a channel of numbers, for a chart
    pub fn series(&self, channel: Channel, options: &SeriesOptions) -> Result<Series, Error> {
        frames::series(self, channel, options)
    }

    /// Several channels of numbers at the same times, for the curves of one chart. Without a rate,
    /// those of the log when one stream recorded them all, else 10 a second. `points` keeps the
    /// lowest and the highest value of each channel
    pub fn series_of(
        &self,
        channels: &[Channel],
        options: &SeriesOptions,
    ) -> Result<SeriesSet, Error> {
        frames::series_of(self, channels, options)
    }

    /// The bytes of a file of the flight: of a [`Format`], or as an [`Export`] tells
    pub fn export(&self, to: impl Into<Export>) -> Result<Vec<u8>, Error> {
        export(&to.into(), self)
    }

    /// Finds its local time once open, for a caller that loads the map only for a flight that needs
    /// it: see [`needs_local_time`]
    pub fn find_local_time(&mut self, zones: &TimeZones) {
        find_local_time(&mut self.0, zones);
    }

    pub fn into_log(self) -> FlightLog {
        self.0
    }
}

impl From<Flight> for FlightLog {
    fn from(flight: Flight) -> Self {
        flight.0
    }
}

/// For the views, which share it: `viewer.open(flight)`
impl From<Flight> for Arc<FlightLog> {
    fn from(flight: Flight) -> Self {
        Arc::new(flight.0)
    }
}

impl From<FlightLog> for Flight {
    fn from(flight: FlightLog) -> Self {
        Flight(flight)
    }
}

impl Deref for Flight {
    type Target = FlightLog;

    fn deref(&self) -> &FlightLog {
        &self.0
    }
}

/// A flight as a file of another format
pub fn export(export: &Export, flight: &FlightLog) -> Result<Vec<u8>, Error> {
    export.content(flight).map_err(|error| {
        let message = format!("The export failed: {error}.");
        Error::new(ErrorCode::ExportFailed, message)
    })
}

#[cfg(test)]
mod tests;

/// The examples of the README compile
#[cfg(all(doctest, feature = "dji-api"))]
#[doc = include_str!("../README.md")]
struct Readme;
