//! The libraries of flights in the app: which ones there are, the one that is open, and what is asked
//! of it. Each question goes to a thread, and its answer comes back between two frames. The screens
//! are in the modules beside, and tell what the user wants with an [`Action`].

mod bar;
mod calendar;
mod cards;
mod limited;
mod list;
mod map;
mod nav;
mod overview;
mod panel;
mod screen;
pub mod settings;
mod shelf;
#[cfg(test)]
mod tests;
mod widths;
mod work;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, PoisonError, RwLock, Weak};
use std::time::Duration;

use dronerefly_flight_log::{
    KeychainError, KeychainProvider, Keychains, KeychainsRequest, NoKeychains, Source, TimeZones,
};
use dronerefly_flight_views::internal::jobs::{Ended, Jobs};
use dronerefly_flight_views::internal::widgets::Tone;
use dronerefly_library::{
    Added, Bounds, Check, Edit, EquipmentKind, FlightRow, Form, Library, LibraryError, MapFlights,
    MapView, NewFlight, Page, Query, Readers, Stats, MAX_PAGE,
};
use dronerefly_library_local::{
    backup_days, delete_library, is_library, move_library, recover, save_copy, LocalLibrary,
    Opening,
};
use serde::{Deserialize, Serialize};

pub use bar::{back_button, sidebar_button};
use map::Atlas;
pub use screen::{sidebar, ui, Look};
pub use shelf::{title, Handle, Shelf};
use shelf::{Facts, Found, Row};
pub use widths::{Part, Widths};
use work::{Progress, Report};

use crate::flights::Failed;
use crate::platform::files;

/// What is kept between launches
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub places: Vec<Place>,
    pub current: usize,
    /// The flights beside the player
    pub sidebar: bool,
    pub widths: Widths,
    pub view: LibraryView,
    /// The map of the flights is aerial imagery
    pub satellite: bool,
}

/// How the library shows its flights
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryView {
    #[default]
    List,
    /// Their totals
    Overview,
    Map,
}

/// Where a library is
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// As it was called when it was last open
    pub name: String,
    pub path: PathBuf,
    /// Where it was being moved when the app stopped: it is in one or the other
    pub moving_to: Option<PathBuf>,
}

/// The library that is current
pub enum State {
    Opening,
    Open(Box<Shelf>),
    /// It didn't open: why, and the days of its backups when it is damaged
    Closed(LibraryError, Vec<jiff::civil::Date>),
    /// Being moved or repaired
    Away,
}

/// What a screen asks for
#[derive(Debug, Clone)]
pub enum Action {
    Show(LibraryView),
    /// The map of the flights is aerial imagery, or not
    Satellite(bool),
    /// The flights that took off there are listed beside the map, and this one is chosen
    Here(Bounds, Option<String>),
    /// An edge between two parts was moved
    KeepWidths,
    /// Opens a flight in the player
    Open(String),
    /// From the player to the library, as it was left
    ShowLibrary,
    /// Shows or hides the flights beside the player
    ToggleSidebar,
    Edit(Vec<String>, Edit),
    /// To the trash, or for good in a library without one, once confirmed
    Delete(Vec<String>),
    Restore(Vec<String>),
    /// For good, once confirmed
    Purge(Vec<String>),
    /// All the trash
    EmptyTrash,
    Name(EquipmentKind, String, String),
    PickLogs,
    /// The library at this place in the list
    Switch(usize),
    /// Opens again the one that didn't
    Retry,
    /// Though another computer has it open
    TakeOver,
    Repair,
    New,
    OpenFolder,
    SetKey,
    Settings,
    // Of the settings, on the library that is open
    Rename(String),
    ShowFolder(PathBuf),
    SaveCopy,
    Move,
    Check,
    Adopt(Vec<String>),
    Measure,
    /// Takes a library off the list, once confirmed: its folder stays
    Unlink(usize),
    /// The one that is open, off the list and off the disk, once confirmed
    DeleteLibrary,
}

/// What the libraries ask of the app
pub enum Asked {
    Open(Handle, FlightRow),
    Toast(String, Tone),
    /// Flights went to the trash: the way back is offered
    Trashed(Vec<String>),
    /// The open log is this flight of the library
    Known(FlightRow),
    KeyPage,
    LibrariesPage,
    /// The log given for this load is this flight, of this opening of a library
    Added(u64, u64, Handle, Box<FlightRow>),
    /// It couldn't be added
    Refused(u64, Failed),
    ShowLibrary,
    /// What is kept between launches changed
    Save,
}

/// What a folder is asked for
#[derive(Clone, Copy)]
enum For {
    Opening,
    NewPlace,
    Copy,
    Move,
}

enum Done {
    Opened(
        u64,
        PathBuf,
        Result<Arc<LocalLibrary>, LibraryError>,
        Vec<jiff::civil::Date>,
    ),
    Found(u64, u64, bool, Result<Found, LibraryError>),
    Facts(u64, Result<Facts, LibraryError>),
    Stats(u64, u64, Box<Result<Stats, LibraryError>>),
    Mapped(u64, MapView, Result<MapFlights, LibraryError>),
    Here(
        u64,
        u64,
        Bounds,
        Option<String>,
        Result<Found, LibraryError>,
    ),
    Changed(u64, Result<(), LibraryError>),
    Trashed(u64, Vec<String>, Result<(), LibraryError>),
    ReadAgain(u64, Result<usize, LibraryError>),
    Known(u64, Option<Box<FlightRow>>),
    /// A log given to be opened, for this load, and its name
    Added(u64, u64, String, Handle, Box<Result<Added, LibraryError>>),
    Picked(Vec<PathBuf>),
    Folder(For, Option<PathBuf>),
    Size(u64, Result<u64, LibraryError>),
    // The ends of the works
    Imported(u64, Report),
    Copied(Result<(PathBuf, usize), LibraryError>),
    Moved(
        u64,
        PathBuf,
        PathBuf,
        Result<Arc<LocalLibrary>, LibraryError>,
    ),
    Repaired(
        u64,
        PathBuf,
        Result<(Arc<LocalLibrary>, usize), LibraryError>,
    ),
    /// The library that was in this folder
    Deleted(PathBuf, Result<(), LibraryError>),
    Checked(u64, Result<Check, LibraryError>),
    Adopted(u64, Result<usize, LibraryError>),
    /// A work that panicked
    Broken(String),
}

/// What takes long and is going on
pub struct Work {
    what: String,
    progress: Arc<Progress>,
}

/// Something that is asked before it is done
struct Confirm {
    title: String,
    text: String,
    button: &'static str,
    yes: Confirmed,
}

#[derive(Clone)]
enum Confirmed {
    Delete(Vec<String>),
    Purge(Vec<String>),
    /// The library in this folder, off the list
    Unlink(PathBuf),
    /// The library in this folder
    Library(PathBuf),
}

/// A library being named, new or not
struct NewLibrary {
    name: String,
    /// The folder it goes in, the app's own when none
    folder: Option<PathBuf>,
    focus: bool,
}

/// What the settings show of the library that is open
#[derive(Default)]
pub struct Shown {
    serial: u64,
    size: Option<u64>,
    measuring: bool,
    check: Option<Check>,
    name: Option<String>,
    /// That it couldn't be backed up was told
    backup_told: bool,
}

/// The keychains of the encrypted logs, from the key set last
struct CurrentKey(RwLock<Arc<dyn KeychainProvider>>);

impl KeychainProvider for CurrentKey {
    fn fetch<'a>(
        &'a self,
        requests: &'a [KeychainsRequest],
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Keychains, KeychainError>> + Send + 'a>,
    > {
        let provider = self.0.read().unwrap_or_else(PoisonError::into_inner);
        let provider = Arc::clone(&provider);
        Box::pin(async move { provider.fetch(requests).await })
    }
}

pub struct Libraries {
    pub kept: Kept,
    pub state: State,
    /// The library is on the screen, rather than the flight
    pub shown: bool,
    pub asked: Vec<Asked>,
    /// What is made of the one open when it must look like a service's
    limits: Option<(dronerefly_library::Features, dronerefly_library::Rights)>,
    /// Where the app keeps the libraries it makes: not the user's own in a test nor a capture
    folder: Option<PathBuf>,
    /// Goes up at each opening
    serial: u64,
    /// The libraries that jobs may still hold: one is opened once
    held: Vec<(PathBuf, Weak<LocalLibrary>)>,
    key: Arc<CurrentKey>,
    /// Whether the logs that wait are to be read again: a key was set, or a library was opened
    read_again: bool,
    /// The key was looked for: set or not
    key_known: bool,
    pub work: Option<Work>,
    report: Option<Report>,
    confirm: Option<Confirm>,
    new: Option<NewLibrary>,
    /// Files to add once the library is open
    given: Vec<PathBuf>,
    settings: Shown,
    /// The open log was looked for in the library of this opening
    looked_for: Option<u64>,
    /// The height that the card of the work or of the import takes at the bottom of the window
    pub card: f32,
    /// What a capture shows
    pub first: First,
    pub atlas: Atlas,
    jobs: Jobs<Done>,
    ctx: egui::Context,
}

/// Whether logs can be added to the current library
#[derive(Debug, PartialEq)]
pub enum Takes {
    Now,
    /// Once it is open
    Soon,
    /// And why
    No(String),
}

/// What a capture does once the library is open
#[derive(Default)]
pub struct First {
    pub import: Option<PathBuf>,
    /// How many flights are chosen
    pub choose: usize,
    /// The first aircraft and the first battery are ticked
    pub tick: bool,
    /// The first one is opened
    pub play: bool,
}

/// The library made at the first launch
const FIRST: &str = "My flights";

impl Libraries {
    /// The libraries of the user, the last one being opened
    pub fn new(ctx: &egui::Context, kept: Kept) -> Libraries {
        let mut libraries = Libraries::closed(ctx, kept);
        let folder = libraries_folder();
        libraries.folder.clone_from(&folder);
        if libraries.kept.places.is_empty() {
            // None at the first launch, or when what the app keeps was lost: those are still there
            if let Some(folder) = &folder {
                libraries.kept.places = found_in(folder);
                if libraries.kept.places.is_empty() {
                    libraries.kept.places = vec![Place {
                        name: FIRST.into(),
                        path: folder.join(FIRST),
                        moving_to: None,
                    }];
                }
            }
        }
        let own = folder.map(|folder| folder.join(FIRST));
        let last = libraries.kept.places.len().max(1) - 1;
        libraries.kept.current = libraries.kept.current.min(last);
        if let Some(place) = libraries.kept.places.get(libraries.kept.current) {
            let create = own.as_ref() == Some(&place.path) && !place.path.exists();
            libraries.open(false, create.then(|| place.name.clone()));
            libraries.asked.push(Asked::Save);
        }
        libraries
    }

    /// One library alone, in a folder where it is made if need be: for the captures
    pub fn only(ctx: &egui::Context, path: PathBuf) -> Libraries {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let place = Place {
            name: name.into_owned(),
            path: path.clone(),
            moving_to: None,
        };
        let kept = Kept {
            places: vec![place],
            ..Kept::default()
        };
        let mut libraries = Libraries::closed(ctx, kept);
        libraries.folder = path.parent().map(Path::to_owned);
        let words = |name: &str| {
            let words = std::env::var(name).ok()?;
            Some(words.split(',').map(str::to_owned).collect::<Vec<_>>())
        };
        if let Some(has) = words("VIEWER_LIBRARY_HAS") {
            let can = words("VIEWER_LIBRARY_CAN").unwrap_or_default();
            libraries.limits = Some((has.into(), can.into()));
        }
        let create = (!is_library(&path)).then(|| FIRST.to_owned());
        libraries.open(false, create);
        libraries
    }

    /// Without any library
    pub fn closed(ctx: &egui::Context, kept: Kept) -> Libraries {
        Libraries {
            shown: !kept.places.is_empty(),
            kept,
            state: State::Away,
            asked: Vec::new(),
            limits: None,
            folder: None,
            serial: 0,
            held: Vec::new(),
            key: Arc::new(CurrentKey(RwLock::new(Arc::new(NoKeychains)))),
            read_again: false,
            key_known: false,
            work: None,
            report: None,
            confirm: None,
            new: None,
            given: Vec::new(),
            settings: Shown::default(),
            looked_for: None,
            card: 0.0,
            first: First::default(),
            atlas: Atlas::default(),
            jobs: Jobs::new(ctx),
            ctx: ctx.clone(),
        }
    }

    /// Whether the app has libraries at all
    pub fn any(&self) -> bool {
        !self.kept.places.is_empty()
    }

    pub fn shelf(&self) -> Option<&Shelf> {
        match &self.state {
            State::Open(shelf) => Some(shelf),
            _ => None,
        }
    }

    pub fn shelf_mut(&mut self) -> Option<&mut Shelf> {
        match &mut self.state {
            State::Open(shelf) => Some(shelf),
            _ => None,
        }
    }

    /// The name of the current library
    pub fn name(&self) -> &str {
        let place = self.kept.places.get(self.kept.current);
        place.map_or("Library", |place| &place.name)
    }

    /// Whether flights can be added to the library that is open
    pub fn can_add(&self) -> bool {
        self.shelf().is_some_and(|shelf| shelf.can().add)
    }

    pub fn is_busy(&self) -> bool {
        self.jobs.is_busy()
    }

    /// The key of the encrypted logs changed, or there is none
    pub fn set_key(&mut self, keychains: Arc<dyn KeychainProvider>) {
        *self.key.0.write().unwrap_or_else(PoisonError::into_inner) = keychains;
        self.read_again = true;
        self.key_known = true;
    }

    fn opening(&self, take: bool) -> impl FnOnce() -> Opening + Send + 'static {
        let key = self.key.clone();
        move || Opening {
            computer: computer().to_owned(),
            take,
            readers: Readers {
                keychains: key,
                time_zones: Some(TimeZones::bundled()),
            },
        }
    }

    /// Opens the current library, made first with the name given
    fn open(&mut self, take: bool, create: Option<String>) {
        self.close();
        let Some(place) = self.kept.places.get(self.kept.current).cloned() else {
            return;
        };
        self.state = State::Opening;
        let (serial, opening) = (self.serial, self.opening(take));
        let held = |path: &Path| {
            let held = self.held.iter().find(|(held, _)| held == path);
            held.and_then(|(_, library)| library.upgrade())
        };
        let held = held(&place.path);
        self.jobs.spawn(async move {
            if let Some(library) = held {
                return Done::Opened(serial, place.path, Ok(library), Vec::new());
            }
            let opening = opening();
            let mut path = place.path;
            let mut opened = match create {
                Some(name) => LocalLibrary::create(&path, &name, &opening),
                None => LocalLibrary::open(&path, &opening),
            };
            // The app stopped while it was moved: it is whole in one place or the other
            if let (Err(LibraryError::Unavailable(_)), Some(to)) = (&opened, place.moving_to) {
                if let Ok(library) = LocalLibrary::open(&to, &opening) {
                    (path, opened) = (to, Ok(library));
                }
            }
            let backups = match &opened {
                Err(LibraryError::Damaged(_)) => backup_days(&path).unwrap_or_default(),
                _ => Vec::new(),
            };
            Done::Opened(serial, path, opened.map(Arc::new), backups)
        });
    }

    /// Keeps what was typed, then lets the current library go
    fn close(&mut self) {
        self.keep_typed();
        self.serial += 1;
        self.state = State::Away;
        self.settings = Shown {
            serial: self.serial,
            ..Shown::default()
        };
    }

    /// Keeps what was typed of the flight shown
    pub fn keep_typed(&mut self) {
        let Some(shelf) = self.shelf_mut() else {
            return;
        };
        if let Some(edit) = shelf.draft.take() {
            let id = shelf.draft.id.clone();
            self.edit(vec![id], edit);
        }
    }

    /// The app ends: what was typed is kept before it does, and the library is closed
    pub fn end(&mut self) {
        if let Some(work) = &self.work {
            work.progress.stop();
        }
        if let Some(shelf) = self.shelf_mut() {
            if let Some(edit) = shelf.draft.take() {
                let (library, id) = (shelf.handle.library.clone(), shelf.draft.id.clone());
                let _ = pollster::block_on(library.edit(&[id], &edit));
            }
        }
        self.state = State::Away;
    }

    /// Asks the library something, whose answer comes back with the serial of its opening
    fn ask<F>(&mut self, question: impl FnOnce(Handle, u64) -> F)
    where
        F: std::future::Future<Output = Done> + Send + 'static,
    {
        let Some(shelf) = self.shelf() else {
            return;
        };
        let question = question(shelf.handle.clone(), shelf.serial);
        self.jobs.spawn(question);
    }

    fn edit(&mut self, ids: Vec<String>, edit: Edit) {
        self.ask(|handle, serial| async move {
            Done::Changed(serial, handle.library.edit(&ids, &edit).await)
        });
    }

    /// Asks for the flights again, as many as are there, and for the lists beside
    fn refresh(&mut self) {
        let Some(shelf) = self.shelf_mut() else {
            return;
        };
        shelf.changed = true;
        self.ask(
            |handle, serial| async move { Done::Facts(serial, facts(&*handle.library).await) },
        );
    }

    /// Asks for the flights the list misses
    fn ask_flights(&mut self) {
        let Some(shelf) = self.shelf_mut() else {
            return;
        };
        let more = !shelf.asking && shelf.next.is_some() && shelf.wanted > shelf.rows.len();
        if !shelf.changed && !more {
            return;
        }
        let after = match shelf.changed {
            true => None,
            false => shelf.next.clone(),
        };
        let there = if after.is_some() { shelf.rows.len() } else { 0 };
        shelf.stats_old |= shelf.changed;
        shelf.map.old |= shelf.changed;
        shelf.changed = false;
        shelf.asking = true;
        shelf.asked += 1;
        let (asked, wanted) = (shelf.asked, shelf.wanted - there.min(shelf.wanted));
        let (query, page) = shelf.question();
        self.ask(|handle, serial| async move {
            let append = after.is_some();
            let page = Page { after, ..page };
            let found = flights(&*handle.library, &query, page, wanted).await;
            Done::Found(serial, asked, append, found)
        });
    }

    /// Asks for the totals, when they are shown and the flights aren't those they are of any more
    fn ask_stats(&mut self) {
        let wanted = self.kept.view;
        let Some(shelf) = self.shelf_mut() else {
            return;
        };
        if !shelf.stats_old || shelf.view(wanted) != LibraryView::Overview {
            return;
        }
        shelf.stats_old = false;
        shelf.stats_asked += 1;
        let asked = shelf.stats_asked;
        let (query, _) = shelf.question();
        self.ask(|handle, serial| async move {
            Done::Stats(serial, asked, Box::new(handle.library.stats(&query).await))
        });
    }

    /// Asks for what comes in view of the map, when it is shown
    fn ask_map(&mut self) {
        let wanted = self.kept.view;
        let State::Open(shelf) = &mut self.state else {
            return;
        };
        if shelf.view(wanted) != LibraryView::Map {
            return;
        }
        let old = shelf.map.old;
        let Some(view) = shelf.map.question(&self.atlas) else {
            return;
        };
        let here = shelf.map.here.as_ref().filter(|_| old);
        let here = here.map(|here| here.bounds);
        let (query, _) = shelf.question();
        self.ask(|handle, serial| async move {
            Done::Mapped(serial, view, handle.library.map(&query, view).await)
        });
        if let Some(bounds) = here {
            self.ask_here(bounds, None);
        }
    }

    /// Asks for the flights that fit and took off there
    fn ask_here(&mut self, bounds: Bounds, choose: Option<String>) {
        let Some(shelf) = self.shelf_mut() else {
            return;
        };
        shelf.map.here_asked += 1;
        let asked = shelf.map.here_asked;
        let (query, _) = shelf.question();
        let query = Query {
            bounds: Some(bounds),
            ..query
        };
        self.ask(|handle, serial| async move {
            let most = MAX_PAGE as usize;
            let found = flights(&*handle.library, &query, Page::default(), most).await;
            Done::Here(serial, asked, bounds, choose, found)
        });
    }

    /// Whether the tiles of the map on the screen are on their way
    pub fn is_loading_map(&self) -> bool {
        let shelf = self.shelf().filter(|_| self.shown);
        let map = LibraryView::Map;
        shelf.is_some_and(|shelf| shelf.view(self.kept.view) == map && shelf.map.is_drawn())
            && self.atlas.is_loading()
    }

    pub fn show(&mut self, view: LibraryView) {
        self.kept.view = view;
        self.asked.push(Asked::Save);
    }

    /// Starts what takes long, unless something else is going on
    fn start<F>(&mut self, what: String, work: impl FnOnce(Arc<Progress>) -> F) -> bool
    where
        F: std::future::Future<Output = Done> + Send + 'static,
    {
        if let Some(work) = &self.work {
            let busy = format!("{}: wait for its end, or stop it.", work.what);
            self.asked.push(Asked::Toast(busy, Tone::Warning));
            return false;
        }
        let progress = Progress::new(&self.ctx);
        self.jobs.spawn_or(work(progress.clone()), Done::Broken);
        self.work = Some(Work { what, progress });
        true
    }

    pub fn takes(&self) -> Takes {
        let name = self.name();
        match &self.state {
            State::Opening | State::Away => Takes::Soon,
            // What it can do comes with the rest of what it tells
            State::Open(shelf) if shelf.facts.info.is_none() => Takes::Soon,
            State::Open(shelf) if shelf.can().add => Takes::Now,
            State::Open(_) => Takes::No(format!(
                "{name} takes no new flights. Choose another library first."
            )),
            State::Closed(..) => Takes::No(format!(
                "Logs are kept in {name}, which isn't open. Open it again, or choose another \
                 library first."
            )),
        }
    }

    /// Adds files, and those inside folders, to the current library
    pub fn import(&mut self, paths: Vec<PathBuf>) {
        match self.takes() {
            Takes::Now => {}
            Takes::Soon => return self.given.extend(paths),
            Takes::No(why) => return self.toast(why, Tone::Error),
        }
        let Some(shelf) = self.shelf() else {
            return;
        };
        let (handle, serial, name) = (shelf.handle.clone(), shelf.serial, self.name().to_owned());
        let started = self.start(format!("Adding to {name}"), |progress| async move {
            Done::Imported(serial, work::import(handle, name, paths, progress).await)
        });
        if started {
            self.report = None;
        }
    }

    /// Adds a log that is being opened by this load, which goes on with its flight
    pub fn add(&mut self, load: u64, log: Source) {
        self.ask(|handle, serial| async move {
            let name = log.name.clone();
            let new = NewFlight::new(log.name, log.bytes);
            let added = handle.library.add(new).await;
            Done::Added(serial, load, name, handle, Box::new(added))
        });
    }

    fn added(
        &mut self,
        serial: u64,
        load: u64,
        name: String,
        handle: Handle,
        added: Result<Added, LibraryError>,
    ) {
        let added = match added {
            Ok(added) => added,
            Err(LibraryError::UnknownFormat) => {
                let why = Failed::UnknownFormat(name);
                return self.asked.push(Asked::Refused(load, why));
            }
            Err(error) => {
                let why = Failed::Other(sentence(&error));
                return self.asked.push(Asked::Refused(load, why));
            }
        };
        let row = added.row().clone();
        if self.is_current(serial) {
            if !matches!(added, Added::AlreadyThere(_)) {
                self.toast(format!("Added to {}.", self.name()), Tone::Neutral);
            }
            if let Some(shelf) = self.shelf_mut() {
                shelf.choose(&row.id);
            }
            self.refresh();
            self.tell_backup();
        }
        let flight = Asked::Added(load, serial, handle, Box::new(row));
        self.asked.push(flight);
    }

    /// Looks for the open log in the library that is open, once for each
    pub fn look_for(&mut self, log: &Arc<Source>) {
        let serial = self.serial;
        if self.shelf().is_none() || self.looked_for == Some(serial) {
            return;
        }
        self.looked_for = Some(serial);
        let log = log.clone();
        self.ask(|handle, serial| async move {
            let id = dronerefly_flight_log::log_id(&log.bytes);
            let found = handle.library.detail(&id).await.ok();
            let shown = found.filter(|detail| detail.row.deleted_at.is_none());
            Done::Known(serial, shown.map(|detail| Box::new(detail.row)))
        });
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Another log is open: it wasn't looked for yet
    pub fn forget_log(&mut self) {
        self.looked_for = None;
    }

    /// Between two frames: what ended, and what the list needs
    pub fn logic(&mut self) {
        for ended in self.jobs.poll() {
            self.ended(ended);
        }
        if self.read_again && self.key_known && self.shelf().is_some() {
            self.read_again = false;
            self.ask(|handle, serial| async move {
                Done::ReadAgain(serial, work::read_again(handle).await)
            });
        }
        if let Some((id, edit)) = self.shelf_mut().and_then(Shelf::follow) {
            self.edit(vec![id], edit);
        }
        if !self.given.is_empty() && self.work.is_none() && self.takes() == Takes::Now {
            let given = std::mem::take(&mut self.given);
            self.import(given);
        }
        self.ask_flights();
        self.ask_stats();
        self.ask_map();
        self.do_first();
    }

    /// What a capture asks for, once the flights are there
    fn do_first(&mut self) {
        let ready = |shelf: &Shelf| !shelf.asking && !shelf.changed && shelf.facts.info.is_some();
        if self.work.is_some() || !self.shelf().is_some_and(ready) {
            return;
        }
        if let Some(path) = self.first.import.take() {
            return self.import(vec![path]);
        }
        let tick = std::mem::take(&mut self.first.tick);
        let (choose, play) = (
            std::mem::take(&mut self.first.choose),
            std::mem::take(&mut self.first.play),
        );
        let Some(shelf) = self.shelf_mut() else {
            return;
        };
        if tick {
            for kind in [EquipmentKind::Aircraft, EquipmentKind::Battery] {
                let mut all = shelf.facts.equipment.iter();
                let first = all.find(|e| e.kind == kind).map(|e| e.serial.clone());
                match kind {
                    EquipmentKind::Aircraft => shelf.query.aircraft.extend(first),
                    EquipmentKind::Battery => shelf.query.batteries.extend(first),
                }
            }
            shelf.filter();
        }
        for index in 0..choose.min(shelf.rows.len()) {
            let id = shelf.rows[index].flight.id.clone();
            match index {
                0 => shelf.choose(&id),
                _ => shelf.toggle(&id),
            }
        }
        if let Some(row) = shelf.rows.first().filter(|_| play) {
            let id = row.flight.id.clone();
            self.act(Action::Open(id));
        }
    }

    fn is_current(&self, serial: u64) -> bool {
        self.shelf().is_some_and(|shelf| shelf.serial == serial)
    }

    fn toast(&mut self, message: impl Into<String>, tone: Tone) {
        self.asked.push(Asked::Toast(message.into(), tone));
    }

    /// A library that broke while it was open is closed, and offers to be repaired
    fn failed(&mut self, error: LibraryError) {
        match error {
            LibraryError::Damaged(_) => {
                self.toast(sentence(&error), Tone::Error);
                self.open(false, None);
            }
            error => self.toast(sentence(&error), Tone::Error),
        }
    }

    fn opened(&mut self, path: PathBuf, library: Arc<LocalLibrary>) {
        self.held.retain(|(_, library)| library.strong_count() > 0);
        if !self.held.iter().any(|(held, _)| *held == path) {
            self.held.push((path.clone(), Arc::downgrade(&library)));
        }
        if let Some(place) = self.kept.places.get_mut(self.kept.current) {
            place.path = path;
            place.moving_to = None;
        }
        let mut handle = Handle::of(library);
        if let Some((has, can)) = self.limits {
            handle = Handle {
                library: Arc::new(limited::Limited {
                    of: handle.library,
                    has,
                    can,
                }),
                local: None,
            };
        }
        self.state = State::Open(Box::new(Shelf::new(self.serial, handle)));
        self.read_again = true;
        self.asked.push(Asked::Save);
        self.refresh();
    }

    fn ended(&mut self, ended: Ended<Done>) {
        let done = match ended {
            Ok(done) => done,
            Err(error) => {
                if let Some(shelf) = self.shelf_mut() {
                    shelf.asking = false;
                }
                return self.toast(error, Tone::Error);
            }
        };
        match done {
            Done::Opened(serial, path, opened, backups) => {
                if serial != self.serial {
                    return;
                }
                match opened {
                    Ok(library) => self.opened(path, library),
                    Err(error) => self.state = State::Closed(error, backups),
                }
            }
            Done::Found(serial, asked, after, found) => {
                let shelf = self.shelf_mut().filter(|shelf| shelf.serial == serial);
                let Some(shelf) = shelf.filter(|shelf| shelf.asked == asked) else {
                    return;
                };
                shelf.asking = false;
                match found {
                    Ok(found) => shelf.found(found, after),
                    Err(error) => {
                        // Not asked again and again
                        shelf.wanted = 0;
                        self.failed(error);
                    }
                }
            }
            Done::Facts(serial, facts) if self.is_current(serial) => match facts {
                Ok(facts) => {
                    let name = facts.info.as_ref().map(|info| info.name.clone());
                    let place = self.kept.places.get_mut(self.kept.current);
                    if let (Some(name), Some(place)) = (name, place) {
                        if place.name != name {
                            place.name = name;
                            self.asked.push(Asked::Save);
                        }
                    }
                    if let Some(shelf) = self.shelf_mut() {
                        shelf.facts = facts;
                    }
                }
                Err(error) => self.failed(error),
            },
            Done::Stats(serial, asked, stats) => {
                let shelf = self.shelf_mut().filter(|shelf| shelf.serial == serial);
                let Some(shelf) = shelf.filter(|shelf| shelf.stats_asked == asked) else {
                    return;
                };
                match *stats {
                    Ok(stats) => shelf.stats = Some(stats),
                    Err(error) => {
                        // Not those of other filters
                        shelf.stats = None;
                        self.failed(error);
                    }
                }
            }
            Done::Mapped(serial, view, found) => {
                let State::Open(shelf) = &mut self.state else {
                    return;
                };
                if shelf.serial != serial {
                    return;
                }
                let (found, error) = match found {
                    Ok(found) => (Some(found), None),
                    Err(error) => (None, Some(error)),
                };
                let (atlas, satellite) = (&mut self.atlas, self.kept.satellite);
                (shelf.map).found(view, found, atlas, satellite, &self.ctx);
                if let Some(error) = error {
                    self.failed(error);
                }
            }
            Done::Here(serial, asked, bounds, choose, found) => {
                let shelf = self.shelf_mut().filter(|shelf| shelf.serial == serial);
                let shelf = shelf.filter(|shelf| shelf.map.here_asked == asked);
                match (shelf, found) {
                    (Some(shelf), Ok(found)) => shelf.found_here(bounds, choose, found),
                    (_, Ok(_)) => {}
                    (_, Err(error)) => self.failed(error),
                }
            }
            Done::Changed(serial, changed) => {
                if let Err(error) = changed {
                    self.failed(error);
                }
                if self.is_current(serial) {
                    self.refresh();
                }
                self.tell_backup();
            }
            Done::Trashed(serial, ids, trashed) => {
                match trashed {
                    Ok(()) if self.is_current(serial) => self.asked.push(Asked::Trashed(ids)),
                    Ok(()) => {}
                    Err(error) => self.failed(error),
                }
                self.refresh();
                self.tell_backup();
            }
            Done::ReadAgain(serial, read) if self.is_current(serial) => match read {
                Ok(0) => {}
                Ok(read) => {
                    let flights = count(read, "flight");
                    self.toast(format!("{flights} could now be read."), Tone::Neutral);
                    self.refresh();
                }
                Err(error) => self.failed(error),
            },
            Done::Known(serial, row) if self.is_current(serial) => {
                if let Some(row) = row {
                    self.asked.push(Asked::Known(*row));
                }
            }
            Done::Picked(files) => {
                if !files.is_empty() {
                    self.import(files);
                }
            }
            Done::Folder(what, Some(folder)) => self.folder(what, folder),
            Done::Size(serial, size) if serial == self.settings.serial => {
                self.settings.measuring = false;
                self.settings.size = size.ok();
            }
            Done::Added(serial, load, name, handle, added) => {
                self.added(serial, load, name, handle, *added);
            }
            Done::Imported(serial, report) => {
                self.work = None;
                self.imported(serial, report);
            }
            Done::Copied(copied) => {
                self.work = None;
                match copied {
                    Ok((to, 0)) => {
                        self.toast(format!("Copied to {}.", to.display()), Tone::Neutral);
                    }
                    Ok((to, missing)) => {
                        let files = count(missing, "file");
                        let to = to.display();
                        self.toast(
                            format!("Copied to {to}, without {files} missing from the library."),
                            Tone::Warning,
                        );
                    }
                    Err(LibraryError::Stopped) => {}
                    Err(error) => self.failed(error),
                }
            }
            Done::Moved(serial, from, to, moved) => {
                self.work = None;
                let place = self.kept.places.iter_mut().find(|place| place.path == from);
                let is_moved = moved.is_ok();
                if let Some(place) = place {
                    place.moving_to = None;
                    if is_moved {
                        place.path.clone_from(&to);
                    }
                }
                self.asked.push(Asked::Save);
                if let Err(error) = &moved {
                    if *error != LibraryError::Stopped {
                        self.toast(sentence(error), Tone::Error);
                    }
                }
                if serial == self.serial {
                    match moved {
                        Ok(library) => self.opened(to, library),
                        Err(_) => self.open(false, None),
                    }
                }
            }
            Done::Deleted(path, deleted) => {
                self.work = None;
                let place = self.kept.places.iter().position(|place| place.path == path);
                let Some(index) = place else {
                    return;
                };
                match deleted {
                    Ok(()) => {
                        let name = self.take_off(index);
                        self.toast(format!("{name} deleted."), Tone::Neutral);
                    }
                    Err(error) => {
                        self.toast(sentence(&error), Tone::Error);
                        if index == self.kept.current {
                            self.open(false, None);
                        }
                    }
                }
            }
            Done::Repaired(serial, path, repaired) => {
                self.work = None;
                let current = serial == self.serial;
                match repaired {
                    Ok((library, added)) => {
                        let message = match added {
                            0 => "The library is repaired.".to_owned(),
                            added => format!(
                                "The library is repaired. {} came back from the logs, without \
                                 names, tags nor notes.",
                                count(added, "flight")
                            ),
                        };
                        self.toast(message, Tone::Neutral);
                        if current {
                            self.opened(path, library);
                        }
                    }
                    Err(error) => {
                        if error != LibraryError::Stopped {
                            self.toast(sentence(&error), Tone::Error);
                        }
                        if current {
                            self.open(false, None);
                        }
                    }
                }
            }
            Done::Checked(serial, check) => {
                self.work = None;
                match check {
                    Ok(check) if serial == self.settings.serial => {
                        self.settings.check = Some(check);
                    }
                    Ok(_) | Err(LibraryError::Stopped) => {}
                    Err(error) => self.failed(error),
                }
            }
            Done::Adopted(serial, added) => {
                self.work = None;
                if serial == self.settings.serial {
                    self.settings.check = None;
                }
                match added {
                    Ok(added) => {
                        self.toast(format!("{} added.", count(added, "flight")), Tone::Neutral);
                    }
                    Err(LibraryError::Stopped) => {}
                    Err(error) => self.failed(error),
                }
                self.refresh();
            }
            Done::Broken(error) => {
                self.work = None;
                self.toast(error, Tone::Error);
                if matches!(self.state, State::Away) {
                    self.open(false, None);
                }
            }
            // Of a library that is no longer current, or nothing chosen
            Done::Facts(..)
            | Done::ReadAgain(..)
            | Done::Known(..)
            | Done::Folder(_, None)
            | Done::Size(..) => {}
        }
    }

    /// The last change had no backup before it: it was made all the same, and that is told once
    fn tell_backup(&mut self) {
        let error = self
            .shelf()
            .and_then(|shelf| shelf.handle.local.as_ref()?.backup_error());
        if let Some(error) = error.filter(|_| !self.settings.backup_told) {
            self.settings.backup_told = true;
            let why = sentence(&error);
            self.toast(
                format!("The library couldn't be backed up today. {why}"),
                Tone::Warning,
            );
        }
    }

    fn imported(&mut self, serial: u64, report: Report) {
        if self.is_current(serial) {
            if let (Some(shelf), [id]) = (self.shelf_mut(), &report.flights[..]) {
                shelf.choose(id);
            }
            self.refresh();
            self.tell_backup();
        }
        self.report = Some(report);
    }

    /// A folder was chosen
    fn folder(&mut self, what: For, folder: PathBuf) {
        let name = self.name().to_owned();
        match what {
            For::NewPlace => {
                if let Some(new) = &mut self.new {
                    new.folder = Some(folder);
                }
            }
            For::Opening => {
                if let Some(there) = self.kept.places.iter().position(|p| p.path == folder) {
                    return self.act(Action::Switch(there));
                }
                if !is_library(&folder) {
                    let folder = folder.display();
                    let message = format!("There is no library in {folder}.");
                    return self.toast(message, Tone::Error);
                }
                let name = folder.file_name().unwrap_or_default().to_string_lossy();
                self.add_place(name.into_owned(), folder);
                self.open(false, None);
            }
            For::Copy => {
                let to = free_in(&folder, &name);
                let Some(local) = self.shelf().and_then(|shelf| shelf.handle.local.clone()) else {
                    return;
                };
                self.start(format!("Copying {name}"), |progress| async move {
                    let tell = |done, total| progress.tell(done, total);
                    let copied = save_copy(&local, &to, &tell).await;
                    Done::Copied(copied.map(|copied| (to, copied.missing.len())))
                });
            }
            For::Move => {
                let to = free_in(&folder, &name);
                self.move_to(to);
            }
        }
    }

    fn move_to(&mut self, to: PathBuf) {
        let current = self.kept.current;
        let Some(from) = self.kept.places.get(current).map(|p| p.path.clone()) else {
            return;
        };
        let what = format!("Moving {}", self.name());
        let opening = self.opening(false);
        // Closed first: a library moves when nobody has it open
        let had = std::mem::replace(&mut self.state, State::Away);
        let (serial, target) = (self.serial + 1, to.clone());
        let source = from.clone();
        let started = self.start(what, |progress| async move {
            // For the place it goes to, being kept, to reach the disk first
            std::thread::sleep(Duration::from_millis(300));
            let opening = opening();
            let tell = |done, total| progress.tell(done, total);
            // What was asked before may still hold it, for a moment
            let mut moved = move_library(&source, &target, &opening, &tell).await;
            for _ in 0..20 {
                match &moved {
                    Err(LibraryError::InUse(by)) if *by == opening.computer => {
                        std::thread::sleep(Duration::from_millis(100));
                        moved = move_library(&source, &target, &opening, &tell).await;
                    }
                    _ => break,
                }
            }
            Done::Moved(serial, source, target, moved.map(Arc::new))
        });
        self.state = had;
        if started {
            self.close();
            if let Some(place) = self.kept.places.get_mut(current) {
                place.moving_to = Some(to);
            }
            self.asked.push(Asked::Save);
        }
    }

    fn add_place(&mut self, name: String, path: PathBuf) {
        self.keep_typed();
        self.kept.places.push(Place {
            name,
            path,
            moving_to: None,
        });
        self.kept.current = self.kept.places.len() - 1;
        self.shown = true;
        self.asked.push(Asked::Save);
    }

    /// Makes a library in a folder, the app's own when none is given
    fn create(&mut self, name: &str, folder: Option<PathBuf>) {
        let Some(folder) = folder.or_else(|| self.folder.clone()) else {
            return self.toast("This computer tells no folder for the app.", Tone::Error);
        };
        self.add_place(name.to_owned(), free_in(&folder, name));
        self.open(false, Some(name.to_owned()));
    }

    fn pick_folder(&mut self, what: For, title: &str) {
        let pick = files::pick_folder(title);
        self.jobs
            .spawn(async move { Done::Folder(what, pick.await) });
    }

    /// The flights beside the player go to the one that is open
    pub fn go_to_open(&mut self) {
        if let Some(shelf) = self.shelf_mut() {
            shelf.to_open = true;
        }
    }

    /// The library is on the screen again: the flight that was open is the one chosen
    pub fn back_from(&mut self, flight: Option<&str>) {
        self.shown = true;
        if let (Some(shelf), Some(id)) = (self.shelf_mut(), flight) {
            if shelf.row(id).is_some() {
                shelf.choose(id);
                shelf.to_chosen = true;
            }
        }
    }

    /// The search of the library takes the keyboard
    pub fn search(&mut self) {
        if let Some(shelf) = self.shelf_mut().filter(|shelf| shelf.has().search) {
            shelf.search = true;
        }
    }

    /// Does what a screen asks for
    pub fn act(&mut self, action: Action) {
        match action {
            Action::Open(id) => {
                self.keep_typed();
                let shelf = self.shelf();
                let asked = shelf.and_then(|shelf| {
                    let flight = shelf.flight(&id)?.clone();
                    Some(Asked::Open(shelf.handle.clone(), flight))
                });
                self.asked.extend(asked);
            }
            Action::Show(view) => self.show(view),
            Action::Satellite(satellite) => {
                self.kept.satellite = satellite;
                self.asked.push(Asked::Save);
            }
            Action::Here(bounds, choose) => self.ask_here(bounds, choose),
            Action::Edit(ids, edit) => self.edit(ids, edit),
            Action::Delete(ids) => {
                let trash = self.shelf().is_some_and(|shelf| shelf.has().trash);
                match trash {
                    true => self.ask(|handle, serial| async move {
                        let deleted = handle.library.delete(&ids).await;
                        Done::Trashed(serial, ids, deleted)
                    }),
                    false => {
                        self.confirm = Some(Confirm::for_good(ids.len(), Confirmed::Delete(ids)))
                    }
                }
            }
            Action::Restore(ids) => self.ask(|handle, serial| async move {
                Done::Changed(serial, handle.library.restore(&ids).await)
            }),
            Action::Purge(ids) => {
                self.confirm = Some(Confirm::for_good(ids.len(), Confirmed::Purge(ids)))
            }
            Action::EmptyTrash => {
                // Whole on the screen before it can be emptied
                if let Some(shelf) = self.shelf().filter(|shelf| shelf.next.is_none()) {
                    let ids = shelf.rows.iter().map(|row| row.flight.id.clone()).collect();
                    self.act(Action::Purge(ids));
                }
            }
            Action::Name(kind, serial, name) => self.ask(|handle, opened| async move {
                let name = Some(name.trim()).filter(|name| !name.is_empty());
                let named = handle.library.name_equipment(kind, &serial, name).await;
                Done::Changed(opened, named)
            }),
            Action::PickLogs => {
                let pick = files::pick_logs(self.name());
                self.jobs.spawn(async move { Done::Picked(pick.await) });
            }
            Action::Switch(to) => {
                if to < self.kept.places.len() {
                    self.keep_typed();
                    self.kept.current = to;
                    self.asked.push(Asked::Save);
                    self.open(false, None);
                }
            }
            Action::Retry => self.open(false, None),
            Action::TakeOver => self.open(true, None),
            Action::Repair => self.repair(),
            Action::New => {
                self.new = Some(NewLibrary {
                    name: String::new(),
                    folder: None,
                    focus: true,
                });
            }
            Action::OpenFolder => self.pick_folder(For::Opening, "Open a library's folder"),
            Action::SetKey => self.asked.push(Asked::KeyPage),
            Action::Settings => self.asked.push(Asked::LibrariesPage),
            Action::Rename(name) => self.ask(|handle, serial| async move {
                let renamed = match &handle.local {
                    Some(local) => local.library().rename(&name),
                    None => Err(LibraryError::Unsupported),
                };
                Done::Changed(serial, renamed)
            }),
            Action::ShowFolder(folder) => {
                if let Err(error) = files::show_folder(&folder) {
                    self.toast(error, Tone::Error);
                }
            }
            Action::ShowLibrary => self.asked.push(Asked::ShowLibrary),
            Action::ToggleSidebar => {
                self.kept.sidebar = !self.kept.sidebar;
                self.go_to_open();
                self.asked.push(Asked::Save);
            }
            Action::KeepWidths => self.asked.push(Asked::Save),
            Action::SaveCopy => self.pick_folder(For::Copy, "Where to save the copy"),
            Action::Move => self.pick_folder(For::Move, "Where to move the library"),
            Action::Check => {
                let serial = self.serial;
                let Some(local) = self.shelf().and_then(|shelf| shelf.handle.local.clone()) else {
                    return;
                };
                self.start(format!("Checking {}", self.name()), |progress| async move {
                    let tell = |done, total| progress.tell(done, total);
                    Done::Checked(serial, local.library().check(&tell).await)
                });
            }
            Action::Adopt(files) => {
                let serial = self.serial;
                let Some(local) = self.shelf().and_then(|shelf| shelf.handle.local.clone()) else {
                    return;
                };
                self.start(
                    format!("Adding to {}", self.name()),
                    |progress| async move {
                        let tell = |done, total| progress.tell(done, total);
                        let added = local.library().adopt_all(&files, &tell).await;
                        let added = added.map(|all| all.iter().filter(|(_, r)| r.is_ok()).count());
                        Done::Adopted(serial, added)
                    },
                );
            }
            Action::Measure => {
                self.settings.measuring = true;
                self.ask(|handle, serial| async move {
                    let size = handle.local.map_or(Ok(0), |local| local.size());
                    Done::Size(serial, size)
                });
            }
            Action::Unlink(index) => {
                let place = self.kept.places.get(index).filter(|_| self.can_remove());
                self.confirm = place.map(|place| Confirm::unlink(place, self.is_only()));
            }
            Action::DeleteLibrary => {
                let Some(shelf) = self.shelf().filter(|_| self.can_remove()) else {
                    return;
                };
                let flights = shelf.facts.info.as_ref().and_then(|info| info.count);
                let Some(place) = self.kept.places.get(self.kept.current) else {
                    return;
                };
                self.confirm = Some(Confirm::library(place, flights, self.is_only()));
            }
        }
    }

    fn is_only(&self) -> bool {
        self.kept.places.len() == 1
    }

    /// Whether a library can go: there is always one, so the last leaves its place to a new one
    fn can_remove(&self) -> bool {
        !self.is_only() || self.folder.is_some()
    }

    /// Takes a library off the list, and opens another one if it was the current one, new when there
    /// is no other. Gives its name.
    fn take_off(&mut self, index: usize) -> String {
        let name = self.kept.places.remove(index).name;
        self.asked.push(Asked::Save);
        if self.kept.places.is_empty() {
            self.kept.current = 0;
            self.create(FIRST, None);
        } else if index == self.kept.current {
            self.kept.current = 0;
            self.open(false, None);
        } else if index < self.kept.current {
            self.kept.current -= 1;
        }
        name
    }

    /// Takes the library of this folder off the list
    fn unlink(&mut self, path: &Path) {
        let index = self.kept.places.iter().position(|place| place.path == path);
        let Some(index) = index.filter(|_| self.can_remove()) else {
            return;
        };
        self.keep_typed();
        let name = self.take_off(index);
        let said = format!("{name} unlinked. Its folder is still on the disk.");
        self.toast(said, Tone::Neutral);
    }

    /// Erases the current library, if it is still the one in this folder
    fn delete_library(&mut self, path: PathBuf) {
        let current = self.kept.places.get(self.kept.current);
        if !self.can_remove() || current.is_none_or(|place| place.path != path) {
            return;
        }
        let what = format!("Deleting {}", self.name());
        let opening = self.opening(false);
        // Closed first: a library is deleted when nobody has it open
        let had = std::mem::replace(&mut self.state, State::Away);
        let started = self.start(what, |_| async move {
            let opening = opening();
            let mut deleted = delete_library(&path, &opening);
            // What was asked before may still hold it, for a moment
            for _ in 0..20 {
                match &deleted {
                    Err(LibraryError::InUse(by)) if *by == opening.computer => {
                        std::thread::sleep(Duration::from_millis(100));
                        deleted = delete_library(&path, &opening);
                    }
                    _ => break,
                }
            }
            Done::Deleted(path, deleted)
        });
        self.state = had;
        if started {
            self.close();
        }
    }

    fn repair(&mut self) {
        let Some(place) = self.kept.places.get(self.kept.current).cloned() else {
            return;
        };
        let (opening, serial) = (self.opening(false), self.serial);
        let started = self.start(format!("Repairing {}", place.name), |progress| async move {
            let tell = |done, total| progress.tell(done, total);
            let repaired = recover(&place.path, &place.name, &opening(), &tell).await;
            let repaired = repaired.map(|done| (Arc::new(done.library), done.added));
            Done::Repaired(serial, place.path, repaired)
        });
        if started {
            self.state = State::Away;
        }
    }

    /// What was confirmed
    fn confirmed(&mut self, yes: Confirmed) {
        match yes {
            Confirmed::Delete(ids) => self.ask(|handle, serial| async move {
                Done::Changed(serial, handle.library.delete(&ids).await)
            }),
            Confirmed::Purge(ids) => self.ask(|handle, serial| async move {
                Done::Changed(serial, handle.library.purge(&ids).await)
            }),
            Confirmed::Unlink(path) => self.unlink(&path),
            Confirmed::Library(path) => self.delete_library(path),
        }
    }
}

impl Confirm {
    /// Said of the only library
    const NEXT: &str = " A new empty library takes its place.";

    fn for_good(flights: usize, yes: Confirmed) -> Confirm {
        let text = match flights {
            1 => "Its log, its tags and its notes are erased from the library.",
            _ => "Their logs, their tags and their notes are erased from the library.",
        };
        Confirm {
            title: format!("Delete {} for good?", count(flights, "flight")),
            text: text.to_owned(),
            button: "Delete for good",
            yes,
        }
    }

    fn unlink(place: &Place, only: bool) -> Confirm {
        let path = bar::short_path(&place.path);
        let next = if only { Self::NEXT } else { "" };
        Confirm {
            title: format!("Unlink {} from DroneRefly?", place.name),
            text: format!(
                "Its folder and flights stay on the disk. You can open it again at any \
                 time.{next}\n\n{path}"
            ),
            button: "Unlink",
            yes: Confirmed::Unlink(place.path.clone()),
        }
    }

    fn library(place: &Place, flights: Option<u64>, only: bool) -> Confirm {
        let next = if only { Self::NEXT } else { "" };
        let flights = match flights {
            Some(0) | None => "It is".to_owned(),
            Some(1) => "Its flight, with its log, its tags and its notes, is".to_owned(),
            Some(n) => format!(
                "Its {}, with their logs, their tags and their notes, are",
                count(n as usize, "flight")
            ),
        };
        let path = bar::short_path(&place.path);
        Confirm {
            title: format!("Delete {} for good?", place.name),
            text: format!(
                "{flights} erased from the disk, with its trash and its backups. This can't be \
                 undone.{next}\n\n{path}"
            ),
            button: "Delete for good",
            yes: Confirmed::Library(place.path.clone()),
        }
    }
}

/// The flights of a query, page after page until there are as many as wanted
async fn flights(
    library: &dyn Library,
    query: &Query,
    mut page: Page,
    wanted: usize,
) -> Result<Found, LibraryError> {
    let mut rows = Vec::new();
    loop {
        let missing = wanted.saturating_sub(rows.len()).max(1);
        page.limit = u32::try_from(missing).unwrap_or(MAX_PAGE).min(MAX_PAGE);
        let found = library.flights(query, &page).await?;
        rows.extend(found.flights.into_iter().map(Row::from));
        page.after = found.next;
        if page.after.is_none() || rows.len() >= wanted {
            return Ok(Found {
                rows,
                total: found.total,
                next: page.after,
            });
        }
    }
}

async fn facts(library: &dyn Library) -> Result<Facts, LibraryError> {
    let info = library.info().await?;
    let tags = match info.has.tags {
        true => library.tags().await?,
        false => Vec::new(),
    };
    let equipment = match info.has.equipment {
        true => library.equipment().await?,
        false => Vec::new(),
    };
    let trash = match info.has.trash {
        true => {
            let query = Query {
                trash: true,
                ..Query::default()
            };
            let page = Page {
                limit: 1,
                ..Page::default()
            };
            library.flights(&query, &page).await?.total.unwrap_or(0)
        }
        false => 0,
    };
    Ok(Facts {
        info: Some(info),
        tags,
        equipment,
        trash,
    })
}

/// The file of a flight, and the keychains that open it: its log, or its flight file without one
pub async fn content(
    handle: &Handle,
    row: &FlightRow,
) -> Result<(Source, Option<Keychains>), String> {
    let has = |form: Form| row.files.iter().any(|file| file.form == form);
    let mut error = None;
    for form in [Form::Log, Form::Refly] {
        if !has(form) {
            continue;
        }
        match handle.library.content(&row.id, form).await {
            Ok(source) => {
                let kept = handle.local.as_ref();
                let kept = kept.and_then(|local| local.library().keychains(&row.id).ok()?);
                return Ok((source, kept));
            }
            Err(why) => {
                error.get_or_insert(why);
            }
        }
    }
    Err(match error {
        Some(LibraryError::NotFound(path)) => format!(
            "Its log is missing from the library: {path}. Import it again to bring it back."
        ),
        Some(error) => sentence(&error),
        None => "The library has no log of this flight.".to_owned(),
    })
}

/// Where the app keeps the libraries it makes
fn libraries_folder() -> Option<PathBuf> {
    Some(files::data_folder()?.join("libraries"))
}

/// The libraries in a folder
fn found_in(folder: &Path) -> Vec<Place> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    paths.retain(|path| is_library(path));
    paths.sort();
    let place = |path: PathBuf| Place {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        path,
        moving_to: None,
    };
    paths.into_iter().map(place).collect()
}

/// A folder of this name that isn't there yet, in another one
fn free_in(folder: &Path, name: &str) -> PathBuf {
    let name: String = (name.chars())
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let name = match name.trim().trim_matches('.') {
        "" => "Library",
        name => name,
    };
    let mut path = folder.join(name);
    let mut number = 2;
    while path.exists() {
        path = folder.join(format!("{name} {number}"));
        number += 1;
    }
    path
}

/// The name of this computer, asked once
fn computer() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(files::computer_name)
}

/// An error as a sentence
fn sentence(error: &LibraryError) -> String {
    let error = error.to_string();
    let mut chars = error.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    let end = if error.ends_with('.') { "" } else { "." };
    format!("{}{}{end}", first.unwrap_or_default(), chars.as_str())
}

/// "1 flight", "1,240 flights"
fn count(count: usize, what: &str) -> String {
    let s = if count == 1 { "" } else { "s" };
    format!("{} {what}{s}", thousands(count as u64))
}

fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}
