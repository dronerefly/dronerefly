//! The flight file, `.refly`: one flight of the model, in a plain Parquet file that any tool opens.
//!
//! A row per record of a stream, the rows of a stream together: the column `stream` names it, `t`
//! is its time, and a column per channel, named by the channel's id, has its value on the rows of
//! its stream and none elsewhere. A state is written once per change, its new value's label; the
//! records of the events and the air traffic are structs, a field per field. What is said once (the
//! metadata, what each column is, the summary) is JSON in the footer, under the keys
//! `dronerefly.*`. The site documents it, in
//! `website/src/content/docs/format/file.mdx`.
//!
//! What the model computes is written for other tools, marked `computed` or `derived`, and left out
//! when the file is read: the model works it out again.

mod footer;
#[cfg(feature = "read")]
mod read;
#[cfg(all(test, feature = "read", feature = "write"))]
mod reference;
#[cfg(all(test, feature = "read", feature = "write"))]
mod tests;
#[cfg(feature = "write")]
mod write;

#[cfg(feature = "read")]
pub use read::{read, read_header, Header};
#[cfg(feature = "write")]
pub use write::write;

/// The extension of a flight file
pub const EXTENSION: &str = "refly";

/// The version of the format written here, major and minor: what is added raises the minor, and a
/// file of a higher major isn't read
pub const VERSION: (u16, u16) = (1, 0);

/// Why a flight file can't be written or read
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FileError {
    #[error("not a flight file")]
    NotAFlight,
    #[error(
        "this flight file is of version {}.{}, newer than {}.{}: update the app to open it",
        found.0, found.1, supported.0, supported.1
    )]
    TooRecent {
        found: (u16, u16),
        supported: (u16, u16),
    },
    #[error("this flight file is too large")]
    TooLarge,
    #[error("a flight without records can't be written")]
    NoRecords,
    /// With the name of its compression
    #[error(
        "this flight file is compressed with {0}, which isn't read: write it with gzip or Snappy"
    )]
    Compression(String),
    #[error("invalid flight file: {0}")]
    Invalid(String),
    #[error("the flight file can't be written: {0}")]
    Write(String),
}

/// The example of the README compiles
#[cfg(all(doctest, feature = "read", feature = "write"))]
#[doc = include_str!("../README.md")]
struct Readme;
