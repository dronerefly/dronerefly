//! Importers of flight logs into the flight model: one per format, each behind a feature.
//!
//! Importers do no network and hold no secret: what a file needs from outside, such as the
//! keychains of a DJI log of version 13 or later, is asked with [`Importer::needs`] and given back
//! in the [`ImportContext`]. The crate `dronerefly-flight-log` does the whole of it for one file.

use dronerefly_model::FlightLog;

#[cfg(feature = "airdata")]
pub mod airdata;
#[cfg(feature = "ardupilot")]
pub mod ardupilot;
#[cfg(feature = "autel")]
pub mod autel;
#[cfg(feature = "blackbox")]
pub mod blackbox;
#[cfg(feature = "dji")]
pub mod dji;
#[cfg(feature = "dronedeploy")]
pub mod dronedeploy;
#[cfg(feature = "flight-file")]
pub mod flight_file;
#[cfg(feature = "gutma")]
pub mod gutma;
#[cfg(feature = "dji")]
pub mod keychains;
#[cfg(feature = "litchi")]
pub mod litchi;
#[cfg(feature = "parrot")]
pub mod parrot;
#[cfg(feature = "px4")]
pub mod px4;
#[cfg(any(feature = "autel", feature = "dronedeploy"))]
mod sticks;
#[cfg(feature = "airdata")]
mod table;
#[cfg(feature = "time-zones")]
pub mod time_zone;
#[cfg(any(feature = "ardupilot", feature = "blackbox", feature = "px4"))]
mod tracks;

#[cfg(feature = "dji-api")]
pub use keychains::DjiApi;
#[cfg(feature = "dji")]
pub use keychains::{BoxFuture, KeychainError, KeychainProvider, NoKeychains, Shared};

/// A file to import
#[derive(Clone)]
pub struct Source {
    /// File name: it helps to recognize the format
    pub name: String,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Source")
            .field("name", &self.name)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// Name and version of the importers: a flight is imported again when it changes
pub const IMPORTER: &str = concat!("dronerefly-import ", env!("CARGO_PKG_VERSION"));

/// How sure an importer is that a file is its format
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    No,
    Maybe,
    Sure,
}

/// What an import needs from outside the file
#[derive(Debug)]
#[non_exhaustive]
pub enum Needs {
    Nothing,
    /// The keychains of an encrypted DJI log, to fetch from the DJI API with these requests, in
    /// order: the next one is tried when the API rejects the department of the previous one
    #[cfg(feature = "dji")]
    Keychains(Vec<dji::KeychainsRequest>),
}

/// What some formats need to be imported
#[derive(Debug, Clone, Default)]
pub struct ImportContext {
    /// Keychains of an encrypted DJI log
    #[cfg(feature = "dji")]
    pub keychains: Option<dji::Keychains>,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ImportError {
    #[error("unknown format")]
    UnknownFormat,
    #[error("the keychains of this log are needed to read it")]
    NeedsKeychains,
    #[error("{0}")]
    Parse(String),
}

pub trait Importer: Send + Sync {
    /// Name of the format in code, to ask for it: never changed
    fn id(&self) -> &'static str;
    /// Name of the format, as shown to people
    fn format(&self) -> &'static str;
    /// How sure the importer is that the file is its format, from its name and first bytes
    fn sniff(&self, name: &str, head: &[u8]) -> Confidence;
    /// What the import needs from outside the file
    fn needs(&self, bytes: &[u8]) -> Result<Needs, ImportError>;
    fn import(&self, bytes: &[u8], ctx: &ImportContext) -> Result<FlightLog, ImportError>;
}

/// The importers of the enabled features
pub fn importers() -> Vec<&'static dyn Importer> {
    vec![
        #[cfg(feature = "dji")]
        &dji::DjiImporter,
        #[cfg(feature = "airdata")]
        &airdata::AirdataImporter,
        #[cfg(feature = "litchi")]
        &litchi::LitchiImporter,
        #[cfg(feature = "dronedeploy")]
        &dronedeploy::DroneDeployImporter,
        #[cfg(feature = "parrot")]
        &parrot::ParrotImporter,
        #[cfg(feature = "autel")]
        &autel::AutelImporter,
        #[cfg(feature = "gutma")]
        &gutma::GutmaImporter,
        #[cfg(feature = "ardupilot")]
        &ardupilot::ArduPilotImporter,
        #[cfg(feature = "px4")]
        &px4::Px4Importer,
        #[cfg(feature = "blackbox")]
        &blackbox::BlackboxImporter,
        #[cfg(feature = "flight-file")]
        &flight_file::FlightFileImporter,
    ]
}

/// The importer most sure to read a file, if any
pub fn importer_for(name: &str, head: &[u8]) -> Option<&'static dyn Importer> {
    importers()
        .into_iter()
        .map(|importer| (importer.sniff(name, head), importer))
        .filter(|(confidence, _)| *confidence > Confidence::No)
        .max_by_key(|(confidence, _)| *confidence)
        .map(|(_, importer)| importer)
}

/// The importer of a format, by its id
pub fn importer_of(id: &str) -> Option<&'static dyn Importer> {
    importers().into_iter().find(|importer| importer.id() == id)
}

/// SHA-256 of a file, in hexadecimal: what tells a log from any other, see
/// [`dronerefly_model::Source::sha256`]
pub fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest;

    let hash = sha2::Sha256::digest(bytes);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The example of the README compiles
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
