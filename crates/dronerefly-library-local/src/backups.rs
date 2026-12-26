use std::fs::{self, File};
use std::path::{Path, PathBuf};

use dronerefly_library::{copy_database, LibraryError};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use rusqlite::Connection;

use crate::disk::{io, sync};
use crate::{exists, remove_database, remove_file, rename, sql, Result};

/// How many days are kept
const KEPT: usize = 7;

/// A backup being made
const PARTIAL: &str = ".partial.db";

/// The copies of the database of a library, one a day: `backups/2026-12-26.db`
pub struct Backups {
    folder: PathBuf,
}

impl Backups {
    pub fn of(root: &Path) -> Backups {
        Backups {
            folder: root.join("backups"),
        }
    }

    /// The day of each, in UTC, and where it is: the latest first
    pub fn list(&self) -> Result<Vec<(Date, PathBuf)>> {
        if !exists(&self.folder)? {
            return Ok(Vec::new());
        }
        let fail = |error| io(error, &self.folder);
        let mut backups = Vec::new();
        for entry in fs::read_dir(&self.folder).map_err(fail)? {
            let path = entry.map_err(fail)?.path();
            let name = path.file_name().and_then(|name| name.to_str());
            // As we name them, and no other: the others aren't ours to erase
            let day = name.and_then(|name| name.strip_suffix(".db"));
            let day = day.and_then(|day| Some((day, day.parse::<Date>().ok()?)));
            if let Some((_, day)) = day.filter(|(name, day)| day.to_string() == *name) {
                backups.push((day, path));
            }
        }
        backups.sort();
        backups.reverse();
        Ok(backups)
    }

    /// Copies the database as it is before the first change of the day
    pub fn make_daily(&self, db: &Connection) -> Result<()> {
        self.make(db, Timestamp::now().to_zoned_datetime(TimeZone::UTC).date())
    }

    pub(crate) fn make(&self, db: &Connection, today: Date) -> Result<()> {
        let to = self.folder.join(format!("{today}.db"));
        if exists(&to)? {
            return Ok(());
        }
        // Nothing was written yet in a new library
        let revision = db.query_row("SELECT revision FROM library", [], |row| {
            row.get::<_, i64>(0)
        });
        if revision.map_err(sql)? == 0 {
            return Ok(());
        }
        fs::create_dir_all(&self.folder).map_err(|error| io(error, &self.folder))?;
        let partial = self.folder.join(PARTIAL);
        remove_database(&partial)?;
        copy_whole(db, &partial, &to)?;
        // The old ones go once the new one is there
        for (_, old) in self.list()?.into_iter().skip(KEPT) {
            remove_file(&old)?;
        }
        Ok(())
    }

    pub fn remove_partial(&self) -> Result<()> {
        remove_database(&self.folder.join(PARTIAL))
    }
}

/// Copies a database to a file that isn't there, on the disk itself at the end
pub(crate) fn copy_synced(db: &Connection, to: &Path) -> Result<()> {
    copy_database(db, to)?;
    let file = File::options().write(true).open(to);
    file.and_then(|file| sync(&file))
        .map_err(|error| io(error, to))
}

/// Copies a database under another name first: under its own, it is whole and on the disk
pub(crate) fn copy_whole(db: &Connection, partial: &Path, to: &Path) -> Result<()> {
    let copied = copy_synced(db, partial).and_then(|()| rename(partial, to));
    if copied.is_err() {
        // A disk that is full needs the room
        let _: Result<(), LibraryError> = remove_database(partial);
    }
    copied
}
