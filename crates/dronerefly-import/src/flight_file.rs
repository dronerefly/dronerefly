//! Our own flight files (`.refly`), which hold a flight whole: no keychains to ask for, and the
//! metadata of the log it was first read from, with the importer that read it.

use dronerefly_model::FlightLog;
use dronerefly_parquet::FileError;

use crate::{Confidence, ImportContext, ImportError, Importer, Needs};

pub struct FlightFileImporter;

impl Importer for FlightFileImporter {
    fn id(&self) -> &'static str {
        "refly"
    }

    fn format(&self) -> &'static str {
        "DroneRefly flight file"
    }

    /// Any Parquet file: only its footer, at its end, tells whether it is a flight
    fn sniff(&self, _name: &str, head: &[u8]) -> Confidence {
        match head.starts_with(b"PAR1") {
            true => Confidence::Sure,
            false => Confidence::No,
        }
    }

    fn needs(&self, _bytes: &[u8]) -> Result<Needs, ImportError> {
        Ok(Needs::Nothing)
    }

    fn import(&self, bytes: &[u8], _ctx: &ImportContext) -> Result<FlightLog, ImportError> {
        dronerefly_parquet::read(bytes).map_err(|error| match error {
            FileError::NotAFlight => ImportError::UnknownFormat,
            error => ImportError::Parse(error.to_string()),
        })
    }
}
