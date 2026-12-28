//! What takes long in a library, off the UI thread: adding logs, copying, checking. One at a time,
//! with its progress, and a way to stop it.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use dronerefly_flight_log::Source;
use dronerefly_library::{Added, FlightRow, FlightState, LibraryError, NewFlight};

use super::session::refusal;
use super::shelf::Handle;
use crate::platform::files::{self, Given};

/// How far a work is, told by its thread and shown by the screen
pub struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
    /// How many flights the library has more, for its list to show them as they come
    more: AtomicUsize,
    /// The first of them that can play
    first: OnceLock<FlightRow>,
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
            more: AtomicUsize::new(0),
            first: OnceLock::new(),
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

    fn one_more(&self) {
        self.more.fetch_add(1, Ordering::Relaxed);
        self.ctx.request_repaint();
    }

    pub fn more(&self) -> usize {
        self.more.load(Ordering::Relaxed)
    }

    pub fn first(&self) -> Option<&FlightRow> {
        self.first.get()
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
    /// The addresses of those that come from the web, and their ids
    pub links: Vec<(String, String)>,
    pub added: usize,
    pub restored: usize,
    pub already_there: usize,
    /// Encrypted logs, kept until there is a key: their files
    pub waiting: Vec<String>,
    /// Kept too, but they can't be read: their files, and why
    pub failed: Vec<(String, String)>,
    /// Over what the library takes: another one may
    pub too_large: Vec<Given>,
    /// Not kept: their files, and why
    pub refused: Vec<(String, String)>,
    pub stopped: bool,
    /// Why it ended before the last file
    pub ended: Option<String>,
    /// The library has no room left
    pub full: bool,
    /// How many files that left, with the one it ended at
    pub left: usize,
    /// The files listed in full
    pub unfolded: bool,
}

/// Adds files to a library, one after the other, and those inside folders
pub async fn import(
    handle: Handle,
    name: String,
    given: Vec<Given>,
    progress: Arc<Progress>,
) -> Report {
    let mut report = Report {
        library: name,
        ..Report::default()
    };
    let all = files::inside(given, crate::home::may_be_a_log);
    for (index, file) in all.iter().enumerate() {
        let name = file.name();
        progress.at(&name);
        if !progress.tell(index, all.len()) {
            report.stopped = true;
            break;
        }
        files::breathe().await;
        match file.clone().read().await {
            Ok(source) => {
                let before = report.flights.len();
                add(&handle, file, source, &mut report, &progress).await;
                if report.flights.len() > before {
                    progress.one_more();
                }
            }
            Err(error) => report.refused.push((name, error)),
        }
        if report.ended.is_some() {
            report.left = all.len() - index;
            break;
        }
    }
    report
}

async fn add(
    handle: &Handle,
    file: &Given,
    source: Source,
    report: &mut Report,
    progress: &Progress,
) {
    let name = source.name.clone();
    match handle
        .library
        .add(NewFlight::new(source.name, source.bytes))
        .await
    {
        Ok(added) => {
            let row = added.row();
            report.flights.push(row.id.clone());
            if row.state == FlightState::Ready {
                progress.first.get_or_init(|| row.clone());
            }
            if let Some(link) = file.link() {
                report.links.push((link.to_owned(), row.id.clone()));
            }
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
            report.too_large.push(file.clone());
        }
        // The next ones would fail as well
        Err(error) => {
            report.full = matches!(error, LibraryError::Full);
            report.ended = Some(refusal(handle, &error));
        }
    }
}
