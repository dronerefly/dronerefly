use std::path::{Path, PathBuf};

use dronerefly_library::{Added, LibraryError, Progress, StoredLibrary};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use rusqlite::{Connection, OpenFlags};

use crate::backups::{copy_synced, Backups};
use crate::{
    beside, check_database, disk, exists, flush_to_disk, remove_database, rename, sql,
    LocalLibrary, Opening, Result, BESIDE, DATABASE, PARTIAL,
};

/// What [`recover`] did
#[derive(Debug)]
pub struct Recovered {
    pub library: LocalLibrary,
    /// The day of the backup it comes from: with none, only what the logs tell is there
    pub backup: Option<Date>,
    /// The damaged database, kept beside
    pub set_aside: Option<PathBuf>,
    /// How many flights came back from their logs alone, without a name, tags nor notes
    pub added: usize,
    /// The files of the folder that no flight could be made of, and why
    pub left: Vec<(String, LibraryError)>,
}

/// Opens again a library whose database is damaged or missing, from its last backup that opens and
/// the logs that came since; from the logs alone, named `name`, with no backup. The damaged
/// database is set aside, never erased. Stopped, it can be started again.
///
/// It refuses a library that opens.
pub async fn recover(
    root: &Path,
    name: &str,
    opening: &Opening,
    progress: Progress<'_>,
) -> Result<Recovered> {
    match LocalLibrary::open(root, opening) {
        Ok(_) => return Err(LibraryError::Other("this library isn't damaged".into())),
        Err(LibraryError::Damaged(_)) => {}
        Err(error) => return Err(error),
    }

    // The new database is made whole first, the flights of the logs in it, then takes the place of
    // the other: until then the library is still a damaged one, to be recovered
    let partial = root.join(PARTIAL);
    remove_database(&partial)?;
    let backup = put_back(root, &partial)?;
    let db = Connection::open(&partial).map_err(sql)?;
    flush_to_disk(&db)?;
    let readers = opening.readers.clone();
    let library = match backup {
        Some(_) => StoredLibrary::open(db, disk(root), readers)?,
        None => StoredLibrary::create(db, disk(root), name, readers)?,
    };
    let mut added = 0;
    let mut left = Vec::new();
    let unknown = library.unknown_files().await?;
    for (path, result) in library.adopt_all(&unknown, progress).await? {
        match result {
            Ok(Added::New(_)) => added += 1,
            // One more copy of the log of a flight
            Ok(_) => {}
            Err(error) => left.push((path, error)),
        }
    }
    drop(library);

    let set_aside = set_aside(root)?;
    rename(&partial, &root.join(DATABASE))?;
    Ok(Recovered {
        library: LocalLibrary::open(root, opening)?,
        backup,
        set_aside,
        added,
        left,
    })
}

/// Copies the last backup that opens, and tells its day
fn put_back(root: &Path, to: &Path) -> Result<Option<Date>> {
    for (day, backup) in Backups::of(root).list()? {
        let copied = open_backup(&backup).and_then(|db| {
            remove_database(to)?;
            copy_synced(&db, to)
        });
        match copied {
            Ok(()) => return Ok(Some(day)),
            // The one before may open
            Err(LibraryError::Damaged(_)) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

fn open_backup(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(sql)?;
    check_database(&db)?;
    StoredLibrary::check_version(&db)?;
    Ok(db)
}

/// Gives another name to the damaged database, and to what SQLite left beside: put back in it,
/// they would damage the new one
fn set_aside(root: &Path) -> Result<Option<PathBuf>> {
    let database = root.join(DATABASE);
    let today = Timestamp::now().to_zoned_datetime(TimeZone::UTC).date();
    let mut aside = root.join(format!("library-damaged-{today}.db"));
    let mut number = 2;
    while exists(&aside)? {
        aside = root.join(format!("library-damaged-{today}-{number}.db"));
        number += 1;
    }
    for end in BESIDE {
        let from = beside(&database, end);
        if exists(&from)? {
            rename(&from, &beside(&aside, end))?;
        }
    }
    let there = exists(&database)?;
    if there {
        rename(&database, &aside)?;
    }
    Ok(there.then_some(aside))
}
