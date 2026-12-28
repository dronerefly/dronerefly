//! The libraries of flights in the app: which ones there are, the one that is open, and what is asked
//! of it. Each question goes to a thread, and its answer comes back between two frames. The screens
//! are in the modules beside, and tell what the user wants with an [`Action`].

#[cfg(not(target_arch = "wasm32"))]
mod added;
mod bar;
mod calendar;
mod cards;
pub mod export;
#[cfg(not(target_arch = "wasm32"))]
mod limited;
mod list;
mod map;
mod nav;
#[cfg(not(target_arch = "wasm32"))]
mod on_disk;
mod overview;
mod panel;
mod places;
mod screen;
#[cfg(test)]
mod server_tests;
#[cfg(not(target_arch = "wasm32"))]
mod servers;
mod session;
#[cfg(not(target_arch = "wasm32"))]
pub mod settings;
mod shelf;
#[cfg(test)]
mod tests;
#[cfg(not(target_arch = "wasm32"))]
mod unopened;
mod widths;
mod work;

use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

use dronerefly_flight_log::{
    BoxFuture, KeychainError, KeychainProvider, Keychains, KeychainsRequest, NoKeychains, Source,
};
use dronerefly_flight_views::internal::jobs::{Ended, Jobs};
use dronerefly_flight_views::internal::widgets::Tone;
use dronerefly_library::{
    Added, Bounds, Edit, EquipmentKind, FlightRow, Form, Library, LibraryError, MapFlights,
    MapView, NewFlight, Page, Query, Stats, Was, MAX_PAGE,
};
use dronerefly_library_memory::MemoryLibrary;
use dronerefly_session::MaybeSend;

pub use bar::{column_button, title_button};
pub use export::Kept as Exports;
use map::Atlas;
#[cfg(not(target_arch = "wasm32"))]
pub use on_disk::FolderAction;
#[cfg(not(target_arch = "wasm32"))]
use on_disk::{Disk, NewLibrary, Shown};
use places::{Elsewhere, Unsent, Why};
pub use places::{Kept, LibraryView};
pub use screen::{card, folded, folding, ui, Look};
#[cfg(not(target_arch = "wasm32"))]
pub use servers::ServerAction;
#[cfg(not(target_arch = "wasm32"))]
use servers::{Secrets, Servers, Told};
pub use shelf::{title, Handle, Shelf};
use shelf::{Facts, Found, Row};
pub use widths::{Part, Widths};
use work::{Progress, Report};

use crate::flights::Failed;
use crate::platform::files::{self, Given};

/// The library that is current
pub enum State {
    Opening,
    Open(Box<Shelf>),
    /// It didn't open: why, and the days of its backups when it is damaged
    #[cfg(not(target_arch = "wasm32"))]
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
    ToggleColumn,
    Edit(Vec<String>, Edit),
    /// Makes files of these flights
    Export(Vec<String>, export::What),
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
    #[cfg(not(target_arch = "wasm32"))]
    Retry,
    SetKey,
    #[cfg(not(target_arch = "wasm32"))]
    Settings,
    /// Only what is in a folder can do
    #[cfg(not(target_arch = "wasm32"))]
    Folder(FolderAction),
    #[cfg(not(target_arch = "wasm32"))]
    Server(ServerAction),
    /// Adds files the current library refused to another one
    Elsewhere(Vec<Given>, String),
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
    #[cfg(not(target_arch = "wasm32"))]
    LibrariesPage,
    /// The log given for this load is this flight, of this opening of a library
    Added(u64, u64, Handle, Box<FlightRow>),
    /// It couldn't be added
    Refused(u64, Failed),
    /// This library doesn't take it: it waits for another one
    Waits(u64, Source),
    /// The logs that waited go nowhere
    Nowhere,
    ShowLibrary,
    /// What is kept between launches changed
    Save,
}

enum Done {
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
    Edited(u64, PathBuf, Vec<String>, Edit, Result<(), LibraryError>),
    /// Whether a log is in a library that takes none, and why it doesn't
    Looked(u64, u64, Handle, Why, Source, Option<Box<FlightRow>>),
    #[cfg(not(target_arch = "wasm32"))]
    Server(Told),
    #[cfg(not(target_arch = "wasm32"))]
    Disk(on_disk::Told),
    Trashed(u64, Vec<String>, Result<(), LibraryError>),
    ReadAgain(u64, Result<usize, LibraryError>),
    Known(u64, Option<Box<FlightRow>>),
    /// A log given to be opened, for this load, and its name
    Added(u64, u64, String, Handle, Box<Result<Added, LibraryError>>),
    Picked(Vec<Given>),
    /// The file of a flight, to save under this name
    Made(export::What, Result<(String, Vec<u8>), String>),
    /// It was saved, under this name, or its dialog closed
    Saved(Result<Option<String>, String>),
    /// The files of these flights go in this folder
    Into(Handle, Vec<FlightRow>, export::What, PathBuf),
    Exported(export::Exported),
    // The ends of the works
    Imported(u64, Report),
    /// A work that panicked
    Broken(String),
}

/// What takes long and is going on
pub struct Work {
    what: String,
    progress: Arc<Progress>,
    /// How many of its flights the list has asked for
    listed: usize,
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
    #[cfg(not(target_arch = "wasm32"))]
    Unlink(PathBuf),
    /// The library in this folder
    #[cfg(not(target_arch = "wasm32"))]
    Library(PathBuf),
    /// The server at this address
    #[cfg(not(target_arch = "wasm32"))]
    Server(String),
}

/// Notes the user changed, that someone else changed too
struct Clash {
    library: PathBuf,
    id: String,
    /// The change that was refused
    edit: Edit,
    theirs: String,
    keep: Keep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keep {
    Both,
    Yours,
    Theirs,
}

impl Clash {
    /// The change with the notes chosen
    fn settled(mut self, keep: Keep) -> Edit {
        let yours = self.edit.set.notes.take().unwrap_or_default();
        let notes = match keep {
            Keep::Yours => yours,
            Keep::Theirs => self.theirs.clone(),
            Keep::Both => match (self.theirs.trim(), yours.trim()) {
                ("", _) => yours,
                (_, "") => self.theirs.clone(),
                (theirs, mine) => format!("{theirs}\n\n{mine}"),
            },
        };
        self.edit.set.notes = Some(notes);
        self.edit.was = Some(Was { notes: self.theirs });
        self.edit
    }
}

/// The keychains of the encrypted logs, from the key set last
struct CurrentKey(RwLock<Arc<dyn KeychainProvider>>);

impl KeychainProvider for CurrentKey {
    fn fetch<'a>(
        &'a self,
        requests: &'a [KeychainsRequest],
    ) -> BoxFuture<'a, Result<Keychains, KeychainError>> {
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
    #[cfg(not(target_arch = "wasm32"))]
    limits: Option<(dronerefly_library::Features, dronerefly_library::Rights)>,
    #[cfg(not(target_arch = "wasm32"))]
    disk: Disk,
    /// The one that lasts as long as the app, once it was opened
    session: Option<MemoryLibrary>,
    /// Goes up at each opening
    serial: u64,
    key: Arc<CurrentKey>,
    /// Whether the logs that wait are to be read again: a key was set, or a library was opened
    read_again: bool,
    /// The key was looked for: set or not
    key_known: bool,
    pub work: Option<Work>,
    report: Option<Report>,
    confirm: Option<Confirm>,
    #[cfg(not(target_arch = "wasm32"))]
    new: Option<NewLibrary>,
    /// Notes to choose between, one after the other
    clashes: Vec<Clash>,
    /// Asked of the logs that wait
    elsewhere: Option<Elsewhere>,
    #[cfg(not(target_arch = "wasm32"))]
    pub servers: Servers,
    /// Files to add once the library is open
    given: Vec<Given>,
    /// Whether the flights are beside the one that plays, once chosen: until the app ends
    pub column: Option<bool>,
    /// The next import plays its first flight
    plays_first: bool,
    /// The import whose first flight is to be played, once it is there
    first_of: Option<Arc<Progress>>,
    /// The addresses of its flights that come from the web, and their ids
    links: Vec<(String, String)>,
    #[cfg(not(target_arch = "wasm32"))]
    settings: Shown,
    /// What the exports keep, as in the player
    pub exports: export::Kept,
    /// The open log was looked for in the library of this opening
    looked_for: Option<u64>,
    /// The height that the card of the work or of the import takes at the bottom of the window
    pub card: f32,
    /// What a capture shows
    #[cfg(not(target_arch = "wasm32"))]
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
    No(Why),
}

/// What a capture does once the library is open
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub struct First {
    pub import: Option<PathBuf>,
    /// How many flights are chosen
    pub choose: usize,
    /// The first aircraft and the first battery are ticked
    pub tick: bool,
    /// The first one is opened
    pub play: bool,
    /// Once the library was seen this long
    pub after: std::time::Duration,
    pub seen: Option<std::time::Instant>,
}

impl Libraries {
    /// Without any library
    pub fn closed(ctx: &egui::Context, kept: Kept) -> Libraries {
        Libraries {
            shown: !kept.places.is_empty(),
            kept,
            state: State::Away,
            asked: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            limits: None,
            #[cfg(not(target_arch = "wasm32"))]
            disk: Disk::default(),
            session: None,
            serial: 0,
            #[cfg_attr(
                target_arch = "wasm32",
                expect(clippy::arc_with_non_send_sync, reason = "the web has no threads")
            )]
            key: Arc::new(CurrentKey(RwLock::new(Arc::new(NoKeychains)))),
            read_again: false,
            key_known: false,
            work: None,
            report: None,
            confirm: None,
            #[cfg(not(target_arch = "wasm32"))]
            new: None,
            clashes: Vec::new(),
            elsewhere: None,
            #[cfg(not(target_arch = "wasm32"))]
            servers: Servers::new(Secrets::in_memory(), None),
            given: Vec::new(),
            column: None,
            plays_first: false,
            first_of: None,
            links: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            settings: Shown::default(),
            exports: export::Kept::default(),
            looked_for: None,
            card: 0.0,
            #[cfg(not(target_arch = "wasm32"))]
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
    #[cfg(not(target_arch = "wasm32"))]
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

    /// Opens the current library, made first with the name given
    fn open(&mut self, take: bool, create: Option<String>) {
        self.close();
        let Some(place) = self.kept.places.get(self.kept.current).cloned() else {
            return;
        };
        self.state = State::Opening;
        if place.in_memory {
            return self.open_session();
        }
        #[cfg(not(target_arch = "wasm32"))]
        match place.on.clone() {
            Some(on) => self.join(place, on),
            None => self.open_folder(place, take, create),
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (take, create);
    }

    /// Keeps what was typed, then lets the current library go
    fn close(&mut self) {
        self.keep_typed();
        self.serial += 1;
        self.state = State::Away;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.settings = Shown {
                serial: self.serial,
                ..Shown::default()
            };
        }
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

    /// Asks the library something, whose answer comes back with the serial of its opening
    fn ask<F>(&mut self, question: impl FnOnce(Handle, u64) -> F)
    where
        F: std::future::Future<Output = Done> + MaybeSend + 'static,
    {
        let Some(shelf) = self.shelf() else {
            return;
        };
        let question = question(shelf.handle.clone(), shelf.serial);
        self.jobs.spawn(question);
    }

    fn edit(&mut self, ids: Vec<String>, edit: Edit) {
        let place = self.kept.places.get(self.kept.current);
        let path = place.map(|place| place.path.clone()).unwrap_or_default();
        self.ask(|handle, serial| async move {
            let edited = handle.library.edit(&ids, &edit).await;
            Done::Edited(serial, path, ids, edit, edited)
        });
    }

    fn edited(
        &mut self,
        path: PathBuf,
        ids: Vec<String>,
        edit: Edit,
        edited: Result<(), LibraryError>,
    ) {
        let on_server = self
            .position(&path)
            .is_some_and(|at| self.kept.places[at].on.is_some());
        match (edited, &ids[..]) {
            (Ok(()), _) => {}
            (Err(LibraryError::Conflict { notes: theirs }), [id]) => {
                // Changed again before the first was settled: the last one tells all
                self.clashes
                    .retain(|clash| clash.library != path || clash.id != *id);
                self.clashes.push(Clash {
                    library: path,
                    id: id.clone(),
                    edit,
                    theirs,
                    keep: Keep::Both,
                });
            }
            (Err(LibraryError::Unavailable(_)), _) if on_server => {
                if self.kept.unsent.is_empty() {
                    let said = "The server can't be reached. Your change is kept here, and sent when it answers.";
                    self.toast(said, Tone::Warning);
                }
                self.kept.unsent.push(Unsent {
                    library: path,
                    flights: ids,
                    edit,
                });
                self.asked.push(Asked::Save);
            }
            (Err(error), _) => self.failed(error),
        }
    }

    /// Sends what the server of the current library didn't answer to
    fn send_again(&mut self) {
        let Some(place) = self.kept.places.get(self.kept.current) else {
            return;
        };
        let answers = self.shelf().is_some_and(|shelf| {
            shelf.handle.is_on_server() && shelf.facts.info.is_some() && !shelf.is_away()
        });
        if !answers || !self.kept.unsent.iter().any(|one| one.library == place.path) {
            return;
        }
        let path = place.path.clone();
        let all = std::mem::take(&mut self.kept.unsent);
        let (these, others) = all.into_iter().partition(|one| one.library == path);
        self.kept.unsent = others;
        self.asked.push(Asked::Save);
        // One after the other: two may be about the same notes
        let these: Vec<Unsent> = these;
        for one in these {
            self.edit(one.flights, one.edit);
        }
    }

    /// The first of the clashes was settled
    fn settle_clash(&mut self, keep: Keep) {
        if self.clashes.is_empty() {
            return;
        }
        let clash = self.clashes.remove(0);
        let current = self.kept.places.get(self.kept.current);
        let is_current = current.is_some_and(|place| place.path == clash.library);
        let (library, id) = (clash.library.clone(), clash.id.clone());
        let edit = clash.settled(keep);
        if is_current && self.shelf().is_some() {
            return self.edit(vec![id], edit);
        }
        // Once its library is open again
        self.kept.unsent.push(Unsent {
            library,
            flights: vec![id],
            edit,
        });
        self.asked.push(Asked::Save);
    }

    /// Asks for the flights again, as many as are there, and for the lists beside
    fn refresh(&mut self) {
        let Some(shelf) = self.shelf_mut() else {
            return;
        };
        shelf.changed = true;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.settings.measured = false;
            self.tell_backup();
        }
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
        F: std::future::Future<Output = Done> + MaybeSend + 'static,
    {
        if let Some(work) = &self.work {
            let busy = format!("{}: wait for its end, or stop it.", work.what);
            self.asked.push(Asked::Toast(busy, Tone::Warning));
            return false;
        }
        let progress = Progress::new(&self.ctx);
        self.jobs.spawn_or(work(progress.clone()), Done::Broken);
        self.work = Some(Work {
            what,
            progress,
            listed: 0,
        });
        true
    }

    pub fn takes(&self) -> Takes {
        match &self.state {
            State::Opening | State::Away => Takes::Soon,
            // What it can do comes with the rest of what it tells
            State::Open(shelf) if shelf.facts.info.is_none() => Takes::Soon,
            State::Open(shelf) if shelf.can().add => Takes::Now,
            State::Open(shelf) if shelf.is_away() => Takes::No(Why::NotOpen),
            State::Open(_) => Takes::No(Why::ReadOnly),
            #[cfg(not(target_arch = "wasm32"))]
            State::Closed(..) => Takes::No(Why::NotOpen),
        }
    }

    /// Adds files, and those inside folders, to the current library
    pub fn import(&mut self, given: impl IntoIterator<Item = impl Into<Given>>) {
        let given: Vec<Given> = given.into_iter().map(Into::into).collect();
        match self.takes() {
            Takes::Now => {}
            Takes::Soon => return self.given.extend(given),
            Takes::No(why) => {
                self.given.extend(given);
                return self.ask_where(why);
            }
        }
        let Some(shelf) = self.shelf() else {
            return;
        };
        let (handle, serial, name) = (shelf.handle.clone(), shelf.serial, self.name().to_owned());
        let started = self.start(format!("Adding to {name}"), |progress| async move {
            Done::Imported(serial, work::import(handle, name, given, progress).await)
        });
        if started {
            self.report = None;
            if std::mem::take(&mut self.plays_first) {
                self.first_of = self.work.as_ref().map(|work| work.progress.clone());
            }
        }
    }

    /// As [`Libraries::import`], and the first flight that can plays, beside the list of them all
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn import_and_play(&mut self, given: Vec<Given>) {
        self.plays_first = true;
        self.import(given);
    }

    /// The flight to play, once, as soon as it is there
    pub fn first_to_play(&mut self) -> Option<(Handle, FlightRow)> {
        let row = self.first_of.as_ref()?.first()?.clone();
        self.first_of = None;
        Some((self.shelf()?.handle.clone(), row))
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
                let why = Failed::Other(sentence(&session::refusal(&handle, &error)));
                return self.asked.push(Asked::Refused(load, why));
            }
        };
        let row = added.row().clone();
        if self.is_current(serial) {
            // In memory, all that is opened is there: nothing to tell
            if !matches!(added, Added::AlreadyThere(_)) && !self.is_in_memory() {
                self.toast(format!("Added to {}.", self.name()), Tone::Neutral);
            }
            if let Some(shelf) = self.shelf_mut() {
                shelf.choose(&row.id);
            }
            self.refresh();
        }
        let flight = Asked::Added(load, serial, handle, Box::new(row));
        self.asked.push(flight);
    }

    /// Opens a log from the current library, which takes none, when it is there. Else asks where it
    /// goes.
    pub fn look_then_ask(&mut self, load: u64, log: Source, why: Why) {
        if self.shelf().is_none() {
            self.asked.push(Asked::Waits(load, log));
            return self.ask_where(why);
        }
        self.ask(|handle, serial| async move {
            let id = dronerefly_flight_log::log_id(&log.bytes);
            let found = handle.library.detail(&id).await.ok();
            let found = found.filter(|detail| detail.row.deleted_at.is_none());
            let row = found.map(|detail| Box::new(detail.row));
            Done::Looked(serial, load, handle, why, log, row)
        });
    }

    /// The flights chosen, that the menu bar can export
    #[cfg(target_os = "macos")]
    pub fn chosen(&self) -> Vec<String> {
        let shelf = self.shelf().filter(|shelf| !shelf.query.trash);
        shelf.map(Shelf::chosen_ids).unwrap_or_default()
    }

    /// Whether the user is being asked where logs go
    pub fn asks_where(&self) -> bool {
        self.elsewhere.is_some()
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
            self.ask(
                |handle, serial| async move { Done::ReadAgain(serial, handle.read_again().await) },
            );
        }
        if let Some((id, edit)) = self.shelf_mut().and_then(Shelf::follow) {
            self.edit(vec![id], edit);
        }
        if !self.given.is_empty() && self.work.is_none() && self.elsewhere.is_none() {
            match self.takes() {
                Takes::Soon => {}
                _ => {
                    let given = std::mem::take(&mut self.given);
                    self.import(given);
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.watch();
        self.list_as_they_come();
        self.open_column();
        self.send_again();
        self.ask_flights();
        self.ask_stats();
        self.ask_map();
        #[cfg(not(target_arch = "wasm32"))]
        self.do_first();
    }

    /// What a capture asks for, once the flights are there
    #[cfg(not(target_arch = "wasm32"))]
    fn do_first(&mut self) {
        let ready = |shelf: &Shelf| !shelf.asking && !shelf.changed && shelf.facts.info.is_some();
        if self.work.is_some() || !self.shelf().is_some_and(ready) {
            return;
        }
        if let Some(path) = self.first.import.take() {
            return self.import(vec![path]);
        }
        let tick = std::mem::take(&mut self.first.tick);
        let choose = std::mem::take(&mut self.first.choose);
        let seen = *(self.first.seen).get_or_insert_with(std::time::Instant::now);
        let play = self.first.play && seen.elapsed() >= self.first.after;
        if play {
            self.first.play = false;
        } else if self.first.play {
            self.ctx.request_repaint();
        }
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

    /// A question of this opening failed: what a server tells of the whole library isn't about the
    /// question
    fn failed_of(&mut self, serial: u64, error: LibraryError) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.lost(serial, &error) {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        let _ = serial;
        self.failed(error);
    }

    /// A change failed: it isn't made, and that is always told
    fn failed_change(&mut self, serial: u64, error: LibraryError) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.lost(serial, &error) && matches!(error, LibraryError::Unavailable(_)) {
            let said = "The server can't be reached: nothing was changed.";
            return self.toast(said, Tone::Error);
        }
        self.failed_of(serial, error);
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
                        // Nor those of other filters
                        if shelf.handle.is_on_server() && !after {
                            shelf.found(Found::default(), false);
                            shelf.unseen = true;
                        }
                        self.failed_of(serial, error);
                    }
                }
            }
            Done::Facts(serial, facts) if self.is_current(serial) => match facts {
                Ok(facts) => {
                    let name = facts.info.as_ref().map(|info| info.name.clone());
                    let place = self.kept.places.get_mut(self.kept.current);
                    if let (Some(name), Some(place)) = (name, place) {
                        let adds = facts.info.as_ref().is_some_and(|info| info.can.add);
                        let known = place.on.as_ref().is_none_or(|on| on.adds == adds);
                        if place.name != name || !known {
                            place.name = name;
                            if let Some(on) = &mut place.on {
                                on.adds = adds;
                            }
                            self.asked.push(Asked::Save);
                        }
                    }
                    if let Some(shelf) = self.shelf_mut() {
                        shelf.facts = facts;
                    }
                }
                Err(error) => self.failed_of(serial, error),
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
                        self.failed_of(serial, error);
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
                    self.failed_of(serial, error);
                }
            }
            Done::Here(serial, asked, bounds, choose, found) => {
                let shelf = self.shelf_mut().filter(|shelf| shelf.serial == serial);
                let shelf = shelf.filter(|shelf| shelf.map.here_asked == asked);
                match (shelf, found) {
                    (Some(shelf), Ok(found)) => shelf.found_here(bounds, choose, found),
                    (_, Ok(_)) => {}
                    (_, Err(error)) => self.failed_of(serial, error),
                }
            }
            Done::Edited(serial, path, ids, edit, edited) => {
                self.edited(path, ids, edit, edited);
                if self.is_current(serial) {
                    self.refresh();
                }
            }
            Done::Looked(serial, load, handle, _, _, Some(row)) => {
                self.asked.push(Asked::Added(load, serial, handle, row));
            }
            Done::Looked(serial, load, _, why, log, None) => {
                self.asked.push(Asked::Waits(load, log));
                // Another library was chosen meanwhile: it is asked again there
                if self.is_current(serial) {
                    self.ask_where(why);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            Done::Server(told) => self.told(told),
            Done::Changed(serial, changed) => {
                if let Err(error) = changed {
                    self.failed_change(serial, error);
                }
                if self.is_current(serial) {
                    self.refresh();
                }
            }
            Done::Trashed(serial, ids, trashed) => {
                match trashed {
                    Ok(()) if self.is_current(serial) => self.asked.push(Asked::Trashed(ids)),
                    Ok(()) => {}
                    Err(error) => self.failed_change(serial, error),
                }
                self.refresh();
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
            Done::Made(what, made) => {
                self.work = None;
                match made {
                    Ok((name, bytes)) => match what {
                        export::What::Log => {
                            let save = files::save_any(name, bytes);
                            self.jobs.spawn(async move { Done::Saved(save.await) });
                        }
                        export::What::Format(format) => {
                            let save = files::save(name, format.title(), format.id(), bytes);
                            self.jobs.spawn(async move { Done::Saved(save.await) });
                        }
                    },
                    Err(why) => {
                        let why = why.trim_end_matches('.');
                        self.toast(format!("Not exported: {why}."), Tone::Error);
                    }
                }
            }
            Done::Saved(Ok(None)) => {}
            Done::Saved(Ok(Some(name))) => {
                self.toast(format!("Exported to {name}."), Tone::Neutral);
            }
            Done::Saved(Err(error)) => self.toast(error, Tone::Error),
            Done::Into(handle, rows, what, folder) => {
                self.export_all(handle, rows, what, folder);
            }
            Done::Exported(exported) => {
                self.work = None;
                let (told, well) = exported.told();
                self.toast(told, if well { Tone::Neutral } else { Tone::Warning });
            }
            Done::Added(serial, load, name, handle, added) => {
                self.added(serial, load, name, handle, *added);
            }
            Done::Imported(serial, report) => {
                self.work = None;
                self.imported(serial, report);
            }
            #[cfg(not(target_arch = "wasm32"))]
            Done::Disk(told) => self.told_by_disk(told),
            Done::Broken(error) => {
                self.work = None;
                self.toast(error, Tone::Error);
                if matches!(self.state, State::Away) {
                    self.open(false, None);
                }
            }
            // Of a library that is no longer current, or nothing chosen
            Done::Facts(..) | Done::ReadAgain(..) | Done::Known(..) => {}
        }
    }

    fn imported(&mut self, serial: u64, mut report: Report) {
        self.links.append(&mut report.links);
        if self.is_current(serial) {
            if let (Some(shelf), [id]) = (self.shelf_mut(), &report.flights[..]) {
                shelf.choose(id);
            }
            self.refresh();
        }
        self.report = Some(report);
    }

    /// One flight is made then saved where the user says, several go in the folder they choose
    fn export(&mut self, ids: &[String], what: export::What) {
        let Some(shelf) = self.shelf() else {
            return;
        };
        let flights = ids.iter().filter_map(|id| shelf.flight(id));
        let rows = flights.cloned().collect();
        self.export_rows(rows, what);
    }

    /// As [`Libraries::export`], of flights of the current library that it may not show
    pub fn export_rows(&mut self, mut rows: Vec<FlightRow>, what: export::What) {
        let Some(handle) = self.shelf().map(|shelf| shelf.handle.clone()) else {
            return;
        };
        match rows.len() {
            0 => {}
            1 => {
                let (row, kept) = (rows.remove(0), self.exports);
                self.start(format!("Exporting {}", title(&row)), |_| async move {
                    Done::Made(what, export::file(&handle, &row, what, kept).await)
                });
            }
            many => {
                let to = format!("Where to export {}", count(many, "flight"));
                let pick = files::pick_folder(&to);
                self.jobs.spawn(async move {
                    match pick.await {
                        Some(folder) => Done::Into(handle, rows, what, folder),
                        None => Done::Saved(Ok(None)),
                    }
                });
            }
        }
    }

    fn export_all(
        &mut self,
        handle: Handle,
        rows: Vec<FlightRow>,
        what: export::What,
        folder: PathBuf,
    ) {
        let kept = self.exports;
        let said = format!("Exporting {}", count(rows.len(), "flight"));
        self.start(said, |progress| async move {
            Done::Exported(export::all(handle, rows, what, kept, folder, progress).await)
        });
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
    #[cfg(not(target_arch = "wasm32"))]
    pub fn search(&mut self) {
        if let Some(shelf) = self.shelf_mut().filter(|shelf| shelf.has().search) {
            shelf.search = true;
        }
    }

    /// Does what a screen asks for
    pub fn act(&mut self, action: impl Into<Action>) {
        match action.into() {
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
            Action::Export(ids, what) => self.export(&ids, what),
            Action::Delete(ids) => {
                let trash = self.shelf().is_some_and(|shelf| shelf.has().trash);
                match trash {
                    // Its file is where it was opened from
                    _ if self.is_in_memory() => self.confirmed(Confirmed::Delete(ids)),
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
                let title = format!("Add flights to {}", self.name());
                let pick = files::pick(&title, true);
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
            #[cfg(not(target_arch = "wasm32"))]
            Action::Retry => self.open(false, None),
            Action::SetKey => self.asked.push(Asked::KeyPage),
            #[cfg(not(target_arch = "wasm32"))]
            Action::Settings => self.asked.push(Asked::LibrariesPage),
            Action::ShowLibrary => self.asked.push(Asked::ShowLibrary),
            Action::ToggleColumn => {
                self.column = Some(!self.has_column());
                self.go_to_open();
            }
            Action::KeepWidths => self.asked.push(Asked::Save),
            #[cfg(not(target_arch = "wasm32"))]
            Action::Folder(action) => self.act_on_folder(action),
            #[cfg(not(target_arch = "wasm32"))]
            Action::Server(action) => self.act_on_server(action),
            Action::Elsewhere(files, why) => {
                self.report = None;
                self.given.extend(files);
                self.ask_where(Why::Refused(why));
            }
        }
    }

    /// What was confirmed
    fn confirmed(&mut self, yes: Confirmed) {
        match yes {
            Confirmed::Delete(ids) => {
                self.unlink_flights(&ids);
                self.ask(|handle, serial| async move {
                    Done::Changed(serial, handle.library.delete(&ids).await)
                });
            }
            Confirmed::Purge(ids) => self.ask(|handle, serial| async move {
                Done::Changed(serial, handle.library.purge(&ids).await)
            }),
            #[cfg(not(target_arch = "wasm32"))]
            Confirmed::Unlink(path) => self.unlink(&path),
            #[cfg(not(target_arch = "wasm32"))]
            Confirmed::Library(path) => self.delete_library(path),
            #[cfg(not(target_arch = "wasm32"))]
            Confirmed::Server(address) => self.leave(&address, true),
        }
    }
}

impl Confirm {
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
    let people = match info.has.people {
        true => library.people().await?,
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
        people,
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
    // Beside an encrypted log, whose keychains a server doesn't give, there is a file that needs none
    let forms = match handle.has_keychains() {
        true => [Form::Log, Form::Refly],
        false => [Form::Refly, Form::Log],
    };
    for form in forms {
        if !has(form) {
            continue;
        }
        match handle.library.content(&row.id, form).await {
            Ok(source) => {
                return Ok((source, handle.keychains(&row.id)));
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

/// An error as a sentence
fn sentence(error: &impl ToString) -> String {
    let error = error.to_string();
    let end = if error.ends_with('.') { "" } else { "." };
    format!("{}{end}", capital(&error))
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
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
