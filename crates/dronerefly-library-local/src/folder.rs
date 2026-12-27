use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use dronerefly_import::{BoxFuture, Shared};

use dronerefly_library::LibraryError;

/// Where the logs of a library are: a disk, or S3 storage on our server. The database isn't in it.
/// Paths are separated by `/`.
pub trait Folder: Shared {
    /// The files whose path starts with this one, those of the folders inside it too
    fn list<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<Vec<FileInfo>, LibraryError>>;
    /// [`LibraryError::NotFound`] for a file that isn't there, and for that alone
    fn read<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<Vec<u8>, LibraryError>>;
    /// Whole or not at all, in place of the file already there
    fn write<'a>(
        &'a self,
        path: &'a str,
        bytes: &'a [u8],
    ) -> BoxFuture<'a, Result<(), LibraryError>>;
    /// A file that isn't there is no error
    fn remove<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), LibraryError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    pub path: String,
    /// Bytes
    pub size: u64,
}

/// A folder that lasts as long as the program. Its clones are the same folder.
#[derive(Debug, Clone, Default)]
pub struct MemoryFolder(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

impl MemoryFolder {
    fn files(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Vec<u8>>> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl Folder for MemoryFolder {
    fn list<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<Vec<FileInfo>, LibraryError>> {
        let files = self.files();
        let files = files.iter().filter(|(at, _)| at.starts_with(path));
        let files = files.map(|(at, bytes)| FileInfo {
            path: at.clone(),
            size: bytes.len() as u64,
        });
        let files = Ok(files.collect());
        Box::pin(async { files })
    }

    fn read<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<Vec<u8>, LibraryError>> {
        let bytes = self.files().get(path).cloned();
        let bytes = bytes.ok_or_else(|| LibraryError::NotFound(path.to_owned()));
        Box::pin(async { bytes })
    }

    fn write<'a>(
        &'a self,
        path: &'a str,
        bytes: &'a [u8],
    ) -> BoxFuture<'a, Result<(), LibraryError>> {
        self.files().insert(path.to_owned(), bytes.to_owned());
        Box::pin(async { Ok(()) })
    }

    fn remove<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), LibraryError>> {
        self.files().remove(path);
        Box::pin(async { Ok(()) })
    }
}
