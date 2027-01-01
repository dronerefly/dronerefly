//! A library kept in an SQLite database, with its logs in a [`Folder`].

use std::fmt::Display;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use dronerefly_flight_log::Keychains;
use dronerefly_import::{BoxFuture, Source};
use jiff::Timestamp;
use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OptionalExtension, Params, Row, Transaction, TransactionBehavior};

use dronerefly_library::making::{fold, stem, Detail};
use dronerefly_library::{
    Added, Edit, Equipment, EquipmentKind, Features, FlightDetail, FlightPage, FlightState, Form,
    Library, LibraryError, LibraryInfo, MapFlights, MapView, NewFlight, Page, PersonCount, Query,
    Readers, Rights, Stats, TagCount,
};

use crate::Folder;

mod add;
mod check;
mod edit;
mod list;
mod made;
mod map;
mod same;
mod stats;
#[cfg(test)]
mod tests;

pub use check::{Check, FilesHeld, FlightPath, Progress};
pub use list::StoredFile;

type Result<T, E = LibraryError> = std::result::Result<T, E>;

const SCHEMA: &str = include_str!("schema.sql");

/// Version of the tables, the `user_version` of the database
const VERSION: i64 = 1;

/// Who uses a library: a change is made in their name, if they can
#[derive(Debug, Clone, PartialEq)]
pub struct Actor {
    /// The id of their account: none on their own computer
    pub id: Option<String>,
    pub name: Option<String>,
    pub can: Rights,
}

impl Actor {
    /// The user of a library on their own computer
    pub const OWNER: Actor = Actor {
        id: None,
        name: None,
        can: Rights::ALL,
    };
}

/// A library in a database, as one of its users: see [`StoredLibrary::acting_as`]. Its clones are
/// the same library.
///
/// Its futures block the thread they run on, for the time of a query, or of reading a log.
#[derive(Clone)]
pub struct StoredLibrary {
    shared: Arc<Stored>,
    actor: Actor,
}

struct Stored {
    db: Mutex<Connection>,
    folder: Box<dyn Folder>,
    readers: Readers,
    /// Held by what changes the files, from the look at what is there to the rows: two logs of one
    /// name added at once must not take the same place
    files: async_lock::Mutex<()>,
    before_change: OnceLock<BeforeChange>,
    /// Whether the database tells that it is open here
    marked: AtomicBool,
}

type BeforeChange = Box<dyn Fn(&Connection) -> Result<()> + Send + Sync>;

impl Drop for Stored {
    fn drop(&mut self) {
        if *self.marked.get_mut() {
            let db = self.db.get_mut().unwrap_or_else(PoisonError::into_inner);
            // Left marked, it is opened again here without a word, and elsewhere with a warning
            let _ = db.execute("UPDATE library SET opened_by = NULL", []);
        }
    }
}

impl StoredLibrary {
    /// Makes a library in an empty database
    pub fn create(
        db: Connection,
        folder: impl Folder + 'static,
        name: &str,
        readers: Readers,
    ) -> Result<Self> {
        prepare(&db)?;
        // Tables and version together: a stop leaves the database empty
        db.execute_batch(&format!(
            "BEGIN IMMEDIATE;\n{SCHEMA}\nPRAGMA user_version = {VERSION};"
        ))
        .and_then(|()| {
            db.execute(
                "INSERT INTO library (one, id, name, revision)
                 VALUES (1, lower(hex(randomblob(16))), ?1, 0)",
                [name],
            )?;
            db.execute_batch("COMMIT")
        })
        .map_err(sql)?;
        Ok(Self::with(db, folder, readers))
    }

    /// Opens the database of a library
    pub fn open(db: Connection, folder: impl Folder + 'static, readers: Readers) -> Result<Self> {
        prepare(&db)?;
        Self::check_version(&db)?;
        Ok(Self::with(db, folder, readers))
    }

    /// Whether a database is one of a library that this version opens
    pub fn check_version(db: &Connection) -> Result<()> {
        let version = db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0));
        match version.map_err(sql)? {
            VERSION => Ok(()),
            newer if newer > VERSION => Err(LibraryError::Newer),
            _ => Err(damaged("no library found")),
        }
    }

    fn with(db: Connection, folder: impl Folder + 'static, readers: Readers) -> Self {
        StoredLibrary {
            shared: Arc::new(Stored {
                db: Mutex::new(db),
                folder: Box::new(folder),
                readers,
                files: async_lock::Mutex::new(()),
                before_change: OnceLock::new(),
                marked: AtomicBool::new(false),
            }),
            actor: Actor::OWNER,
        }
    }

    /// Writes in the database that this computer has it open, until the last clone of the library
    /// is dropped. When another one has it open, or left it so, [`LibraryError::InUse`] tells which,
    /// unless it is taken from it.
    pub fn mark_open(&self, computer: &str, take: bool) -> Result<()> {
        let db = self.db();
        let by = db.query_row("SELECT opened_by FROM library", [], |row| row.get(0));
        let by: Option<String> = by.map_err(sql)?;
        match by {
            Some(other) if other != computer && !take => return Err(LibraryError::InUse(other)),
            _ => {}
        }
        db.execute("UPDATE library SET opened_by = ?1", [computer])
            .map_err(sql)?;
        self.shared.marked.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Called before each change of the tables, on the database as it was: for a backup. An error
    /// refuses the change. Only the first one given is kept.
    pub fn before_changes(&self, call: impl Fn(&Connection) -> Result<()> + Send + Sync + 'static) {
        let _ = self.shared.before_change.set(Box::new(call));
    }

    /// Reads the database itself, to copy it: changes wait meanwhile
    pub fn with_database<T>(&self, read: impl FnOnce(&Connection) -> T) -> T {
        read(&self.db())
    }

    pub fn rename(&self, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(LibraryError::Other("enter a library name".into()));
        }
        self.change(|tx| {
            tx.execute("UPDATE library SET name = ?1", [name])
                .map_err(sql)
                .map(|_| ())
        })
    }

    /// Bytes of the log of a flight, 0 without one: what reading it takes
    pub fn log_size(&self, id: &str) -> Result<u64> {
        let db = self.db();
        let files = list::files(&db, key_of(&db, id)?)?;
        let log = files.iter().find(|file| file.form == Form::Log);
        Ok(log.map_or(0, |log| log.size))
    }

    /// The keychains kept with the log of a flight, to open it without asking for them again. Not
    /// part of [`Library`]: a server doesn't give them.
    pub fn keychains(&self, id: &str) -> Result<Option<Keychains>> {
        let db = self.db();
        let kept = "SELECT keychains FROM flights WHERE key = ?1";
        let kept = db.query_row(kept, [key_of(&db, id)?], |row| {
            row.get::<_, Option<String>>(0)
        });
        Ok((kept.map_err(sql)?).and_then(|kept| serde_json::from_str(&kept).ok()))
    }

    /// The same library, for another user
    pub fn acting_as(&self, actor: Actor) -> StoredLibrary {
        StoredLibrary {
            shared: self.shared.clone(),
            actor,
        }
    }

    /// What its user can do
    pub fn can(&self) -> Rights {
        self.actor.can
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        // A panic while it was held rolled its transaction back
        self.shared
            .db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn folder(&self) -> &dyn Folder {
        &*self.shared.folder
    }

    fn user(&self) -> Option<&str> {
        self.actor.id.as_deref()
    }

    /// Changes the tables, whole or not at all
    fn change<T>(&self, change: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut db = self.db();
        if let Some(call) = self.shared.before_change.get() {
            call(&db)?;
        }
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate);
        let tx = tx.map_err(sql)?;
        let done = change(&tx)?;
        tx.execute("UPDATE library SET revision = revision + 1", [])
            .map_err(sql)?;
        tx.commit().map_err(sql)?;
        Ok(done)
    }

    fn library_info(&self) -> Result<LibraryInfo> {
        let db = self.db();
        let count = list::count(&db, &Query::default())?;
        let info = db.query_row("SELECT id, name, revision FROM library", [], |row| {
            Ok(LibraryInfo {
                id: row.get(0)?,
                name: row.get(1)?,
                count: Some(count),
                revision: Some(row.get::<_, i64>(2)?.max(0) as u64),
                has: Features {
                    names: true,
                    notes: true,
                    tags: true,
                    colors: true,
                    dates: true,
                    equipment: true,
                    // Alone on one's own computer
                    people: self.actor.id.is_some(),
                    trash: true,
                    details: true,
                    search: true,
                    maintenance: false,
                    stats: true,
                    map: true,
                },
                can: self.actor.can,
            })
        });
        info.map_err(sql)
    }

    fn flight_detail(&self, id: &str) -> Result<FlightDetail> {
        let db = self.db();
        let key = key_of(&db, id)?;
        let detail = list::detail(&db, key)?.unwrap_or_default();
        Ok(FlightDetail {
            row: list::row(&db, key, self.user())?,
            meta: detail.meta,
            summary: detail.summary,
        })
    }

    async fn flight_content(&self, id: &str, form: Form) -> Result<Source> {
        let files = {
            let db = self.db();
            list::files(&db, key_of(&db, id)?)?
        };
        let file = files.into_iter().find(|file| file.form == form);
        let path = file.ok_or(LibraryError::Unsupported)?.path;
        Ok(Source {
            bytes: self.folder().read(&path).await?,
            name: path.rsplit('/').next().unwrap_or(&path).to_owned(),
        })
    }

    fn all_tags(&self) -> Result<Vec<TagCount>> {
        let db = self.db();
        rows(
            &db,
            "SELECT t.tag, count(*) FROM tags t
             JOIN flights f ON f.key = t.flight AND f.deleted_at IS NULL
             JOIN readings r ON r.flight = f.key AND r.same_as IS NULL
             GROUP BY t.tag ORDER BY fold(t.tag), t.tag",
            [],
            |row| {
                Ok(TagCount {
                    tag: row.get(0)?,
                    flights: row.get::<_, i64>(1)?.max(0) as u64,
                })
            },
        )
    }

    fn all_people(&self) -> Result<Vec<PersonCount>> {
        let db = self.db();
        rows(
            &db,
            "SELECT f.added_by, count(*) FROM flights f
             JOIN readings r ON r.flight = f.key AND r.same_as IS NULL
             WHERE f.deleted_at IS NULL AND f.added_by IS NOT NULL
             GROUP BY f.added_by ORDER BY fold(f.added_by), f.added_by",
            [],
            |row| {
                Ok(PersonCount {
                    name: row.get(0)?,
                    flights: row.get::<_, i64>(1)?.max(0) as u64,
                })
            },
        )
    }

    fn all_equipment(&self) -> Result<Vec<Equipment>> {
        let db = self.db();
        rows(
            &db,
            // One aggregate max: the model and the flight are those of the row that has it
            "WITH shown AS (
                 SELECT f.key, r.serial, r.model, r.start FROM flights f
                 JOIN readings r ON r.flight = f.key
                 WHERE f.deleted_at IS NULL AND r.same_as IS NULL
             ), used AS (
                 SELECT 'aircraft' AS kind, serial, model, key AS last, count(*) AS flights,
                     max(coalesce(start, 0)) FROM shown WHERE serial IS NOT NULL GROUP BY serial
                 UNION ALL
                 SELECT 'battery', b.serial, NULL, NULL, count(DISTINCT b.flight), 0 FROM batteries b
                 JOIN shown s ON s.key = b.flight WHERE b.serial IS NOT NULL GROUP BY b.serial
             )
             SELECT kind, serial, e.name, u.model, coalesce(u.flights, 0),
                 (SELECT detail FROM details WHERE flight = u.last)
             FROM used u FULL JOIN equipment e USING (kind, serial) ORDER BY kind, serial",
            [],
            |row| {
                let kind: String = row.get(0)?;
                let told: Option<String> = row.get(5)?;
                let told: Option<Detail> = told.and_then(|told| serde_json::from_str(&told).ok());
                Ok(Equipment {
                    kind: match kind.as_str() {
                        "battery" => EquipmentKind::Battery,
                        _ => EquipmentKind::Aircraft,
                    },
                    serial: row.get(1)?,
                    name: row.get(2)?,
                    model: row.get(3)?,
                    log_name: told.and_then(|told| told.meta.aircraft.given_name().map(str::to_owned)),
                    flights: row.get::<_, i64>(4)?.max(0) as u64,
                })
            },
        )
    }
}

impl Library for StoredLibrary {
    fn info(&self) -> BoxFuture<'_, Result<LibraryInfo>> {
        Box::pin(async { self.library_info() })
    }

    fn flights<'a>(
        &'a self,
        query: &'a Query,
        page: &'a Page,
    ) -> BoxFuture<'a, Result<FlightPage>> {
        Box::pin(async { list::page(&self.db(), query, page, self.user()) })
    }

    fn detail<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<FlightDetail>> {
        Box::pin(async { self.flight_detail(id) })
    }

    fn content<'a>(&'a self, id: &'a str, form: Form) -> BoxFuture<'a, Result<Source>> {
        Box::pin(self.flight_content(id, form))
    }

    fn tags(&self) -> BoxFuture<'_, Result<Vec<TagCount>>> {
        Box::pin(async { self.all_tags() })
    }

    fn people(&self) -> BoxFuture<'_, Result<Vec<PersonCount>>> {
        Box::pin(async { self.all_people() })
    }

    fn stats<'a>(&'a self, query: &'a Query) -> BoxFuture<'a, Result<Stats>> {
        Box::pin(async { stats::stats(&self.db(), query, self.user()) })
    }

    fn map<'a>(&'a self, query: &'a Query, view: MapView) -> BoxFuture<'a, Result<MapFlights>> {
        Box::pin(async move { map::map(&self.db(), query, view) })
    }

    fn add(&self, flight: NewFlight) -> BoxFuture<'_, Result<Added>> {
        Box::pin(self.add_at(flight, None))
    }

    fn edit<'a>(&'a self, ids: &'a [String], edit: &'a Edit) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { self.edit_flights(ids, edit) })
    }

    fn delete<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { self.delete_flights(ids) })
    }

    fn restore<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.restore_flights(ids))
    }

    fn purge<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.purge_flights(ids))
    }

    fn equipment(&self) -> BoxFuture<'_, Result<Vec<Equipment>>> {
        Box::pin(async { self.all_equipment() })
    }

    fn name_equipment<'a>(
        &'a self,
        kind: EquipmentKind,
        serial: &'a str,
        name: Option<&'a str>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { self.name_one(kind, serial, name) })
    }
}

/// Copies the database of a library to a file that isn't there, whole even while it changes. The
/// copy is open nowhere. It isn't flushed to the disk, and is a part of one if this stops.
pub fn copy_database(db: &Connection, to: &Path) -> Result<()> {
    let path = to.to_str().ok_or_else(|| {
        let path = to.display();
        LibraryError::Other(format!("the name of {path} contains invalid characters"))
    })?;
    db.execute("VACUUM INTO ?1", [path]).map_err(sql)?;
    let copy = Connection::open(to).map_err(sql)?;
    copy.execute("UPDATE library SET opened_by = NULL", [])
        .map_err(sql)?;
    copy.close().map_err(|(_, error)| sql(error))
}

/// What each connection needs, whatever its database
fn prepare(db: &Connection) -> Result<()> {
    db.pragma_update(None, "foreign_keys", true).map_err(sql)?;
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_DETERMINISTIC
        | FunctionFlags::SQLITE_INNOCUOUS;
    db.create_scalar_function("fold", 1, flags, |call| {
        let text: Option<String> = call.get(0)?;
        Ok(text.map(|text| fold(&text)))
    })
    .map_err(sql)?;
    // The name of a file, from its path in the library
    db.create_scalar_function("stem", 1, flags, |call| {
        let path: String = call.get(0)?;
        let name = path.rsplit('/').next();
        Ok(name.and_then(stem).map(str::to_owned))
    })
    .map_err(sql)
}

/// All the rows of a query
fn rows<T>(
    db: &Connection,
    query: &str,
    values: impl Params,
    row: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    db.prepare_cached(query)
        .and_then(|mut query| query.query_map(values, row)?.collect())
        .map_err(sql)
}

/// The key of a flight, which must be there
fn key_of(db: &Connection, id: &str) -> Result<i64> {
    let key = db
        .prepare_cached("SELECT key FROM flights WHERE id = ?1")
        .and_then(|mut key| key.query_row([id], |row| row.get(0)).optional());
    key.map_err(sql)?
        .ok_or_else(|| LibraryError::NotFound(id.to_owned()))
}

/// What SQLite says of the database of a library, for the app
pub fn database_error(error: rusqlite::Error) -> LibraryError {
    sql(error)
}

fn sql(error: rusqlite::Error) -> LibraryError {
    use rusqlite::ErrorCode::*;

    match error.sqlite_error_code() {
        Some(DatabaseCorrupt | NotADatabase) => damaged(error),
        Some(DiskFull) => LibraryError::Full,
        Some(CannotOpen | DatabaseBusy | DatabaseLocked | SystemIoFailure) => {
            LibraryError::Unavailable(error.to_string())
        }
        _ => LibraryError::Other(error.to_string()),
    }
}

fn damaged(error: impl Display) -> LibraryError {
    LibraryError::Damaged(error.to_string())
}

/// A list as one value: `IN (SELECT value FROM json_each(?))`
fn list(values: &[String]) -> String {
    serde_json::Value::from(values).to_string()
}

fn now() -> i64 {
    Timestamp::now().as_millisecond()
}

fn date(milliseconds: Option<i64>) -> Option<Timestamp> {
    Timestamp::from_millisecond(milliseconds?).ok()
}

fn state_name(state: FlightState) -> &'static str {
    match state {
        FlightState::Ready => "ready",
        FlightState::Waiting => "waiting",
        FlightState::Failed => "failed",
    }
}

fn state_of(name: &str) -> FlightState {
    match name {
        "ready" => FlightState::Ready,
        "waiting" => FlightState::Waiting,
        _ => FlightState::Failed,
    }
}

fn form_name(form: Form) -> &'static str {
    match form {
        Form::Log => "log",
        Form::Refly => "refly",
    }
}

fn kind_name(kind: EquipmentKind) -> &'static str {
    match kind {
        EquipmentKind::Aircraft => "aircraft",
        EquipmentKind::Battery => "battery",
    }
}
