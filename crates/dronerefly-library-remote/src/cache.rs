//! What was seen of a library on a server, kept on this computer: it shows at once, and without a
//! network. Nothing can be changed there: a change goes to the server, or is an error.

use std::fs;
use std::future::Future;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use dronerefly_flight_log::sha256;
use dronerefly_import::{BoxFuture, Source};
use dronerefly_library::wire::{word, Params};
use dronerefly_library::{
    Added, Edit, Equipment, EquipmentKind, FlightDetail, FlightPage, Form, Library, LibraryError,
    LibraryInfo, MapFlights, MapView, NewFlight, Page, PersonCount, Query, Stats, TagCount,
};
use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{RemoteLibrary, Result};

/// The most bytes kept for all the libraries
pub const MAX_KEPT: u64 = 1 << 30;

/// A server that didn't answer isn't asked again before this time: each question would wait
const PAUSE: Duration = Duration::from_secs(10);

/// A [`RemoteLibrary`] that keeps what it is told in a folder. Its clones are the same one.
///
/// What the server doesn't answer is given as it was last seen: [`KeptLibrary::away`] tells it.
#[derive(Clone)]
pub struct KeptLibrary {
    shared: Arc<Shared>,
    /// Never asks the server
    only_kept: bool,
}

struct Shared {
    of: RemoteLibrary,
    folder: PathBuf,
    away: Mutex<State>,
    /// The access to the library ended: nothing is kept any more
    over: AtomicBool,
}

#[derive(Default)]
struct State {
    away: Option<Away>,
    failed: Option<Instant>,
}

/// The server can't be reached
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Away {
    /// When what is shown was seen, if anything is
    pub seen: Option<Timestamp>,
}

#[derive(Serialize, Deserialize)]
struct Kept<T> {
    at: Timestamp,
    answer: T,
}

impl KeptLibrary {
    /// Keeps what is seen of a library in this folder, its own
    pub fn new(of: RemoteLibrary, folder: PathBuf) -> KeptLibrary {
        KeptLibrary {
            shared: Arc::new(Shared {
                of,
                folder,
                away: Mutex::default(),
                over: AtomicBool::new(false),
            }),
            only_kept: false,
        }
    }

    /// The same library as it was last seen, without asking anything of the server
    pub fn as_kept(&self) -> KeptLibrary {
        KeptLibrary {
            shared: self.shared.clone(),
            only_kept: true,
        }
    }

    /// Told while the server can't be reached
    pub fn away(&self) -> Option<Away> {
        self.state().away
    }

    /// The server is asked at the next question, even if it didn't answer just before
    pub fn try_again(&self) {
        self.state().failed = None;
    }

    fn state(&self) -> MutexGuard<'_, State> {
        let state = self.shared.away.lock();
        state.unwrap_or_else(PoisonError::into_inner)
    }

    fn rests(&self) -> bool {
        self.only_kept || self.state().failed.is_some_and(|at| at.elapsed() < PAUSE)
    }

    /// What an answer tells of the server
    fn learn<T>(&self, answer: &Result<T>) {
        match answer {
            Err(LibraryError::Unavailable(_)) => {
                let mut state = self.state();
                state.failed = Some(Instant::now());
                state.away.get_or_insert_default();
            }
            Err(LibraryError::SignedOut | LibraryError::NoAccess) => {
                self.shared.over.store(true, Ordering::Relaxed);
                *self.state() = State::default();
                // What can't be erased now is with the others: the oldest goes first
                let _ = erase(&self.shared.folder);
            }
            _ => *self.state() = State::default(),
        }
    }

    async fn ask<T: Serialize + DeserializeOwned>(
        &self,
        name: String,
        question: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let file = self.shared.folder.join("answers");
        let file = file.join(format!("{}.json", sha256(name.as_bytes())));
        let mut why = LibraryError::Unavailable("the server didn't answer".into());
        if !self.rests() {
            let answer = question.await;
            self.learn(&answer);
            match answer {
                Ok(answer) => {
                    let kept = Kept {
                        at: Timestamp::now(),
                        answer,
                    };
                    if let Ok(bytes) = serde_json::to_vec(&kept) {
                        self.keep(&file, &bytes);
                    }
                    return Ok(kept.answer);
                }
                Err(error @ LibraryError::Unavailable(_)) => why = error,
                Err(error) => return Err(error),
            }
        }
        let kept = fs::read(&file).ok();
        let kept = kept.and_then(|bytes| serde_json::from_slice::<Kept<T>>(&bytes).ok());
        let kept = kept.ok_or(why)?;
        if !self.only_kept {
            let away = &mut self.state().away;
            let away = away.get_or_insert_default();
            away.seen = away.seen.max(Some(kept.at));
        }
        Ok(kept.answer)
    }

    /// A change, which only the server makes
    async fn change<T>(&self, change: impl Future<Output = Result<T>>) -> Result<T> {
        if self.only_kept {
            return Err(LibraryError::Unsupported);
        }
        let changed = change.await;
        self.learn(&changed);
        changed
    }

    async fn file(&self, id: &str, form: Form) -> Result<Source> {
        let name = format!("{}.{}", sha256(id.as_bytes()), word(&form));
        let file = self.shared.folder.join("flights").join(name);
        // The log of a flight never changes
        if let Some(source) = read_file(&file) {
            return Ok(source);
        }
        if self.rests() {
            let why = "this flight wasn't opened here before";
            return Err(LibraryError::Unavailable(why.into()));
        }
        let source = self.shared.of.content(id, form).await;
        self.learn(&source);
        let source = source?;
        let mut bytes = source.name.replace('\n', " ").into_bytes();
        bytes.push(b'\n');
        bytes.extend_from_slice(&source.bytes);
        self.keep(&file, &bytes);
        Ok(source)
    }

    /// Without room on the disk, the library works as well: it is only slower
    fn keep(&self, file: &Path, bytes: &[u8]) {
        if !self.shared.over.load(Ordering::Relaxed) {
            let _ = write(file, bytes);
        }
        // It ended meanwhile
        if self.shared.over.load(Ordering::Relaxed) {
            let _ = erase(&self.shared.folder);
        }
    }
}

/// Its first line is the name it had
fn read_file(file: &Path) -> Option<Source> {
    let mut bytes = fs::read(file).ok()?;
    let end = bytes.iter().position(|byte| *byte == b'\n')?;
    let content = bytes.split_off(end + 1);
    bytes.pop();
    // Those opened lately are kept longer
    if let Ok(file) = fs::File::options().append(true).open(file) {
        let _ = file.set_modified(SystemTime::now());
    }
    Some(Source {
        name: String::from_utf8(bytes).ok()?,
        bytes: content,
    })
}

/// Whole or not at all
fn write(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);

    let folder = file.parent().ok_or(ErrorKind::InvalidInput)?;
    let mut make = fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(folder)?;
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let part = folder.join(format!("{}-{number}.part", std::process::id()));
    let written = fs::File::create(&part)
        .and_then(|mut part| part.write_all(bytes))
        .and_then(|()| fs::rename(&part, file));
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
}

/// Erases what was kept in a folder
pub fn erase(folder: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The files kept in a folder, with their dates and sizes
fn files(folder: &Path, found: &mut Vec<(SystemTime, u64, PathBuf)>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        match entry.metadata() {
            Ok(about) if about.is_dir() => files(&entry.path(), found),
            Ok(about) if about.is_file() => {
                let at = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                found.push((at, about.len(), entry.path()));
            }
            _ => {}
        }
    }
}

/// The bytes kept in a folder
pub fn size(folder: &Path) -> u64 {
    let mut found = Vec::new();
    files(folder, &mut found);
    found.iter().map(|(_, size, _)| size).sum()
}

/// Erases the oldest of what is kept in a folder, until it has this many bytes at most
pub fn trim(folder: &Path, most: u64) {
    let mut found = Vec::new();
    files(folder, &mut found);
    found.sort();
    let mut size: u64 = found.iter().map(|(_, size, _)| size).sum();
    for (_, bytes, file) in found {
        if size <= most {
            return;
        }
        if fs::remove_file(file).is_ok() {
            size -= bytes;
        }
    }
}

impl Library for KeptLibrary {
    fn info(&self) -> BoxFuture<'_, Result<LibraryInfo>> {
        Box::pin(self.ask("info".into(), self.shared.of.info()))
    }

    fn flights<'a>(
        &'a self,
        query: &'a Query,
        page: &'a Page,
    ) -> BoxFuture<'a, Result<FlightPage>> {
        let name = Params::default().query(query).page(page).encode();
        let question = self.shared.of.flights(query, page);
        Box::pin(self.ask(format!("flights?{name}"), question))
    }

    fn detail<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<FlightDetail>> {
        Box::pin(self.ask(format!("detail?{id}"), self.shared.of.detail(id)))
    }

    fn content<'a>(&'a self, id: &'a str, form: Form) -> BoxFuture<'a, Result<Source>> {
        Box::pin(self.file(id, form))
    }

    fn tags(&self) -> BoxFuture<'_, Result<Vec<TagCount>>> {
        Box::pin(self.ask("tags".into(), self.shared.of.tags()))
    }

    fn people(&self) -> BoxFuture<'_, Result<Vec<PersonCount>>> {
        Box::pin(self.ask("people".into(), self.shared.of.people()))
    }

    fn stats<'a>(&'a self, query: &'a Query) -> BoxFuture<'a, Result<Stats>> {
        let name = Params::default().query(query).encode();
        Box::pin(self.ask(format!("stats?{name}"), self.shared.of.stats(query)))
    }

    fn map<'a>(&'a self, query: &'a Query, view: MapView) -> BoxFuture<'a, Result<MapFlights>> {
        let name = Params::default().query(query).view(&view).encode();
        Box::pin(self.ask(format!("map?{name}"), self.shared.of.map(query, view)))
    }

    fn add(&self, flight: NewFlight) -> BoxFuture<'_, Result<Added>> {
        Box::pin(self.change(self.shared.of.add(flight)))
    }

    fn edit<'a>(&'a self, ids: &'a [String], edit: &'a Edit) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.change(self.shared.of.edit(ids, edit)))
    }

    fn delete<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.change(self.shared.of.delete(ids)))
    }

    fn restore<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.change(self.shared.of.restore(ids)))
    }

    fn purge<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.change(self.shared.of.purge(ids)))
    }

    fn equipment(&self) -> BoxFuture<'_, Result<Vec<Equipment>>> {
        Box::pin(self.ask("equipment".into(), self.shared.of.equipment()))
    }

    fn name_equipment<'a>(
        &'a self,
        kind: EquipmentKind,
        serial: &'a str,
        name: Option<&'a str>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.change(self.shared.of.name_equipment(kind, serial, name)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_files_go_first() {
        let folder = tempfile::tempdir().unwrap();
        for (name, age) in [("a/old", 30), ("a/b/new", 10), ("older", 60)] {
            let file = folder.path().join(name);
            write(&file, &[0; 100]).unwrap();
            let at = SystemTime::now() - Duration::from_secs(age);
            let file = fs::File::options().append(true).open(file).unwrap();
            file.set_modified(at).unwrap();
        }
        assert_eq!(size(folder.path()), 300);
        trim(folder.path(), 250);
        assert!(!folder.path().join("older").exists());
        trim(folder.path(), 100);
        assert!(folder.path().join("a/b/new").exists());
        assert_eq!(size(folder.path()), 100);
        erase(folder.path()).unwrap();
        assert!(erase(folder.path()).is_ok() && size(folder.path()) == 0);
    }
}
