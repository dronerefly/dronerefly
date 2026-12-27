//! What takes long in a library, off the UI thread: adding logs, copying, checking. One at a time,
//! with its progress, and a way to stop it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dronerefly_flight_log::Source;
use dronerefly_library::{Added, FlightState, LibraryError, NewFlight};

use super::shelf::Handle;
use crate::platform::files;

/// How far a work is, told by its thread and shown by the screen
pub struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
    /// The file it is at
    file: Mutex<String>,
    stop: AtomicBool,
    ctx: egui::Context,
}

impl Progress {
    pub fn new(ctx: &egui::Context) -> Arc<Progress> {
        Arc::new(Progress {
            done: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
            file: Mutex::default(),
            stop: AtomicBool::new(false),
            ctx: ctx.clone(),
        })
    }

    /// Tells how many are done, of how many: false to stop
    pub fn tell(&self, done: usize, total: usize) -> bool {
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
        self.ctx.request_repaint();
        !self.stop.load(Ordering::Relaxed)
    }

    pub fn at(&self, file: &str) {
        let mut at = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        file.clone_into(&mut at);
    }

    pub fn shown(&self) -> (usize, usize, String) {
        let file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let count = |count: &AtomicUsize| count.load(Ordering::Relaxed);
        (count(&self.done), count(&self.total), file.clone())
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// What an import did
#[derive(Default)]
pub struct Report {
    /// The name of the library
    pub library: String,
    /// The ids of all the flights of these logs
    pub flights: Vec<String>,
    pub added: usize,
    pub restored: usize,
    pub already_there: usize,
    /// Encrypted logs, kept until there is a key: their files
    pub waiting: Vec<String>,
    /// Kept too, but they can't be read: their files, and why
    pub failed: Vec<(String, String)>,
    /// Over what the library takes: another one may
    pub too_large: Vec<PathBuf>,
    /// Not kept: their files, and why
    pub refused: Vec<(String, String)>,
    pub stopped: bool,
    /// Why it ended before the last file
    pub ended: Option<String>,
    /// The files listed in full
    pub unfolded: bool,
}

/// Adds files to a library, one after the other, and those inside folders
pub async fn import(
    handle: Handle,
    name: String,
    paths: Vec<PathBuf>,
    progress: Arc<Progress>,
) -> Report {
    let mut report = Report {
        library: name,
        ..Report::default()
    };
    let paths = files::inside(paths, crate::home::may_be_a_log);
    for (index, path) in paths.iter().enumerate() {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        progress.at(&name);
        if !progress.tell(index, paths.len()) {
            report.stopped = true;
            break;
        }
        match files::read(path.clone()).await {
            Ok(source) => add(&handle, path, source, &mut report).await,
            Err(error) => report.refused.push((name.into_owned(), error)),
        }
        if report.ended.is_some() {
            break;
        }
    }
    report
}

async fn add(handle: &Handle, path: &Path, source: Source, report: &mut Report) {
    let name = source.name.clone();
    match handle
        .library
        .add(NewFlight::new(source.name, source.bytes))
        .await
    {
        Ok(added) => {
            let row = added.row();
            report.flights.push(row.id.clone());
            match (&added, row.state) {
                (Added::AlreadyThere(_), _) => report.already_there += 1,
                (_, FlightState::Waiting) => report.waiting.push(name),
                (_, FlightState::Failed) => {
                    let why = row.error.clone().unwrap_or_default();
                    report.failed.push((name, why));
                }
                (Added::Restored(_), _) => report.restored += 1,
                (Added::New(_), _) => report.added += 1,
            }
        }
        Err(LibraryError::UnknownFormat) => {
            report.refused.push((name, "not a flight log".to_owned()));
        }
        Err(error @ LibraryError::TooLarge { .. }) => {
            report.refused.push((name, error.to_string()));
            report.too_large.push(path.to_owned());
        }
        // The next ones would fail as well
        Err(error) => report.ended = Some(error.to_string()),
    }
}

/// Reads again the logs that waited or failed, for a key set since or a better reader. How many
/// could be read.
pub async fn read_again(handle: Handle) -> Result<usize, LibraryError> {
    let Some(local) = &handle.local else {
        return Ok(0);
    };
    let library = local.library();
    let mut read = 0;
    for id in library.to_read_again()? {
        match library.read_again(&id).await {
            Ok(row) => read += usize::from(row.state == FlightState::Ready),
            // Erased since, or its file is missing: the check of the library tells which
            Err(LibraryError::NotFound(_)) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(read)
}
