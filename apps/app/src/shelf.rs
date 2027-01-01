//! The flights of the library that is open: those a search finds, their totals, and what is done to
//! them.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_library::{
    Bounds, Edit, Equipment, EquipmentKind, FlightRow, FlightState, Library, LibraryError,
    LibraryInfo, MAX_PAGE, Page, PersonCount, Query, Rights, Sort, Stats, TagCount,
};
#[cfg(not(target_arch = "wasm32"))]
use dronerefly_library_local::LocalLibrary;
use dronerefly_library_memory::Taken;
use dronerefly_library_remote::Away;
use nsh_core::prelude::*;

use crate::filter::{Counts, Facet, Filters};
use crate::flights::Entry;
use crate::held::{Held, told, work};
use crate::servers::{self, OnServer};
use crate::settings::{Order, settings};

/// Logs DJI refuses in a row before the others are left for later
const REFUSALS: usize = 3;

/// Whether there is a library to show
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Opening,
    Open,
    Closed(LibraryError),
}

/// A library to open
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub struct Wanted {
    /// Its folder
    pub root: PathBuf,
    pub name: String,
    /// It is made first
    pub create: bool,
    /// Though another computer has it
    pub take: bool,
    /// The library of a server, whose folder is what is kept of it
    pub on: Option<OnServer>,
}

/// Notes that someone else changed since they were read here
#[derive(Clone, PartialEq)]
pub struct Clash {
    pub entry: Rc<Entry>,
    pub theirs: String,
    pub mine: String,
}

pub struct Shelf {
    held: RefCell<Option<Held>>,
    /// Every library shown since the app started, open or not
    known: RefCell<Vec<Held>>,
    wanted: RefCell<Option<Wanted>>,
    opening: Cell<bool>,
    pub state: Signal<State>,
    pub name: Signal<String>,
    pub search: Signal<String>,
    /// The trash is shown, rather than the flights
    pub trash: Signal<bool>,
    /// Asked for, until it is
    trash_asked: Cell<bool>,
    /// What the search finds, the last flown first
    pub found: Signal<Rc<Vec<Rc<Entry>>>>,
    /// The same, out of the area of the filters too: the map shows what is around it
    pub around: Signal<Rc<Vec<Rc<Entry>>>>,
    /// Every flight seen of the library, as it is now, by its number in the app
    pub rows: Signal<Rc<HashMap<usize, Rc<Entry>>>>,
    /// All the tags, with their count of flights
    pub tags: Signal<Rc<Vec<TagCount>>>,
    /// What narrows the list, beside the search
    pub filters: Signal<Filters>,
    /// Their panel is open
    pub filtering: Signal<bool>,
    /// The flights each filter would leave
    pub counts: Signal<Rc<Counts>>,
    /// What the list is in the order of, and whether from the most to the least
    pub sort: Signal<(Sort, bool)>,
    /// What the user may do for now
    pub can: Signal<Rights>,
    /// Whether a date can be written, of those whose log tells none
    has_dates: Signal<bool>,
    /// The aircraft and the batteries of the flights
    pub equipment: Signal<Rc<Vec<Equipment>>>,
    has_equipment: Signal<bool>,
    /// The models of the aircraft whose flights tell no serial
    pub models: Signal<Rc<Vec<String>>>,
    /// Those who added the flights, where several do
    pub people: Signal<Rc<Vec<PersonCount>>>,
    /// What the library last said of itself
    info: RefCell<Option<LibraryInfo>>,
    /// The server can't be reached: what is shown was seen before
    pub away: Signal<Option<Away>>,
    /// It is asked whether something changed
    pub trying: Signal<bool>,
    /// What is searched can't be found without the server
    pub unanswered: Signal<bool>,
    pub clash: Signal<Option<Clash>>,
    /// Counts the notes settled after a clash
    pub settled: Signal<u32>,
    /// Of all the flights
    pub stats: Signal<Rc<Stats>>,
    /// Of those found
    pub totals: Signal<Rc<Stats>>,
    /// Flights in the trash
    pub trashed: Signal<usize>,
    /// Whether what is taken off can be put back
    pub has_trash: Signal<bool>,
    /// Encrypted flights that wait for a key
    pub waiting: Signal<usize>,
    /// Which of how many are read again, for a key
    pub reading: Signal<Option<(usize, usize)>>,
    /// Why the last of them still waits
    pub refused: Signal<Option<String>>,
    /// Why the library couldn't be renamed, empty once it is
    #[cfg(not(target_arch = "wasm32"))]
    pub not_renamed: Signal<String>,
    /// Why the last change had no backup before it
    #[cfg(not(target_arch = "wasm32"))]
    pub not_backed_up: Signal<Option<String>>,
    /// The number of each flight in the app, by its library and its id
    numbers: RefCell<HashMap<(usize, String), usize>>,
    /// Asked again while it was looking
    again: Cell<bool>,
    reading_again: Cell<bool>,
    looking: Cell<bool>,
    /// Changes to come: one after the other, for the last one written to be the one kept
    changes: RefCell<VecDeque<Job>>,
    changing: Cell<bool>,
    owner: Owner,
}

type Job = Pin<Box<dyn Future<Output = ()>>>;

/// What a library was asked at once
struct Looked {
    info: LibraryInfo,
    people: Vec<PersonCount>,
    equipment: Vec<Equipment>,
    tags: Vec<TagCount>,
    /// Out of the area of the filters too
    around: Vec<FlightRow>,
    area: Option<Bounds>,
    counts: Counts,
    stats: Stats,
    totals: Stats,
    trashed: usize,
}

/// What it is asked
#[derive(Clone)]
struct Asked {
    text: String,
    filters: Filters,
    sort: (Sort, bool),
    trash: bool,
}

impl Asked {
    fn query(&self, filters: &Filters) -> Query {
        match self.trash {
            true => Query {
                trash: true,
                ..Query::default()
            },
            false => filters.query(self.text.clone()),
        }
    }

    /// Nothing is left out
    fn is_all(&self) -> bool {
        !self.trash && self.text.is_empty() && self.filters == Filters::default()
    }
}

/// Whether a flight took off in the area of the filters, if there is one
fn is_in(area: Option<Bounds>, row: &FlightRow) -> bool {
    area.is_none_or(|area| row.takeoff.is_some_and(|at| area.contains(at)))
}

async fn look(library: Arc<dyn Library>, asked: Asked) -> Result<Looked, LibraryError> {
    let query = asked.query(&asked.filters);
    let area = query.bounds;
    let anywhere = Query {
        bounds: None,
        ..query.clone()
    };
    let info = library.info().await?;
    let mut page = Page {
        limit: MAX_PAGE,
        sort: asked.sort.0,
        descending: asked.sort.1,
        after: None,
    };
    let mut around = Vec::new();
    loop {
        let more = library.flights(&anywhere, &page).await?;
        around.extend(more.flights);
        page.after = more.next;
        if page.after.is_none() {
            break;
        }
    }
    let mut trashed = 0;
    if info.has.trash {
        let trash = Query {
            trash: true,
            ..Query::default()
        };
        trashed = library.stats(&trash).await?.total.flights as usize;
    }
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
    let stats = library.stats(&Query::default()).await?;
    let totals = match asked.is_all() || asked.trash {
        true => stats.clone(),
        false => library.stats(&query).await?,
    };
    // Another aircraft may be chosen beside the first, but tags only narrow
    let others = async |facet: Facet| match asked.filters.without(facet) {
        filters if filters == asked.filters => Ok(totals.clone()),
        filters => library.stats(&asked.query(&filters)).await,
    };
    let count = |tag: &TagCount| {
        let found = around.iter().filter(|row| is_in(area, row));
        let flights = found.filter(|row| row.tags.contains(&tag.tag));
        (tag.tag.clone(), flights.count())
    };
    let counts = Counts {
        tags: tags.iter().map(count).collect(),
        aircraft: others(Facet::Aircraft).await?.aircraft,
        batteries: others(Facet::Battery).await?.batteries,
        people: people
            .iter()
            .map(|one| (one.name.clone(), one.flights as usize))
            .collect(),
        lacking: Counts::lacking(&around),
    };
    Ok(Looked {
        counts,
        totals,
        equipment,
        people,
        info,
        tags,
        around,
        area,
        stats,
        trashed,
    })
}

impl Shelf {
    pub fn new() -> Rc<Shelf> {
        let shelf = Rc::new(Shelf {
            held: RefCell::default(),
            known: RefCell::default(),
            wanted: RefCell::default(),
            opening: Cell::new(false),
            state: signal(State::Opening),
            name: signal(String::new()),
            search: signal(String::new()),
            trash: signal(false),
            trash_asked: Cell::new(false),
            found: signal(Rc::default()),
            around: signal(Rc::default()),
            rows: signal(Rc::default()),
            tags: signal(Rc::default()),
            filters: signal(Filters::default()),
            filtering: signal(false),
            counts: signal(Rc::default()),
            sort: signal(settings().order.get_untracked().0),
            can: signal(Rights::default()),
            has_dates: signal(false),
            equipment: signal(Rc::default()),
            has_equipment: signal(false),
            models: signal(Rc::default()),
            people: signal(Rc::default()),
            info: RefCell::default(),
            away: signal(None),
            trying: signal(false),
            unanswered: signal(false),
            clash: signal(None),
            settled: signal(0),
            stats: signal(Rc::default()),
            totals: signal(Rc::default()),
            trashed: signal(0),
            has_trash: signal(false),
            waiting: signal(0),
            reading: signal(None),
            refused: signal(None),
            #[cfg(not(target_arch = "wasm32"))]
            not_renamed: signal(String::new()),
            #[cfg(not(target_arch = "wasm32"))]
            not_backed_up: signal(None),
            numbers: RefCell::default(),
            again: Cell::new(false),
            reading_again: Cell::new(false),
            looking: Cell::new(false),
            changes: RefCell::default(),
            changing: Cell::new(false),
            owner: Owner::current(),
        });
        #[cfg(not(target_arch = "wasm32"))]
        {
            shelf.load_key();
        }
        shelf
    }

    /// Takes the key kept, then opens what waits for it. Beside the library: a locked keychain
    /// waits for the user
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_key(self: &Rc<Self>) {
        let keyed = self.clone();
        self.spawn(async move {
            crate::key::load().await;
            if untracked(crate::key::is_set) {
                keyed.read_again();
            }
        });
    }

    /// Shows no library, while the one it showed is worked on
    pub fn leave(&self) {
        self.held.take();
        batch(|| {
            self.state.set(State::Opening);
            #[cfg(not(target_arch = "wasm32"))]
            self.not_renamed.set(String::new());
            self.search.set(String::new());
            self.filters.set(Filters::default());
            self.filtering.set(false);
            self.counts.set(Rc::default());
            self.tags.set(Rc::default());
            self.trash.set(false);
            self.found.set(Rc::default());
            self.around.set(Rc::default());
            self.rows.set(Rc::default());
            self.stats.set(Rc::default());
            self.totals.set(Rc::default());
            self.trashed.set(0);
            self.waiting.set(0);
            self.can.set(Rights::default());
            self.has_dates.set(false);
            self.equipment.set(Rc::default());
            self.has_equipment.set(false);
            self.models.set(Rc::default());
            self.people.set(Rc::default());
            self.away.set(None);
            self.unanswered.set(false);
        });
        self.info.take();
        self.trash_asked.set(false);
    }

    /// Takes the library of a folder, opened anew by what moved or repaired it
    #[cfg(not(target_arch = "wasm32"))]
    pub fn moved(&self, from: &Path, to: &Path, opened: LocalLibrary) {
        let held = self.known_at(from, false);
        // One that was there before is no more
        for other in self.known.borrow().iter() {
            if *other != held && other.root().as_deref() == Some(to) {
                other.forget();
            }
        }
        held.put(to, opened);
    }

    /// Shows another library, or the same opened anew
    pub fn open(self: &Rc<Self>, wanted: Wanted) {
        self.leave();
        self.name.set(wanted.name.clone());
        self.wanted.replace(Some(wanted));
        // One at a time: the same folder isn't opened twice
        if self.opening.replace(true) {
            return;
        }
        let shelf = self.clone();
        self.spawn(async move {
            while let Some(wanted) = shelf.wanted.take() {
                let held = shelf.known_at(&wanted.root, wanted.on.is_some());
                let opened = match (&wanted.on, held.is_open()) {
                    // Anew: one may have signed in again
                    (Some(on), _) => held.join(on).await,
                    (None, true) => Ok(()),
                    #[cfg(target_arch = "wasm32")]
                    (None, false) => Ok(()),
                    #[cfg(not(target_arch = "wasm32"))]
                    (None, false) => {
                        let name = wanted.create.then_some(wanted.name);
                        held.open(name, wanted.take).await
                    }
                };
                // Another one was asked for meanwhile
                if shelf.wanted.borrow().is_some() {
                    continue;
                }
                match opened {
                    Ok(()) => shelf.hold(held),
                    Err(error) => shelf.state.set(State::Closed(error)),
                }
            }
            shelf.opening.set(false);
        });
    }

    fn known_at(&self, root: &Path, on_server: bool) -> Held {
        if let Some(held) = self.seen_at(root) {
            return held;
        }
        let held = match on_server {
            true => Held::on_server(root.to_owned()),
            false => Held::at(root.to_owned()),
        };
        self.known.borrow_mut().push(held.clone());
        held
    }

    /// The library of a folder, if it was shown since the app started
    fn seen_at(&self, root: &Path) -> Option<Held> {
        let known = self.known.borrow();
        let mut known = known.iter();
        known
            .find(|held| held.root().as_deref() == Some(root))
            .cloned()
    }

    /// Asks nothing more of the library of a server, kept in this folder
    pub fn sign_out(&self, root: &Path) {
        let Some(held) = self.seen_at(root) else {
            return;
        };
        if self.shows(&held) {
            self.leave();
            self.state.set(State::Closed(LibraryError::SignedOut));
        }
        held.sign_out();
    }

    /// Closes the libraries that nothing shows any more, but those `used` tells
    #[cfg(not(target_arch = "wasm32"))]
    pub fn close_unused(&self, used: impl Fn(&Held) -> bool) {
        for held in self.known.borrow().iter() {
            if !self.shows(held) && !used(held) {
                held.close();
            }
        }
    }

    /// Nothing is being opened nor changed
    #[cfg(not(target_arch = "wasm32"))]
    pub fn is_quiet(&self) -> bool {
        !self.opening.get() && !self.changing.get()
    }

    /// Lets go of the library of a folder, whatever shows it
    #[cfg(not(target_arch = "wasm32"))]
    pub fn close(&self, root: &Path) {
        let held = self.known_at(root, false);
        if self.shows(&held) {
            self.held.take();
        }
        held.close();
    }

    /// Flights that last as long as the app
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_in_memory(self: &Rc<Self>) {
        self.hold(Held::in_memory());
    }

    fn hold(self: &Rc<Self>, held: Held) {
        *self.held.borrow_mut() = Some(held);
        self.refresh();
        self.read_again();
    }

    /// Runs as long as the app, not as the view that asks
    pub fn spawn(&self, work: impl Future<Output = ()> + 'static) {
        self.owner.run(|| drop(spawn(work)));
    }

    /// Reads again the flights that wait for a key, that failed, or that an older app read
    pub fn read_again(self: &Rc<Self>) {
        let Some(held) = self.held() else {
            return;
        };
        if self.reading.get_untracked().is_some() {
            return self.reading_again.set(true);
        }
        self.reading.set(Some((0, 0)));
        let shelf = self.clone();
        self.spawn(async move {
            let mut held = held;
            loop {
                shelf.reading_again.set(false);
                shelf.refused.set(None);
                shelf.read_all(&held).await;
                // Another library may be shown since
                held = shelf.held().unwrap_or(held);
                if !shelf.reading_again.get() {
                    break;
                }
            }
            shelf.reading.set(None);
            shelf.refresh();
        });
    }

    async fn read_all(self: &Rc<Self>, held: &Held) {
        let ids = held.to_read_again().await;
        let (of, mut refusals) = (ids.len(), 0);
        for (index, id) in ids.iter().enumerate() {
            if !self.shows(held) {
                break;
            }
            self.reading.set(Some((index + 1, of)));
            let Ok(row) = held.read_again(id).await else {
                continue;
            };
            if row.state != FlightState::Waiting {
                refusals = 0;
                continue;
            }
            #[cfg(not(target_arch = "wasm32"))]
            if crate::key::is_set() {
                self.refused.set(row.error);
                refusals += 1;
            }
            // DJI can't be reached, or takes the key no more: the others would wait for nothing
            if refusals == REFUSALS {
                break;
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn rename(self: &Rc<Self>, held: Held, name: String) {
        let shelf = self.clone();
        self.spawn(async move {
            let renamed = held.rename(name).await;
            let why = renamed.err().map(|error| told(&error));
            shelf.not_renamed.set(why.unwrap_or_default());
            shelf.refresh();
        });
    }

    pub fn held(&self) -> Option<Held> {
        self.held.borrow().clone()
    }

    /// Whether the flights listed are those of this library
    pub fn shows(&self, held: &Held) -> bool {
        self.held.borrow().as_ref() == Some(held)
    }

    /// A flight of a library, with the number it keeps as long as the app runs
    pub fn entry(&self, home: Option<&Held>, row: FlightRow) -> Rc<Entry> {
        let mut numbers = self.numbers.borrow_mut();
        let next = numbers.len();
        // Its folder may change
        let known = self.known.borrow();
        let library = known.iter().position(|known| Some(known) == home);
        let library = library.map_or(0, |at| at + 1);
        let id = *numbers.entry((library, row.id.clone())).or_insert(next);
        Rc::new(Entry {
            home: home.cloned(),
            ..Entry::new(id, row)
        })
    }

    /// Asks the library again, for a change or another search. What is asked meanwhile is asked
    /// once, after.
    pub fn refresh(self: &Rc<Self>) {
        self.again.set(true);
        if self.looking.replace(true) {
            return;
        }
        let shelf = self.clone();
        self.owner.run(|| {
            spawn(async move {
                while shelf.again.replace(false) {
                    shelf.look().await;
                }
                shelf.looking.set(false);
            })
        });
    }

    async fn look(&self) {
        let Some(held) = self.held() else {
            return;
        };
        let trash = self.trash_asked.get();
        let asked = Asked {
            text: self.search.get_untracked(),
            filters: self.filters.get_untracked(),
            sort: self.sort.get_untracked(),
            trash,
        };
        // All of them are there to count
        let all = asked.is_all();
        if let Some(joined) = held.joined()
            && self.state.get_untracked() == State::Opening
        {
            // As it was last seen, until the server answers
            let kept = Arc::new(joined.as_kept());
            let looked = work(look(kept, asked.clone())).await;
            if !self.shows(&held) {
                return;
            }
            if let Ok(looked) = looked {
                self.show(&held, looked, all, trash);
            }
        }
        let looked = match held.library() {
            Ok(library) => work(look(library, asked)).await,
            Err(error) => Err(error),
        };
        // Another library was asked for meanwhile
        if !self.shows(&held) {
            return;
        }
        match looked {
            Ok(looked) => self.show(&held, looked, all, trash),
            Err(error) => self.lose(&held, error, all),
        }
    }

    /// What was asked wasn't answered
    fn lose(&self, held: &Held, error: LibraryError, all: bool) {
        if held.is_on_server() {
            let over = matches!(error, LibraryError::SignedOut | LibraryError::NoAccess);
            if !over && self.state.get_untracked() == State::Open {
                // What was seen stays, but for a search that only the server can make
                return batch(|| {
                    self.away.set(held.away().or(Some(Away::default())));
                    self.can.set(Rights::default());
                    if !all {
                        self.unanswered.set(true);
                        self.found.set(Rc::default());
                        self.around.set(Rc::default());
                    }
                });
            }
            if error == LibraryError::SignedOut
                && let Some(root) = held.root()
            {
                servers::forget(&root);
            }
        }
        self.held.take();
        self.state.set(State::Closed(error));
    }

    fn show(&self, held: &Held, looked: Looked, all: bool, trash: bool) {
        let waits = |row: &&FlightRow| row.state == FlightState::Waiting;
        let waiting = looked.around.iter().filter(waits).count();
        let entries = looked
            .around
            .into_iter()
            .map(|row| self.entry(Some(held), row));
        let entries: Vec<_> = entries.collect();
        let around = Rc::new(entries);
        let found = match looked.area {
            None => around.clone(),
            area => {
                let found = around.iter().filter(|entry| is_in(area, &entry.row));
                Rc::new(found.cloned().collect())
            }
        };
        let seen = around.iter().map(|entry| (entry.id, entry.clone()));
        let rows: HashMap<_, _> = match all {
            true => seen.collect(),
            false => {
                let known = self.rows.get_untracked();
                let known = known.iter().map(|(id, entry)| (*id, entry.clone()));
                match trash {
                    true => known.collect(),
                    false => known.chain(seen).collect(),
                }
            }
        };
        let info = looked.info;
        let away = held.away();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let why = held.backup_error().map(|error| told(&error));
            if self.not_backed_up.with_untracked(|before| *before != why) {
                self.not_backed_up.set(why);
            }
        }
        self.info.replace(Some(info.clone()));
        batch(|| {
            if all {
                // A server reads its logs with its own key
                self.waiting
                    .set(if held.is_on_server() { 0 } else { waiting });
            }
            self.trash.set(trash);
            self.found.set(found);
            self.around.set(around.clone());
            self.rows.set(Rc::new(rows));
            self.tags.set(Rc::new(looked.tags));
            self.can.set(match away {
                Some(_) => Rights::default(),
                None => info.can,
            });
            self.has_dates.set(info.has.dates);
            self.equipment.set(Rc::new(looked.equipment));
            self.has_equipment.set(info.has.equipment);
            let models = looked.stats.aircraft.iter();
            let models = models.filter(|one| one.serial.is_none());
            let models = models.filter_map(|one| one.model.clone()).collect();
            self.models.set(Rc::new(models));
            self.people.set(Rc::new(looked.people));
            self.counts.set(Rc::new(looked.counts));
            self.stats.set(Rc::new(looked.stats));
            self.totals.set(Rc::new(looked.totals));
            self.trashed.set(looked.trashed);
            self.has_trash.set(info.has.trash);
            self.unanswered.set(false);
            self.away.set(away);
            self.name.set(info.name);
            self.state.set(State::Open);
        });
    }

    /// Whether the name, the color, the tags and the note of a flight can be written
    pub fn edits(&self, row: &FlightRow) -> bool {
        self.can.with(|can| can.edit || can.edit_own && row.own)
    }

    /// Whether its date can, when its log tells none
    pub fn dates(&self, row: &FlightRow) -> bool {
        self.has_dates.get() && self.edits(row)
    }

    /// Whether the aircraft and the batteries can be named
    pub fn names(&self) -> bool {
        self.has_equipment.get() && self.can.with(|can| can.edit)
    }

    pub fn deletes(&self, row: &FlightRow) -> bool {
        self.can.with(|can| can.delete || can.delete_own && row.own)
    }

    /// Asks a server whether the library changed, or whether it can be reached again
    pub fn watch(self: &Rc<Self>) {
        let Some(held) = self.held() else {
            return;
        };
        let Some(library) = held.joined() else {
            return;
        };
        if self.trying.get_untracked() {
            return;
        }
        self.trying.set(true);
        let shelf = self.clone();
        self.spawn(async move {
            library.try_again();
            let asked = library.clone();
            let info = work(async move { asked.info().await }).await;
            shelf.trying.set(false);
            if !shelf.shows(&held) {
                return;
            }
            match info {
                Ok(_) if library.away().is_some() => batch(|| {
                    shelf.away.set(library.away());
                    shelf.can.set(Rights::default());
                }),
                Ok(info) => {
                    let same = shelf.info.borrow().as_ref() == Some(&info);
                    if !same || shelf.away.get_untracked().is_some() {
                        shelf.refresh();
                    }
                }
                Err(error) => shelf.lose(&held, error, true),
            }
        });
    }

    pub fn find(self: &Rc<Self>, text: &str) {
        self.search.set(text.to_owned());
        self.refresh();
    }

    /// Lists the flights that fit these filters
    pub fn filter(self: &Rc<Self>, filters: Filters) {
        self.filters.set(filters);
        self.show_trash(false);
    }

    /// Lists all the flights
    pub fn show_all(self: &Rc<Self>) {
        self.search.set(String::new());
        self.filter(Filters::default());
    }

    pub fn sort_by(self: &Rc<Self>, sort: Sort, descending: bool) {
        self.sort.set((sort, descending));
        settings().order.set(Order((sort, descending)));
        self.refresh();
    }

    pub fn show_trash(self: &Rc<Self>, trash: bool) {
        self.trash_asked.set(trash);
        self.refresh();
    }

    /// Names an aircraft or a battery, for all its flights; an empty name takes it off
    pub fn name_equipment(
        self: &Rc<Self>,
        held: &Held,
        kind: EquipmentKind,
        serial: String,
        name: String,
        failed: impl FnOnce(String) + 'static,
    ) {
        let (shelf, held) = (self.clone(), held.clone());
        let name = Some(name).filter(|name| !name.is_empty());
        if self.shows(&held) {
            // Shown at once, and as it is kept after
            self.equipment.update(|all| {
                let mut all = Rc::make_mut(all).iter_mut();
                if let Some(one) = all.find(|one| one.kind == kind && one.serial == serial) {
                    one.name.clone_from(&name);
                }
            });
        }
        self.spawn(async move {
            let named = match held.library() {
                Ok(library) => {
                    let name = async move {
                        let named = library.name_equipment(kind, &serial, name.as_deref());
                        named.await
                    };
                    work(name).await
                }
                Err(error) => Err(error),
            };
            if let Err(error) = named {
                failed(told(&error));
            }
            shelf.refresh();
        });
    }

    /// Changes flights of one library, then shows them so; `failed` is told why it wasn't
    pub fn change(
        self: &Rc<Self>,
        entries: &[Rc<Entry>],
        change: Change,
        done: impl FnOnce(Result<(), String>) + 'static,
    ) {
        // Of its own library, which may not be the one listed any more
        let Some(first) = entries.first().cloned() else {
            return;
        };
        let Some(held) = first.home.clone() else {
            return;
        };
        let shelf = self.clone();
        let numbers: Vec<usize> = entries.iter().map(|entry| entry.id).collect();
        let ids: Vec<String> = entries.iter().map(|entry| entry.row.id.clone()).collect();
        let change = async move {
            let library = match held.library() {
                Ok(library) => library,
                Err(error) => return done(Err(told(&error))),
            };
            let memory = match &held {
                Held::Memory(memory) => Some(memory.clone()),
                _ => None,
            };
            let mine = match &change {
                Change::Edit(edit) => edit.set.notes.clone(),
                _ => None,
            };
            let changed = work(async move {
                match change {
                    Change::Edit(edit) => {
                        library.edit(&ids, &edit).await?;
                        // They may not be among those found any more
                        let mut rows = Vec::with_capacity(ids.len());
                        for id in &ids {
                            rows.push(library.detail(id).await?.row);
                        }
                        return Ok(rows);
                    }
                    Change::Remove => library.delete(&ids).await?,
                    Change::Take(taken) => {
                        let memory = memory.ok_or(LibraryError::Unsupported)?;
                        memory.take(&ids, &taken)?;
                    }
                    Change::PutBack(taken) => {
                        let memory = memory.ok_or(LibraryError::Unsupported)?;
                        memory.put_back(&taken)?;
                    }
                    Change::Restore => library.restore(&ids).await?,
                    Change::Erase => library.purge(&ids).await?,
                }
                Ok(Vec::new())
            });
            let changed = changed.await.map(|changed| {
                if !shelf.shows(&held) {
                    return;
                }
                let changed = changed.into_iter();
                let changed: Vec<_> = changed.map(|row| shelf.entry(Some(&held), row)).collect();
                shelf.rows.update(|rows| {
                    let rows = Rc::make_mut(rows);
                    // Those taken off have no row any more
                    rows.retain(|number, _| !numbers.contains(number));
                    rows.extend(changed.into_iter().map(|entry| (entry.id, entry)));
                });
            });
            shelf.refresh();
            if let (Err(LibraryError::Conflict { notes }), Some(mine)) = (&changed, mine) {
                shelf.clash.set(Some(Clash {
                    entry: first,
                    theirs: notes.clone(),
                    mine,
                }));
                return done(Ok(()));
            }
            done(changed.map_err(|error| told(&error)));
        };
        self.changes.borrow_mut().push_back(Box::pin(change));
        if self.changing.replace(true) {
            return;
        }
        let shelf = self.clone();
        self.spawn(async move {
            loop {
                let next = shelf.changes.borrow_mut().pop_front();
                let Some(next) = next else {
                    break;
                };
                next.await;
            }
            shelf.changing.set(false);
        });
    }
}

/// What is done to flights
#[derive(Clone)]
pub enum Change {
    /// Their name, color, tags or notes
    Edit(Edit),
    /// To the trash, or for good without one
    Remove,
    /// Off a library in memory, kept to be put back
    Take(Taken),
    PutBack(Taken),
    Restore,
    /// Out of the trash, for good
    Erase,
}
