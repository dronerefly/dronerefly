//! Libraries of flights on a disk. One is a folder:
//!
//! ```text
//! My flights/
//! ├─ library.db     names, tags, notes, equipment, and all that is shown of the flights
//! ├─ backups/       library.db, one a day, the last 7
//! ├─ flights/       flight files made from the logs, to open them faster: made again if erased
//! └─ logs/          the original files, by year
//! ```
//!
//! [`StoredLibrary`] is the database, over any [`Folder`] for the logs: a server may keep them
//! elsewhere.
//!
//! It is the app's: flights come in and go out through it, and one program has it open at a time.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dronerefly_library::{LibraryError, Readers};
use rusqlite::{Connection, ErrorCode, OpenFlags};

mod backing_up;
mod backups;
mod disk;
mod folder;
mod recover;
mod stored;
#[cfg(test)]
mod tests;
mod transfer;

pub use backing_up::{back_up, BackedUp};
use backups::Backups;
pub use disk::DiskFolder;
use disk::{io, sync_folder};
pub use folder::{FileInfo, Folder, MemoryFolder};
pub use recover::{recover, Recovered};
pub use stored::{
    copy_database, Actor, Check, FilesHeld, FlightPath, Progress, StoredFile, StoredLibrary,
};
pub use transfer::{delete_library, move_library, save_copy, Copied};

type Result<T, E = LibraryError> = std::result::Result<T, E>;

/// The database, in the folder of a library
const DATABASE: &str = "library.db";

/// What SQLite may leave beside a database while it is open
const BESIDE: [&str; 3] = ["-journal", "-wal", "-shm"];

/// A database being made, in the folder of its library: what a stop leaves of it is erased at the
/// next opening
const PARTIAL: &str = ".library.db.partial";

/// How a library is opened
#[derive(Clone)]
pub struct Opening {
    /// The name of this computer, shown on another one that would open the same folder
    pub computer: String,
    /// Opens it even if another computer has it open, or left it so when it stopped
    pub take: bool,
    pub readers: Readers,
}

/// A library in a folder, open until the last clone of its [`StoredLibrary`] is dropped
pub struct LocalLibrary {
    root: PathBuf,
    library: StoredLibrary,
    backup_error: Arc<Mutex<Option<LibraryError>>>,
}

impl std::fmt::Debug for LocalLibrary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("LocalLibrary").field(&self.root).finish()
    }
}

impl LocalLibrary {
    /// Makes a library in a folder that isn't there, or is empty
    pub fn create(root: &Path, name: &str, opening: &Opening) -> Result<LocalLibrary> {
        make_empty(root)?;
        let partial = root.join(PARTIAL);
        remove_database(&partial)?;
        // Whole before it has its name
        let db = Connection::open(&partial).map_err(sql)?;
        flush_to_disk(&db)?;
        let library = StoredLibrary::create(db, disk(root), name, opening.readers.clone())?;
        drop(library);
        rename(&partial, &root.join(DATABASE))?;
        Self::open(root, opening)
    }

    /// Opens the library of a folder.
    ///
    /// - [`LibraryError::Unavailable`]: the folder isn't there, as on a disk that isn't connected
    /// - [`LibraryError::InUse`]: another program or another computer has it open
    /// - [`LibraryError::Damaged`]: its database is missing or broken: see [`recover`]
    pub fn open(root: &Path, opening: &Opening) -> Result<LocalLibrary> {
        let db = lock(root, &opening.computer)?;
        check_database(&db)?;
        let library = StoredLibrary::open(db, disk(root), opening.readers.clone())?;
        library.mark_open(&opening.computer, opening.take)?;

        // Ours alone from here: what a stop left can go
        remove_database(&root.join(PARTIAL))?;
        disk(root).remove_partial()?;
        let backups = Backups::of(root);
        backups.remove_partial()?;
        let backup_error = Arc::new(Mutex::new(None));
        let last_error = backup_error.clone();
        library.before_changes(move |db| {
            let error = match backups.make_daily(db) {
                Ok(()) => None,
                // Nothing more is to be written in it
                Err(error @ LibraryError::Damaged(_)) => return Err(error),
                // The user's change matters more than its backup
                Err(error) => Some(error),
            };
            *last_error.lock().unwrap_or_else(PoisonError::into_inner) = error;
            Ok(())
        });
        Ok(LocalLibrary {
            root: root.to_owned(),
            library,
            backup_error,
        })
    }

    pub fn library(&self) -> &StoredLibrary {
        &self.library
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The days of the backups, the latest first
    pub fn backups(&self) -> Result<Vec<jiff::civil::Date>> {
        backup_days(&self.root)
    }

    /// Why the last change had no backup before it, to be told: the change was made all the same
    pub fn backup_error(&self) -> Option<LibraryError> {
        let error = self.backup_error.lock();
        error.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Bytes of the whole folder
    pub fn size(&self) -> Result<u64> {
        fn size(folder: &Path) -> std::io::Result<u64> {
            let mut total = 0;
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                total += match entry.file_type()?.is_dir() {
                    true => size(&entry.path())?,
                    false => entry.metadata()?.len(),
                };
            }
            Ok(total)
        }
        size(&self.root).map_err(|error| io(error, &self.root))
    }
}

/// The days of the backups of a library that may not open, the latest first: what [`recover`] can
/// start from
pub fn backup_days(root: &Path) -> Result<Vec<jiff::civil::Date>> {
    let backups = Backups::of(root).list()?;
    Ok(backups.into_iter().map(|(day, _)| day).collect())
}

/// Whether a folder has the database of a library: without it, a library in it is damaged, or the rest
/// of a copy that didn't end
pub fn has_database(folder: &Path) -> bool {
    folder.join(DATABASE).exists()
}

/// Whether a folder holds a library, damaged or not
pub fn is_library(folder: &Path) -> bool {
    [DATABASE, "backups"]
        .iter()
        .any(|name| folder.join(name).exists())
}

/// The logs of a library
fn disk(root: &Path) -> DiskFolder {
    DiskFolder::new(root.to_owned())
}

/// Opens the database of a folder, for this connection alone
fn lock(root: &Path, computer: &str) -> Result<Connection> {
    let path = root.join(DATABASE);
    if !exists(&path)? {
        // Its logs are there and it isn't: the library is broken, not away
        let left = exists(&root.join("logs"))? || exists(&root.join("backups"))?;
        return Err(match left {
            true => LibraryError::Damaged("the file is missing".into()),
            false => LibraryError::Unavailable(format!("no library found in {}", root.display())),
        });
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(&path, flags).map_err(sql)?;
    // For the time a program that ends takes to let it go
    db.busy_timeout(Duration::from_millis(500)).map_err(sql)?;
    let locked = db
        .pragma_update(None, "locking_mode", "EXCLUSIVE")
        // One file once closed, that a network disk can hold: not WAL, which a server sets
        .and_then(|()| db.pragma_update(None, "journal_mode", "DELETE"))
        // The lock is taken now, and kept
        .and_then(|()| db.execute_batch("BEGIN EXCLUSIVE; COMMIT;"));
    locked.map_err(|error| match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => {
            LibraryError::InUse(computer.to_owned())
        }
        _ => sql(error),
    })?;
    flush_to_disk(&db)?;
    Ok(db)
}

/// A change is on the disk itself once it is said to be done
fn flush_to_disk(db: &Connection) -> Result<()> {
    db.pragma_update(None, "synchronous", "FULL")
        .and_then(|()| db.pragma_update(None, "fullfsync", true))
        .map_err(sql)
}

/// Whether a database is whole: 20 ms for 10,000 flights
fn check_database(db: &Connection) -> Result<()> {
    let found = db.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0));
    match found.map_err(sql)?.as_str() {
        "ok" => Ok(()),
        found => Err(LibraryError::Damaged(found.to_owned())),
    }
}

/// Makes a folder, unless it is there and empty
fn make_empty(folder: &Path) -> Result<()> {
    let fail = |error| io(error, folder);
    if exists(folder)? {
        for entry in fs::read_dir(folder).map_err(fail)? {
            let name = entry.map_err(fail)?.file_name();
            // What the system adds by itself, and what we left
            if name != ".DS_Store" && !name.to_string_lossy().starts_with(PARTIAL) {
                let folder = folder.display();
                return Err(LibraryError::Other(format!(
                    "the folder {folder} isn't empty"
                )));
            }
        }
    }
    fs::create_dir_all(folder).map_err(fail)
}

/// Gives a file its name for good, in place of the one that has it
fn rename(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).map_err(|error| io(error, to))?;
    sync_folder(to);
    Ok(())
}

/// Erases a database that isn't one of the user's: a part of one, or a copy
fn remove_database(path: &Path) -> Result<()> {
    remove_file(path)?;
    BESIDE
        .iter()
        .try_for_each(|end| remove_file(&beside(path, end)))
}

fn beside(path: &Path, end: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(end);
    path.into()
}

/// A file that isn't there is no error
fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(io(error, path)),
        _ => Ok(()),
    }
}

/// An error, rather than false, when the disk doesn't answer
fn exists(path: &Path) -> Result<bool> {
    path.try_exists().map_err(|error| io(error, path))
}

fn sql(error: rusqlite::Error) -> LibraryError {
    stored::database_error(error)
}
