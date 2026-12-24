//! What every host of the viewer does with logs, done once: a log of any format becomes a flight
//! of the model, with the hash of its file and its local time, and a flight becomes a file of
//! another format. The app, the package `@dronerefly/convert` and a server share it.
//!
//! [`Log`] runs at once, step by step, for a caller that fetches the keychains itself, as
//! JavaScript does; [`open`] does the whole of it with a [`KeychainProvider`]. The local time asks
//! for a map of the time zones ([`TimeZones`]), which a page downloads only when a flight needs it
//! ([`needs_local_time`]).

use std::fmt;

pub mod json;

use dronerefly_import::{importer_for, ImportContext, ImportError, Importer, Needs};
use dronerefly_model::FlightLog;
use dronerefly_parquet::FileError;

pub use dronerefly_export::{Export, Format};
pub use dronerefly_import::dji::{Keychains, KeychainsRequest};
pub use dronerefly_import::time_zone::{find_local_time, needs_local_time, TimeZones};
#[cfg(feature = "dji-api")]
pub use dronerefly_import::DjiApi;
pub use dronerefly_import::{sha256, KeychainError, KeychainProvider, NoKeychains, Source};

/// Why a log couldn't be converted, as a stable code
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
        }
    }
}

/// Why a log couldn't be converted: its code, and what to tell people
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
                           Betaflight or INAV with a GPS (.bbl, .bfl), or a flight file (.refly)";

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
        // Its footer tells a flight file newer than this version from a damaged one
        if head.starts_with(b"PAR1") {
            dronerefly_parquet::read_header(&bytes)?;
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

/// The flight of a log, its keychains fetched by `keychains` when it is encrypted. Its local time
/// is found apart: see [`find_local_time`].
pub async fn open(source: &Source, keychains: &dyn KeychainProvider) -> Result<FlightLog, Error> {
    let log = Log::new(&source.name, source.bytes.clone())?;
    let requests = log.requests()?;
    let keychains = match requests.is_empty() {
        true => None,
        false => Some(keychains.fetch(&requests).await?),
    };
    log.import(keychains)
}

/// A flight as a file of another format
pub fn export(export: &Export, flight: &FlightLog) -> Result<Vec<u8>, Error> {
    export.content(flight).map_err(|error| {
        let message = format!("The export failed: {error}.");
        Error::new(ErrorCode::ExportFailed, message)
    })
}

/// A flight file as a file of another format
pub fn export_file(file: &[u8], to: &Export) -> Result<Vec<u8>, Error> {
    export(to, &dronerefly_parquet::read(file)?)
}

#[cfg(test)]
mod tests;
