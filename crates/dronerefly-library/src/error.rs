/// Why a library didn't do what it was asked
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LibraryError {
    /// The library isn't there: disk not connected, no network. May work later.
    #[error("this library can't be reached: {0}")]
    Unavailable(String),
    #[error("sign in again to open this library")]
    SignedOut,
    /// A change this user may not make
    #[error("you can't change this")]
    Forbidden,
    /// The library isn't this user's any more
    #[error("you no longer have access to this library")]
    NoAccess,
    /// With the id of the flight, or the path of the file
    #[error("{0} isn't in this library")]
    NotFound(String),
    /// With the notes as they are now
    #[error("the notes were changed since")]
    Conflict { notes: String },
    #[error("the format of this file isn't known")]
    UnknownFormat,
    #[error("this file is too large")]
    TooLarge {
        /// Bytes
        limit: Option<u64>,
    },
    /// Not before these seconds
    #[error("this library is busy: try again in {0} s")]
    Wait(u64),
    #[error("there is no room left")]
    Full,
    /// By who asked for it
    #[error("it was stopped")]
    Stopped,
    #[error("this library can't do that")]
    Unsupported,
    /// With the name of the other computer
    #[error("this library is open on {0}")]
    InUse(String),
    #[error("this library was made by a newer version: update the app to open it")]
    Newer,
    /// The database doesn't open: a backup is to be offered
    #[error("the database of this library is damaged: {0}")]
    Damaged(String),
    #[error("{0}")]
    Other(String),
}
