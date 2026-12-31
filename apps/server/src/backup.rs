//! Copies of what the server holds: whole, in a folder of another disk, by the command `backup`, and
//! each day of `server.db` alone, beside it.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use dronerefly_library::{Library, LibraryError};
use dronerefly_library_local::is_library;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::accounts::{private, Accounts, Refusal};
use crate::{name_of, secret, Server};

type Result<T, E = Refusal> = std::result::Result<T, E>;

/// In a backup, and in no folder that a server runs on: it tells that the rest may be replaced
const MARK: &str = "backup.json";
/// How many days are kept beside `server.db`
const KEPT: usize = 7;
/// In the settings of `server.db`
const LAST: &str = "last-backup";
const SERVER: &str = "server-id";

#[derive(Serialize, Deserialize)]
struct Mark {
    /// The server it comes from: another one would mix with it
    server: String,
    /// When it was last whole
    #[serde(default)]
    made_at: Option<String>,
}

/// What [`Server::back_up`] did
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub libraries: usize,
    /// How many logs they have
    pub files: usize,
    /// Those that weren't there yet
    pub copied: usize,
    /// Bytes of those
    pub bytes: u64,
    /// What couldn't be copied, and why
    pub problems: Vec<String>,
}

/// The last backups, for the pages
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Last {
    /// When the last whole one was made, and in which folder
    pub made: Option<(String, String)>,
    /// When the one after it failed, or missed something
    pub failed: Option<String>,
}

impl Last {
    pub fn of(accounts: &Accounts) -> Result<Last> {
        let last = accounts.setting(LAST)?;
        let last = last.and_then(|last| serde_json::from_str(&last).ok());
        Ok(last.unwrap_or_default())
    }
}

impl Server {
    /// Brings a backup up to date in a folder, while the server is used: the libraries, then the
    /// accounts. With `only`, the library of this name or folder alone.
    pub fn back_up(&self, to: &Path, only: Option<&str>) -> Result<Report> {
        let Ok(_alone) = self.backing_up.try_lock() else {
            return Refusal::told("a backup is already in progress");
        };
        let done = self.copy_all(to, only);
        if only.is_none() {
            let now = Timestamp::now().to_string();
            let mut last = Last::of(&self.accounts)?;
            match &done {
                Ok(report) if report.problems.is_empty() => {
                    last.made = Some((now, to.display().to_string()));
                    last.failed = None;
                }
                _ => last.failed = Some(now),
            }
            self.accounts.set_setting(LAST, Some(&json(&last)?))?;
        }
        done
    }

    fn copy_all(&self, to: &Path, only: Option<&str>) -> Result<Report> {
        let mut mark = self.mark(to)?;
        let mut report = Report::default();
        let mut done = BTreeSet::new();
        // Asked again after each: one may be made meanwhile
        while let Some((id, folder, library)) = self.next_library(&done) {
            done.insert(id);
            let info = pollster::block_on(library.info()).map_err(failed)?;
            if only.is_some_and(|only| only != folder && only != info.name) {
                continue;
            }
            report.libraries += 1;
            let going = |_, _| !self.stopping.load(Ordering::Relaxed);
            let copy = to.join("libraries").join(&folder);
            let copied = dronerefly_library_local::back_up(&library, &copy, &going);
            match pollster::block_on(copied) {
                Ok(copied) => {
                    report.files += copied.files;
                    report.copied += copied.copied;
                    report.bytes += copied.bytes;
                    let left = copied.left.into_iter();
                    let left = left.map(|(path, why)| format!("{}, {path}: {why}", info.name));
                    report.problems.extend(left);
                }
                Err(LibraryError::Stopped) => return Refusal::told("the server is stopping"),
                Err(LibraryError::Full) => return Refusal::told("the backup disk is full"),
                Err(why) => report.problems.push(format!("{}: {why}", info.name)),
            }
        }
        if let Some(only) = only {
            return match report.libraries {
                0 => Refusal::told(format!("no library named {only}")),
                _ => Ok(report),
            };
        }
        report.problems.extend(self.not_open()?);
        // Last: those who added the flights copied are in it
        self.accounts.copy_to(&to.join("server.db"))?;
        if report.problems.is_empty() {
            mark.made_at = Some(Timestamp::now().to_string());
            write_mark(to, &mark)?;
        }
        Ok(report)
    }

    /// Checks that a folder is for the backups of this server, and marks it so
    fn mark(&self, to: &Path) -> Result<Mark> {
        if !to.is_absolute() {
            return Refusal::told("the backup folder must be an absolute path");
        }
        let data = self.folder.parent().unwrap_or(&self.folder);
        if real(to).starts_with(real(data)) {
            return Refusal::told("the backup folder can't be inside the server folder");
        }
        let server = match self.accounts.setting(SERVER)? {
            Some(server) => server,
            None => {
                let server = secret::id();
                self.accounts.set_setting(SERVER, Some(&server))?;
                server
            }
        };
        let shown = to.display();
        let mark = match fs::read(to.join(MARK)) {
            Ok(mark) => serde_json::from_slice::<Mark>(&mark).ok(),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(io(error, to)),
        };
        match mark {
            Some(mark) if mark.server == server => return Ok(mark),
            Some(_) => {
                return Refusal::told(format!("{shown} contains the backup of another server"))
            }
            None => {}
        }
        for ours in ["server.db", "libraries", MARK] {
            if to.join(ours).exists() {
                let why = format!(
                    "{shown} isn't empty and doesn't contain a backup: unexpected \
                                   {ours}"
                );
                return Refusal::told(why);
            }
        }
        fs::create_dir_all(to).map_err(|error| io(error, to))?;
        let mark = Mark {
            server,
            made_at: None,
        };
        write_mark(to, &mark)?;
        Ok(mark)
    }

    /// The folders of libraries that didn't open when the server started
    fn not_open(&self) -> Result<Vec<String>> {
        let open = self.folders();
        let mut closed = Vec::new();
        for entry in fs::read_dir(&self.folder).map_err(|error| io(error, &self.folder))? {
            let path = entry.map_err(|error| io(error, &self.folder))?.path();
            if is_library(&path) && !open.contains(&path) {
                let folder = name_of(&path);
                closed.push(format!("{folder}: couldn't open this library"));
            }
        }
        closed.sort();
        Ok(closed)
    }
}

/// A backup put back is no longer one: nothing is to be written over it
pub fn put_back(data: &Path) {
    let _ = fs::remove_file(data.join(MARK));
}

fn write_mark(to: &Path, mark: &Mark) -> Result<()> {
    let (path, partial) = (to.join(MARK), to.join(".backup.json.partial"));
    let written = fs::write(&partial, json(mark)?).and_then(|()| fs::rename(&partial, &path));
    written.map_err(|error| io(error, &path))
}

/// Where a folder really is, even before it is made
fn real(path: &Path) -> PathBuf {
    for above in path.ancestors() {
        if let Ok(there) = above.canonicalize() {
            return match path.strip_prefix(above) {
                Ok(rest) if !rest.as_os_str().is_empty() => there.join(rest),
                _ => there,
            };
        }
    }
    path.to_owned()
}

/// Copies `server.db` as it is now, in place of the file that is there: whole or not at all
pub fn copy_accounts(db: &Connection, to: &Path) -> Result<()> {
    let folder = to.parent().unwrap_or(Path::new("."));
    let partial = folder.join(".server.db.partial");
    let copied = copy_partial(db, &partial).and_then(|()| {
        // Of a program that opened the copy: it would damage the new one
        for end in ["-journal", "-wal", "-shm"] {
            let beside = folder.join(format!("{}{end}", name_of(to)));
            remove(&beside)?;
        }
        fs::rename(&partial, to).map_err(|error| io(error, to))
    });
    if copied.is_err() {
        let _ = fs::remove_file(&partial);
    }
    copied
}

fn copy_partial(db: &Connection, partial: &Path) -> Result<()> {
    remove(partial)?;
    // Private before anything is in it
    File::create(partial).map_err(|error| io(error, partial))?;
    private(partial)?;
    let Some(path) = partial.to_str() else {
        return Refusal::told(format!("couldn't write {}", partial.display()));
    };
    db.execute("VACUUM INTO ?1", [path])?;
    let file = File::options().write(true).open(partial);
    file.and_then(|file| file.sync_all())
        .map_err(|error| io(error, partial))
}

/// Copies `server.db` in this folder, once a day, before the first change
pub fn copy_daily(db: &Connection, folder: &Path) -> Result<()> {
    let today = Timestamp::now().to_zoned_datetime(TimeZone::UTC).date();
    let to = folder.join(format!("{today}.db"));
    if to.exists() {
        return Ok(());
    }
    fs::create_dir_all(folder).map_err(|error| io(error, folder))?;
    copy_accounts(db, &to)?;
    let mut days = Vec::new();
    for entry in fs::read_dir(folder).map_err(|error| io(error, folder))? {
        let path = entry.map_err(|error| io(error, folder))?.path();
        // As we name them: the others aren't ours to erase
        let name = name_of(&path);
        let day = name.strip_suffix(".db");
        let day = day.and_then(|day| Some((day.parse::<Date>().ok()?, day)));
        if let Some((day, _)) = day.filter(|(day, name)| day.to_string() == *name) {
            days.push((day, path));
        }
    }
    days.sort();
    days.reverse();
    days.iter()
        .skip(KEPT)
        .try_for_each(|(_, path)| remove(path))
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(io(error, path)),
        _ => Ok(()),
    }
}

fn json(value: &impl Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|error| Refusal::Failed(error.to_string()))
}

fn failed(error: LibraryError) -> Refusal {
    Refusal::Failed(error.to_string())
}

fn io(error: std::io::Error, path: &Path) -> Refusal {
    Refusal::Failed(format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_week_of_accounts_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("backups");
        fs::create_dir(&folder).unwrap();
        for day in 1..=9 {
            fs::write(folder.join(format!("2026-01-0{day}.db")), "").unwrap();
        }
        fs::write(folder.join("mine.db"), "").unwrap();
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE a (b); INSERT INTO a VALUES (1);")
            .unwrap();
        copy_daily(&db, &folder).unwrap();
        copy_daily(&db, &folder).unwrap();
        let mut names: Vec<_> = fs::read_dir(&folder).unwrap().flatten().collect();
        names.sort_by_key(|entry| entry.file_name());
        // Today's, the six before and the other file
        assert_eq!(names.len(), KEPT + 1);
        assert_eq!(names[0].file_name(), "2026-01-04.db");
        let today = Connection::open(names[KEPT - 1].path()).unwrap();
        let read = today.query_row("SELECT b FROM a", [], |row| row.get::<_, i64>(0));
        assert_eq!(read.unwrap(), 1);
    }
}
