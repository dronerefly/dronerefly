use std::fs::{self, File};
use std::io::{self as std_io, ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use dronerefly_import::BoxFuture;
use dronerefly_library::{FileInfo, Folder, LibraryError};

use crate::Result;

/// Where files are written until they are whole, on the same disk as their place
const PARTIAL: &str = "logs/.partial";

/// The logs of a library, in its folder
#[derive(Debug, Clone)]
pub struct DiskFolder {
    root: PathBuf,
}

impl DiskFolder {
    pub fn new(root: PathBuf) -> Self {
        DiskFolder { root }
    }

    /// Where a file is on the disk. A path that would go out of the folder is refused: the
    /// database may come from anyone.
    pub fn path(&self, path: &str) -> Result<PathBuf> {
        let inside = |part| matches!(part, Component::Normal(_));
        let plain = !path.contains(['\\', ':']) && Path::new(path).components().all(inside);
        match plain && !path.is_empty() {
            true => Ok(self.root.join(path)),
            false => Err(LibraryError::Damaged(format!("{path} isn't a path of it"))),
        }
    }

    /// Erases the files a stop left half written. Nobody may be writing.
    pub(crate) fn remove_partial(&self) -> Result<()> {
        let partial = self.root.join(PARTIAL);
        match fs::remove_dir_all(&partial) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(io(error, &partial)),
            _ => Ok(()),
        }
    }

    fn list_files(&self, start: &str) -> Result<Vec<FileInfo>> {
        let mut files = Vec::new();
        let mut folders = vec![String::new()];
        while let Some(folder) = folders.pop() {
            let at = self.root.join(&folder);
            let fail = |error| io(error, &at);
            let entries = match fs::read_dir(&at) {
                Err(error) if error.kind() == ErrorKind::NotFound && self.is_there() => continue,
                entries => entries.map_err(fail)?,
            };
            for entry in entries {
                let entry = entry.map_err(fail)?;
                let name = entry.file_name();
                // One that we can't name isn't one that we wrote
                let Some(name) = name.to_str().filter(|name| !of_the_system(name)) else {
                    continue;
                };
                let path = format!("{folder}{name}");
                if entry.file_type().map_err(fail)?.is_dir() {
                    let folder = format!("{path}/");
                    if folder.starts_with(start) || start.starts_with(&folder) {
                        folders.push(folder);
                    }
                } else if path.starts_with(start) {
                    let size = entry.metadata().map_err(fail)?.len();
                    files.push(FileInfo { path, size });
                }
            }
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    fn read_file(&self, path: &str) -> Result<Vec<u8>> {
        let at = self.path(path)?;
        fs::read(&at).map_err(|error| match error.kind() {
            // A disk that was taken away isn't a log that is missing
            ErrorKind::NotFound if self.is_there() => LibraryError::NotFound(path.to_owned()),
            _ => io(error, &at),
        })
    }

    fn write_file(&self, path: &str, bytes: &[u8]) -> Result<()> {
        static NUMBER: AtomicU64 = AtomicU64::new(0);

        let to = self.path(path)?;
        if !self.is_there() {
            return Err(unavailable(&self.root));
        }
        let partial = self.root.join(PARTIAL);
        make_folder(&partial)?;
        if let Some(folder) = to.parent() {
            make_folder(folder)?;
        }
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let from = partial.join(number.to_string());
        let written = File::create(&from).and_then(|mut file| {
            file.write_all(bytes)?;
            sync(&file)?;
            // Closed first, as Windows asks
            drop(file);
            fs::rename(&from, &to)
        });
        if let Err(error) = written {
            let _ = fs::remove_file(&from);
            return Err(io(error, &to));
        }
        sync_folder(&to);
        Ok(())
    }

    fn remove_file(&self, path: &str) -> Result<()> {
        let at = self.path(path)?;
        match fs::remove_file(&at) {
            Err(error) if error.kind() == ErrorKind::NotFound && self.is_there() => Ok(()),
            Err(error) => Err(io(error, &at)),
            Ok(()) => {
                sync_folder(&at);
                Ok(())
            }
        }
    }

    /// Whether the library is, or is being recovered
    fn is_there(&self) -> bool {
        let databases = [crate::DATABASE, crate::PARTIAL];
        databases.iter().any(|name| self.root.join(name).exists())
    }
}

impl Folder for DiskFolder {
    fn list<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<Vec<FileInfo>>> {
        Box::pin(async { self.list_files(path) })
    }

    fn read<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<Vec<u8>>> {
        Box::pin(async { self.read_file(path) })
    }

    fn write<'a>(&'a self, path: &'a str, bytes: &'a [u8]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { self.write_file(path, bytes) })
    }

    fn remove<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { self.remove_file(path) })
    }
}

/// Files that systems put in any folder, and ours that aren't whole
fn of_the_system(name: &str) -> bool {
    name.starts_with('.') || ["desktop.ini", "thumbs.db"].contains(&&*name.to_lowercase())
}

/// Makes a folder and those above it, each kept by the one that holds it
fn make_folder(folder: &Path) -> Result<()> {
    if folder.is_dir() {
        return Ok(());
    }
    if let Some(parent) = folder.parent() {
        make_folder(parent)?;
    }
    match fs::create_dir(folder) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(io(error, folder)),
        _ => {
            sync_folder(folder);
            Ok(())
        }
    }
}

/// Waits for a file to be on the disk itself
pub(crate) fn sync(file: &File) -> std_io::Result<()> {
    match file.sync_all() {
        // On macOS it asks the disk to empty its cache, which those of a network can't do
        #[cfg(unix)]
        Err(error) if error.kind() != ErrorKind::StorageFull => {
            rustix::fs::fsync(file).map_err(|_| error)
        }
        done => done,
    }
}

/// Waits for the name of a file to be on the disk, where the system can: what couldn't is no
/// reason to say that the file wasn't written
pub(crate) fn sync_folder(file: &Path) {
    #[cfg(unix)]
    if let Some(folder) = file.parent().and_then(|folder| File::open(folder).ok()) {
        let _ = sync(&folder);
    }
    #[cfg(not(unix))]
    let _ = file;
}

fn unavailable(path: &Path) -> LibraryError {
    LibraryError::Unavailable(format!("{} isn't there", path.display()))
}

/// What the disk says, for the app
pub(crate) fn io(error: std_io::Error, path: &Path) -> LibraryError {
    match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => LibraryError::Full,
        ErrorKind::NotFound => unavailable(path),
        _ => LibraryError::Unavailable(format!("{}: {error}", path.display())),
    }
}
