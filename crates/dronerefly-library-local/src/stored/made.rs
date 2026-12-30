//! The flight files made from the logs, kept to open the flights without reading their logs each
//! time. None is told as a file of its flight, backed up nor missed: what made it is still there.

use dronerefly_flight_log::sha256;
use dronerefly_import::{Source, IMPORTER};
use dronerefly_library::{Form, LibraryError};

use super::add::REVISION;
use super::{key_of, list, sql, StoredLibrary};
use crate::Result;

const FOLDER: &str = "flights/";

impl StoredLibrary {
    /// Where the flight file made from the log of a flight is, or would be: another place once its
    /// log, its keychains, its local time or what reads it change.
    pub fn made_path(&self, id: &str) -> Result<String> {
        self.place_of_made(id).map(|(path, _)| path)
    }

    /// With the path of its log
    fn place_of_made(&self, id: &str) -> Result<(String, String)> {
        let db = self.db();
        let key = key_of(&db, id)?;
        let mut files = list::files(&db, key)?.into_iter();
        let log = files.find(|file| file.form == Form::Log);
        let log = log.ok_or(LibraryError::Unsupported)?;
        let told = "SELECT f.keychains, r.utc_offset FROM flights f
                    JOIN readings r ON r.flight = f.key WHERE f.key = ?1";
        let told: (Option<String>, Option<i64>) = db
            .query_row(told, [key], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(sql)?;
        // The version for what a release changes of the files, not of what is told of the flights
        let made_of = format!("{REVISION} {IMPORTER} {} {told:?}", log.sha256);
        let hash = sha256(made_of.as_bytes());
        Ok((format!("{}{}.refly", start(id), &hash[..16]), log.path))
    }

    /// The flight file kept for a flight, named as its log
    pub async fn made(&self, id: &str) -> Result<Option<Source>> {
        let (path, log) = self.place_of_made(id)?;
        let log = log.rsplit('/').next().unwrap_or(&log);
        let name = log.rsplit_once('.').map_or(log, |(name, _)| name);
        let name = format!("{name}.refly");
        match self.folder().read(&path).await {
            Ok(bytes) => Ok(Some(Source { name, bytes })),
            Err(LibraryError::NotFound(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Keeps a flight file at the place that [`StoredLibrary::made_path`] told before it was made,
    /// instead of the one of before
    pub async fn keep_made(&self, id: &str, path: &str, bytes: &[u8]) -> Result<()> {
        let _files = self.shared.files.lock().await;
        // Erased, or changed, since
        if self.made_path(id)? != path {
            return Ok(());
        }
        // Two may have made it at once, for two people
        let there = self.folder().list(path).await?;
        if there.is_empty() {
            self.folder().write(path, bytes).await?;
        }
        self.forget_made(id, Some(path)).await
    }

    /// Erases the flight files made for a flight, but one
    pub(super) async fn forget_made(&self, id: &str, but: Option<&str>) -> Result<()> {
        for file in self.folder().list(&start(id)).await? {
            if Some(&*file.path) != but {
                self.folder().remove(&file.path).await?;
            }
        }
        Ok(())
    }
}

/// How the paths of those of a flight start
fn start(id: &str) -> String {
    format!("{FOLDER}{id}-")
}
