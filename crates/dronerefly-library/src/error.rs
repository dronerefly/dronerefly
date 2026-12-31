/// Why a library didn't do what it was asked
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LibraryError {
    /// The library isn't there: disk not connected, no network. May work later.
    #[error("couldn't reach this library: {0}")]
    Unavailable(String),
    #[error("sign in again to open this library")]
    SignedOut,
    /// A change this user may not make
    #[error("you don't have permission to do this")]
    Forbidden,
    /// The library isn't this user's any more
    #[error("you no longer have access to this library")]
    NoAccess,
    /// With the id of the flight, or the path of the file
    #[error("{0} isn't in this library")]
    NotFound(String),
    /// With the notes as they are now
    #[error("the notes were changed by someone else")]
    Conflict { notes: String },
    #[error("this file format isn't supported")]
    UnknownFormat,
    #[error("this file is too large")]
    TooLarge {
        /// Bytes
        limit: Option<u64>,
    },
    /// Not before these seconds
    #[error("this library is busy: try again in {0} s")]
    Wait(u64),
    #[error("there is no space left")]
    Full,
    /// By who asked for it
    #[error("the task was stopped")]
    Stopped,
    #[error("this library doesn't support this action")]
    Unsupported,
    /// With the name of the other computer
    #[error("this library is open on {0}")]
    InUse(String),
    #[error("this library requires a newer version of the app")]
    Newer,
    /// The database doesn't open: a backup is to be offered
    #[error("the database of this library is damaged: {0}")]
    Damaged(String),
    #[error("{0}")]
    Other(String),
}
