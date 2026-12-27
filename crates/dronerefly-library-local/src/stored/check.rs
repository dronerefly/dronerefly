//! The files of a library against its tables, for a disk that went wrong.

use std::collections::HashSet;

use dronerefly_flight_log::sha256;
use dronerefly_import::Source;
use unicode_normalization::UnicodeNormalization;

use super::list::StoredFile;
use super::{rows, Result, StoredLibrary};
use dronerefly_library::{Added, LibraryError, NewFlight};

/// Told how many files are done, of how many: false stops
pub type Progress<'a> = &'a (dyn Fn(usize, usize) -> bool + Sync);

/// What [`StoredLibrary::check`] found
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Check {
    /// How many files the library should have
    pub files: usize,
    pub missing: Vec<FlightPath>,
    /// Not the bytes that were added
    pub damaged: Vec<FlightPath>,
    /// Paths of the files that no flight has: see [`StoredLibrary::adopt`]
    pub unknown: Vec<String>,
}

/// A file, and the id of its flight
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlightPath {
    pub flight: String,
    pub path: String,
}

impl StoredLibrary {
    /// Reads every file of the library, and tells which are missing, damaged or of no flight. It
    /// changes nothing.
    pub async fn check(&self, progress: Progress<'_>) -> Result<Check> {
        let unknown = self.unknown_files().await?;
        let files = self.files()?;
        let mut check = Check {
            files: files.len(),
            unknown,
            ..Check::default()
        };
        for (done, (flight, file)) in files.iter().enumerate() {
            if !progress(done, files.len()) {
                return Err(LibraryError::Stopped);
            }
            let found = FlightPath {
                flight: flight.clone(),
                path: file.path.clone(),
            };
            match self.folder().read(&file.path).await {
                Ok(bytes) if sha256(&bytes) == file.sha256 => {}
                Ok(_) => check.damaged.push(found),
                // Unless its flight was erased meanwhile
                Err(LibraryError::NotFound(_)) if self.has_path(&file.path)? => {
                    check.missing.push(found);
                }
                Err(LibraryError::NotFound(_)) => {}
                Err(error) => return Err(error),
            }
        }
        progress(files.len(), files.len());
        Ok(check)
    }

    /// Paths of the files that no flight has
    pub async fn unknown_files(&self) -> Result<Vec<String>> {
        // Not between a file and its rows
        let _files = self.hold_files().await;
        // Some disks write accents their own way
        let same = |path: &str| path.nfc().collect::<String>();
        let known = self.files()?;
        let known: HashSet<String> = known.iter().map(|(_, file)| same(&file.path)).collect();
        let there = self.folder().list("logs/").await?.into_iter();
        let there = there.map(|file| file.path);
        Ok(there.filter(|path| !known.contains(&same(path))).collect())
    }

    /// Adds the flight of a file that is in the folder, and that no flight has: it stays where it
    /// is
    pub async fn adopt(&self, path: &str) -> Result<Added> {
        let file = Source {
            name: path.rsplit('/').next().unwrap_or(path).to_owned(),
            bytes: self.folder().read(path).await?,
        };
        let flight = NewFlight::new(file.name, file.bytes);
        self.add_at(flight, Some(path)).await
    }

    /// Adds the flights of the files that no flight has, logs first: a flight file then goes to
    /// the flight of its log. Those that can't be added are told, and left where they are.
    pub async fn adopt_all(
        &self,
        paths: &[String],
        progress: Progress<'_>,
    ) -> Result<Vec<(String, Result<Added>)>> {
        let is_flight_file = |path: &&String| path.to_lowercase().ends_with(".refly");
        let (files, logs): (Vec<_>, Vec<_>) = paths.iter().partition(is_flight_file);
        let mut done = Vec::new();
        for path in logs.into_iter().chain(files) {
            if !progress(done.len(), paths.len()) {
                return Err(LibraryError::Stopped);
            }
            let added = match self.adopt(path).await {
                // Nothing will go better with the next ones
                Err(error @ (LibraryError::Unavailable(_) | LibraryError::Full)) => {
                    return Err(error);
                }
                added => added,
            };
            done.push((path.clone(), added));
        }
        progress(paths.len(), paths.len());
        Ok(done)
    }

    /// Until it is dropped, no file is added nor erased
    pub async fn hold_files(&self) -> FilesHeld<'_> {
        FilesHeld(self.shared.files.lock().await)
    }

    /// Every file, with the id of its flight
    pub fn files(&self) -> Result<Vec<(String, StoredFile)>> {
        rows(
            &self.db(),
            "SELECT f.id, l.path, l.form, l.size, l.sha256 FROM files l
             JOIN flights f ON f.key = l.flight ORDER BY l.path",
            [],
            |row| Ok((row.get(0)?, StoredFile::of(row, 1)?)),
        )
    }
}

/// See [`StoredLibrary::hold_files`]
pub struct FilesHeld<'a>(#[allow(dead_code)] async_lock::MutexGuard<'a, ()>);
