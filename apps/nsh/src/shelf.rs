//! The flights of the library that is open: those a search finds, their totals, and what is done to
//! them.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_library::{
    Edit, Equipment, EquipmentKind, FlightRow, FlightState, Library, LibraryError, MAX_PAGE, Page,
    Query, Sort, Stats, TagCount,
};
#[cfg(not(target_arch = "wasm32"))]
use dronerefly_library_local::LocalLibrary;
use nsh_core::prelude::*;

use crate::filter::{Counts, Facet, Filters};
use crate::flights::Entry;
use crate::held::{Held, told, work};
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
#[cfg(not(target_arch = "wasm32"))]
pub struct Wanted {
    /// Its folder
    pub root: PathBuf,
    pub name: String,
    /// It is made first
    pub create: bool,
    /// Though another computer has it
    pub take: bool,
}

pub struct Shelf {
    held: RefCell<Option<Held>>,
    /// Every library shown since the app started, open or not
    known: RefCell<Vec<Held>>,
    #[cfg(not(target_arch = "wasm32"))]
    wanted: RefCell<Option<Wanted>>,
    #[cfg(not(target_arch = "wasm32"))]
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
    /// Every flight seen of the library, as it is now, by its number in the app
    pub rows: Signal<Rc<HashMap<usize, Rc<Entry>>>>,
    /// All the tags, with their count of flights
    pub tags: Signal<Rc<Vec<TagCount>>>,
    /// What narrows the list, beside the search
    pub filters: Signal<Filters>,
    /// The flights each filter would leave
    pub counts: Signal<Rc<Counts>>,
    /// What the list is in the order of, and whether from the most to the least
    pub sort: Signal<(Sort, bool)>,
    /// Whether names, colors, tags and notes can be written
    pub edits: Signal<bool>,
    /// Whether a date can, of those whose log tells none
    pub dates: Signal<bool>,
    /// The aircraft and the batteries of the flights
    pub equipment: Signal<Rc<Vec<Equipment>>>,
    /// Whether they can be named
    pub names: Signal<bool>,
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
    name: String,
    has_trash: bool,
    edits: bool,
    dates: bool,
    names: bool,
    equipment: Vec<Equipment>,
    tags: Vec<TagCount>,
    found: Vec<FlightRow>,
    counts: Counts,
    stats: Stats,
    totals: Stats,
    trashed: usize,
}

/// What it is asked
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

async fn look(library: Arc<dyn Library>, asked: Asked) -> Result<Looked, LibraryError> {
    let query = asked.query(&asked.filters);
    let info = library.info().await?;
    let mut page = Page {
        limit: MAX_PAGE,
        sort: asked.sort.0,
        descending: asked.sort.1,
        after: None,
    };
    let mut found = Vec::new();
    loop {
        let more = library.flights(&query, &page).await?;
        found.extend(more.flights);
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
        let flights = found.iter().filter(|row| row.tags.contains(&tag.tag));
        (tag.tag.clone(), flights.count())
    };
    let counts = Counts {
        tags: tags.iter().map(count).collect(),
        aircraft: others(Facet::Aircraft).await?.aircraft,
        batteries: others(Facet::Battery).await?.batteries,
    };
    Ok(Looked {
        counts,
        totals,
        names: info.can.edit && info.has.equipment,
        equipment,
        name: info.name,
        edits: info.can.edit,
        dates: info.can.edit && info.has.dates,
        tags,
        has_trash: info.has.trash,
        found,
        stats,
        trashed,
    })
}

impl Shelf {
    pub fn new() -> Rc<Shelf> {
        let shelf = Rc::new(Shelf {
            held: RefCell::default(),
            known: RefCell::default(),
            #[cfg(not(target_arch = "wasm32"))]
            wanted: RefCell::default(),
            #[cfg(not(target_arch = "wasm32"))]
            opening: Cell::new(false),
            state: signal(State::Opening),
            name: signal(String::new()),
            search: signal(String::new()),
            trash: signal(false),
            trash_asked: Cell::new(false),
            found: signal(Rc::default()),
            rows: signal(Rc::default()),
            tags: signal(Rc::default()),
            filters: signal(Filters::default()),
            counts: signal(Rc::default()),
            sort: signal(settings().order.get_untracked().0),
            edits: signal(false),
            dates: signal(false),
            equipment: signal(Rc::default()),
            names: signal(false),
            stats: signal(Rc::default()),
            totals: signal(Rc::default()),
            trashed: signal(0),
            has_trash: signal(false),
            waiting: signal(0),
            reading: signal(None),
            refused: signal(None),
            #[cfg(not(target_arch = "wasm32"))]
            not_renamed: signal(String::new()),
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
            let keyed = shelf.clone();
            // Beside the library: a locked keychain waits for the user
            shelf.spawn(async move {
                match crate::key::load().await {
                    Ok(()) if crate::key::is_set() => keyed.read_again(),
                    Ok(()) => {}
                    Err(why) => keyed.refused.set(Some(why)),
                }
            });
        }
        shelf
    }

    /// Shows no library, while the one it showed is worked on
    #[cfg(not(target_arch = "wasm32"))]
    pub fn leave(&self) {
        self.held.take();
        batch(|| {
            self.state.set(State::Opening);
            self.not_renamed.set(String::new());
            self.search.set(String::new());
            self.filters.set(Filters::default());
            self.counts.set(Rc::default());
            self.tags.set(Rc::default());
            self.trash.set(false);
            self.found.set(Rc::default());
            self.rows.set(Rc::default());
            self.stats.set(Rc::default());
            self.totals.set(Rc::default());
            self.trashed.set(0);
            self.waiting.set(0);
            self.edits.set(false);
            self.dates.set(false);
            self.equipment.set(Rc::default());
            self.names.set(false);
        });
        self.trash_asked.set(false);
    }

    /// Takes the library of a folder, opened anew by what moved or repaired it
    #[cfg(not(target_arch = "wasm32"))]
    pub fn moved(&self, from: &Path, to: &Path, opened: LocalLibrary) {
        let held = self.known_at(from);
        // One that was there before is no more
        for other in self.known.borrow().iter() {
            if *other != held && other.root().as_deref() == Some(to) {
                other.forget();
            }
        }
        held.put(to, opened);
    }

    /// Shows another library, or the same opened anew
    #[cfg(not(target_arch = "wasm32"))]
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
                let held = shelf.known_at(&wanted.root);
                let opened = match held.is_open() {
                    true => Ok(()),
                    false => {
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

    #[cfg(not(target_arch = "wasm32"))]
    fn known_at(&self, root: &Path) -> Held {
        let mut known = self.known.borrow_mut();
        if let Some(held) = known
            .iter()
            .find(|held| held.root().as_deref() == Some(root))
        {
            return held.clone();
        }
        let held = Held::at(root.to_owned());
        known.push(held.clone());
        held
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
        let held = self.known_at(root);
        if self.shows(&held) {
            self.held.take();
        }
        held.close();
    }

    /// Flights that last as long as the app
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
        let looked = match held.library() {
            Ok(library) => work(look(library, asked)).await,
            Err(error) => Err(error),
        };
        // Another library was asked for meanwhile
        if !self.shows(&held) {
            return;
        }
        match looked {
            Ok(looked) => {
                let waits = |row: &&FlightRow| row.state == FlightState::Waiting;
                let waiting = looked.found.iter().filter(waits).count();
                let entries = looked
                    .found
                    .into_iter()
                    .map(|row| self.entry(Some(&held), row));
                let entries: Vec<_> = entries.collect();
                let seen = entries.iter().map(|entry| (entry.id, entry.clone()));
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
                batch(|| {
                    if all {
                        self.waiting.set(waiting);
                    }
                    self.trash.set(trash);
                    self.found.set(Rc::new(entries));
                    self.rows.set(Rc::new(rows));
                    self.tags.set(Rc::new(looked.tags));
                    self.edits.set(looked.edits);
                    self.dates.set(looked.dates);
                    self.equipment.set(Rc::new(looked.equipment));
                    self.names.set(looked.names);
                    self.counts.set(Rc::new(looked.counts));
                    self.stats.set(Rc::new(looked.stats));
                    self.totals.set(Rc::new(looked.totals));
                    self.trashed.set(looked.trashed);
                    self.has_trash.set(looked.has_trash);
                    self.name.set(looked.name);
                    self.state.set(State::Open);
                });
            }
            Err(error) => {
                self.held.take();
                self.state.set(State::Closed(error));
            }
        }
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
        let Some(held) = entries.first().and_then(|entry| entry.home.clone()) else {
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
pub enum Change {
    /// Their name, color, tags or notes
    Edit(Edit),
    /// To the trash, or for good without one
    Remove,
    Restore,
    /// Out of the trash, for good
    Erase,
}
