//! Adding a flight: its file in the folder, then its rows.

use dronerefly_flight_log::{sha256, Keychains};
use jiff::tz::TimeZone;
use jiff::Timestamp;
use rusqlite::{params, Connection, OptionalExtension, Transaction};

use super::list::StoredFile;
use super::{
    edit, form_name, key_of, list, now, rows, same, sql, state_name, state_of, Result,
    StoredLibrary,
};
use dronerefly_library::making::{self, form_of, Hashes, Reading};
use dronerefly_library::{Added, FlightRow, FlightState, Form, LibraryError, NewFlight};

/// Raised when more, or better, is read of the logs: those read before are to be read again, and
/// the flight files made from them made again
pub(super) const REVISION: i64 = 1;

/// A flight already in the library
struct Known {
    key: i64,
    state: FlightState,
    deleted: bool,
    keychains: Option<Keychains>,
    files: Vec<StoredFile>,
}

impl Known {
    fn of(db: &Connection, id: &str) -> Result<Option<Known>> {
        let flight = db.query_row(
            "SELECT f.key, r.state, f.deleted_at IS NOT NULL, f.keychains
             FROM flights f JOIN readings r ON r.flight = f.key WHERE f.id = ?1",
            [id],
            |row| {
                let state: String = row.get(1)?;
                let keychains: Option<String> = row.get(3)?;
                Ok(Known {
                    key: row.get(0)?,
                    state: state_of(&state),
                    deleted: row.get(2)?,
                    keychains: keychains.and_then(|kept| serde_json::from_str(&kept).ok()),
                    files: Vec::new(),
                })
            },
        );
        let Some(mut known) = flight.optional().map_err(sql)? else {
            return Ok(None);
        };
        known.files = list::files(db, known.key)?;
        Ok(Some(known))
    }

    fn file(&self, form: Form) -> Option<&StoredFile> {
        self.files.iter().find(|file| file.form == form)
    }

    /// Whether a file of this form would teach nothing
    fn has_read(&self, form: Form) -> bool {
        self.state == FlightState::Ready && self.file(form).is_some()
    }
}

impl StoredLibrary {
    /// Adds a flight, whose file is already in the folder when `there` tells its path
    pub(super) async fn add_at(&self, new: NewFlight, there: Option<&str>) -> Result<Added> {
        if !self.actor.can.add {
            return Err(LibraryError::Forbidden);
        }
        let color = new
            .color
            .as_deref()
            .map(making::color)
            .transpose()?
            .flatten();
        let bytes = &new.file.bytes;
        let hashes = Hashes::of(bytes);
        let id = hashes.id();
        let read = || {
            let (name, readers) = (&new.file.name, &self.shared.readers);
            Reading::of(name, bytes.clone(), new.keychains.clone(), readers)
        };

        // Read before the lock: it is the long part, and others may add meanwhile
        let form = form_of(bytes);
        let known = Known::of(&self.db(), id)?;
        let reading = match known {
            Some(known) if known.has_read(form) => None,
            _ => Some(read().await?),
        };

        let _files = self.shared.files.lock().await;
        let known = Known::of(&self.db(), id)?;
        let Some(known) = known else {
            let reading = match reading {
                Some(reading) => reading,
                // Erased since
                None => read().await?,
            };
            let path = self
                .place(&new.file.name, bytes, &hashes, &reading, there)
                .await?;
            return self.change(|tx| {
                let filled = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
                let name = new.name.as_deref().map(|name| name.trim().to_owned());
                tx.execute(
                    "INSERT INTO flights (id, sha256, added_at, added_by, owner, name, notes, color)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        id,
                        hashes.log,
                        now(),
                        self.actor.name,
                        self.actor.id,
                        filled(&name),
                        filled(&new.notes),
                        color
                    ],
                )
                .map_err(sql)?;
                let key = tx.last_insert_rowid();
                edit::add_tags(tx, key, &making::tags(&new.tags))?;
                write_file(tx, key, &path, form, bytes.len(), &hashes.file)?;
                write_reading(tx, key, &reading)?;
                Ok(Added::New(list::row(tx, key, self.user())?))
            });
        };

        // Someone else may have added the same file while this one was read
        let reading = reading.filter(|_| !known.has_read(form));
        // A file that teaches nothing isn't kept beside one that was read
        let better = reading.filter(|new| new.is_ready() || known.state != FlightState::Ready);
        let path = match known.file(form) {
            Some(file) => {
                self.mend(file, bytes, &hashes.file).await?;
                None
            }
            None => match &better {
                Some(reading) => Some(
                    self.place(&new.file.name, bytes, &hashes, reading, there)
                        .await?,
                ),
                None => None,
            },
        };
        // The log tells the most: a flight file read before it gives it its place
        let better =
            better.filter(|new| known.state != FlightState::Ready || new.form == Form::Log);
        if better.is_none() && path.is_none() && !known.deleted {
            let row = list::row(&self.db(), known.key, self.user())?;
            return Ok(Added::AlreadyThere(row));
        }
        self.change(|tx| {
            if let Some(path) = &path {
                write_file(tx, known.key, path, form, bytes.len(), &hashes.file)?;
            }
            if let Some(reading) = &better {
                write_reading(tx, known.key, reading)?;
            }
            if known.deleted {
                edit::restore(tx, known.key)?;
            }
            let row = list::row(tx, known.key, self.user())?;
            Ok(match known.deleted {
                true => Added::Restored(row),
                false => Added::AlreadyThere(row),
            })
        })
    }

    /// The flights to read again: those that wait or failed, for a key set since, and those read
    /// by an older version. See [`StoredLibrary::read_again`].
    pub fn to_read_again(&self) -> Result<Vec<String>> {
        let db = self.db();
        rows(
            &db,
            "SELECT f.id FROM flights f JOIN readings r ON r.flight = f.key
             WHERE f.deleted_at IS NULL AND (r.state <> 'ready' OR r.importer < ?1)
             ORDER BY f.key",
            [REVISION],
            |row| row.get(0),
        )
    }

    /// How many flights wait for a key, without those of the trash
    pub fn waiting(&self) -> Result<u64> {
        let waiting = "SELECT count(*) FROM flights f JOIN readings r ON r.flight = f.key
             WHERE f.deleted_at IS NULL AND r.state = 'waiting'";
        let count = self.db().query_row(waiting, [], |row| row.get::<_, i64>(0));
        Ok(count.map_err(sql)? as u64)
    }

    /// Reads the files of a flight again. What the user wrote isn't touched, nor what was read
    /// before when it can't be read any more.
    pub async fn read_again(&self, id: &str) -> Result<FlightRow> {
        let known = Known::of(&self.db(), id)?;
        let known = known.ok_or_else(|| LibraryError::NotFound(id.to_owned()))?;
        let mut best: Option<Reading> = None;
        let mut missing = None;
        // The log first
        for file in &known.files {
            let bytes = match self.folder().read(&file.path).await {
                Ok(bytes) => bytes,
                Err(error) => {
                    missing.get_or_insert(error);
                    continue;
                }
            };
            let (keychains, readers) = (known.keychains.clone(), &self.shared.readers);
            let reading = Reading::of(&file.path, bytes, keychains, readers).await?;
            let ready = reading.is_ready();
            if ready || best.is_none() {
                best = Some(reading);
            }
            if ready {
                break;
            }
        }
        let reading = match (best, missing) {
            (Some(reading), _) => reading,
            (None, Some(error)) => return Err(error),
            (None, None) => return list::row(&self.db(), known.key, self.user()),
        };
        self.change(|tx| {
            // Erased, or completed, since
            let key = key_of(tx, id)?;
            let state = "SELECT state FROM readings WHERE flight = ?1";
            let state: String = tx.query_row(state, [key], |row| row.get(0)).map_err(sql)?;
            if reading.is_ready() || state_of(&state) != FlightState::Ready {
                write_reading(tx, key, &reading)?;
            }
            list::row(tx, key, self.user())
        })
    }

    /// Writes the file of a flight where there is none, and tells where: under its own name, in
    /// the year of the flight. The place of a file left by an add that stopped is taken again.
    async fn place(
        &self,
        name: &str,
        bytes: &[u8],
        hashes: &Hashes,
        reading: &Reading,
        there: Option<&str>,
    ) -> Result<String> {
        if let Some(there) = there {
            if !self.has_path(there)? {
                return Ok(there.to_owned());
            }
        }
        let start = reading.detail.summary.start.unwrap_or_else(Timestamp::now);
        let year = start.to_zoned_datetime(TimeZone::UTC).year();
        let name = making::file_name(name);
        let hash = &hashes.file;
        let short = making::with_hash(&name, &hash[..8]);
        for name in [&name, &short] {
            let path = format!("logs/{year}/{name}");
            if self.has_path(&path)? {
                continue;
            }
            match self.folder().read(&path).await {
                // Asked to the folder rather than to the table only: some take "A.txt" for "a.txt"
                Ok(there) if sha256(&there) == *hash => return Ok(path),
                Ok(_) => continue,
                Err(LibraryError::NotFound(_)) => {}
                Err(error) => return Err(error),
            }
            self.folder().write(&path, bytes).await?;
            return Ok(path);
        }
        // Nothing else can have the whole hash for its name
        let path = format!("logs/{year}/{}", making::with_hash(&name, hash));
        self.folder().write(&path, bytes).await?;
        Ok(path)
    }

    pub(super) fn has_path(&self, path: &str) -> Result<bool> {
        let there = "SELECT EXISTS (SELECT 1 FROM files WHERE path = ?1)";
        let there = self.db().query_row(there, [path], |row| row.get(0));
        there.map_err(sql)
    }

    /// Writes a file again when it is missing or damaged, now that it came back
    async fn mend(&self, file: &StoredFile, bytes: &[u8], hash: &str) -> Result<()> {
        // Another flight file of the same log: the one there is as good
        if file.sha256 != hash {
            return Ok(());
        }
        match self.folder().read(&file.path).await {
            Ok(there) if sha256(&there) == file.sha256 => Ok(()),
            Ok(_) | Err(LibraryError::NotFound(_)) => self.folder().write(&file.path, bytes).await,
            Err(error) => Err(error),
        }
    }
}

fn write_file(
    tx: &Transaction,
    key: i64,
    path: &str,
    form: Form,
    size: usize,
    sha256: &str,
) -> Result<()> {
    tx.execute(
        "INSERT INTO files (path, flight, form, size, sha256) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![path, key, form_name(form), size as i64, sha256],
    )
    .map_err(sql)
    .map(|_| ())
}

/// Writes what was read of a flight, in place of what was read before
fn write_reading(tx: &Transaction, key: i64, reading: &Reading) -> Result<()> {
    let before = same::Moment::of(tx, key)?;
    let read = reading.row();
    let [latitude, longitude] = read.takeoff.map_or([None; 2], |at| at.map(Some));
    tx.execute(
        "INSERT OR REPLACE INTO readings (flight, importer, state, error, start, utc_offset,
             duration, air_time, distance, max_distance, max_height, max_speed,
             photos, videos, warnings, latitude, longitude, place, model, serial)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
        params![
            key,
            REVISION,
            state_name(read.state),
            read.error,
            read.start.map(|start| start.as_millisecond()),
            read.utc_offset,
            read.duration,
            read.air_time,
            read.distance,
            read.max_distance,
            read.max_height,
            read.max_speed,
            read.photos,
            read.videos,
            read.warnings,
            latitude,
            longitude,
            read.place,
            read.aircraft.model,
            read.aircraft.serial,
        ],
    )
    .map_err(sql)?;
    for table in ["batteries", "tracks", "details"] {
        tx.execute(&format!("DELETE FROM {table} WHERE flight = ?1"), [key])
            .map_err(sql)?;
    }
    for (slot, battery) in read.batteries.iter().enumerate() {
        tx.execute(
            "INSERT INTO batteries (flight, slot, serial, cycles) VALUES (?1, ?2, ?3, ?4)",
            params![key, slot as i64, battery.serial, battery.cycles],
        )
        .map_err(sql)?;
    }
    if let Some(track) = &read.track {
        tx.execute(
            "INSERT INTO tracks (flight, points) VALUES (?1, ?2)",
            params![key, track],
        )
        .map_err(sql)?;
    }
    if reading.is_ready() {
        tx.execute(
            "INSERT INTO details (flight, detail) VALUES (?1, ?2)",
            params![key, json(&reading.detail)?],
        )
        .map_err(sql)?;
    }
    if let Some(keychains) = &reading.keychains {
        tx.execute(
            "UPDATE flights SET keychains = ?2 WHERE key = ?1",
            params![key, json(keychains)?],
        )
        .map_err(sql)?;
    }
    edit::write_start(tx, key)?;
    edit::write_text(tx, key)?;
    if let Some(before) = before {
        before.choose(tx)?;
    }
    same::choose(tx, key)
}

fn json(value: &impl serde::Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|error| LibraryError::Other(error.to_string()))
}
