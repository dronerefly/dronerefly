//! The flights of the library that is open: those a search finds, their totals, and what is done to
//! them.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_library::{
    Edit, FlightRow, FlightState, Library, LibraryError, MAX_PAGE, Page, Query, Stats, TagCount,
};
use nsh_core::prelude::*;

use crate::flights::Entry;
use crate::held::{Held, told, work};

/// Logs DJI refuses in a row before the others are left for later
const REFUSALS: usize = 3;

/// Whether there is a library to show
#[derive(Clone, PartialEq)]
pub enum State {
    Opening,
    Open,
    Closed(LibraryError),
}

pub struct Shelf {
    held: RefCell<Option<Held>>,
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
    /// The tag of the flights listed
    pub tag: Signal<Option<String>>,
    /// Whether names, colors, tags and notes can be written
    pub edits: Signal<bool>,
    /// Of all the flights
    pub stats: Signal<Rc<Stats>>,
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
    pub not_renamed: Signal<String>,
    /// The number of each flight in the app, by its id
    numbers: RefCell<HashMap<String, usize>>,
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
    tags: Vec<TagCount>,
    found: Vec<FlightRow>,
    stats: Stats,
    trashed: usize,
}

async fn look(library: Arc<dyn Library>, query: Query) -> Result<Looked, LibraryError> {
    let info = library.info().await?;
    let mut page = Page {
        limit: MAX_PAGE,
        ..Page::default()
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
    Ok(Looked {
        name: info.name,
        edits: info.can.edit,
        tags,
        has_trash: info.has.trash,
        found,
        stats: library.stats(&Query::default()).await?,
        trashed,
    })
}

impl Shelf {
    pub fn new() -> Rc<Shelf> {
        let shelf = Rc::new(Shelf {
            held: RefCell::default(),
            state: signal(State::Opening),
            name: signal(String::new()),
            search: signal(String::new()),
            trash: signal(false),
            trash_asked: Cell::new(false),
            found: signal(Rc::default()),
            rows: signal(Rc::default()),
            tags: signal(Rc::default()),
            tag: signal(None),
            edits: signal(false),
            stats: signal(Rc::default()),
            trashed: signal(0),
            has_trash: signal(false),
            waiting: signal(0),
            reading: signal(None),
            refused: signal(None),
            not_renamed: signal(String::new()),
            numbers: RefCell::default(),
            again: Cell::new(false),
            reading_again: Cell::new(false),
            looking: Cell::new(false),
            changes: RefCell::default(),
            changing: Cell::new(false),
            owner: Owner::current(),
        });
        shelf.open(false);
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

    /// Opens the library of the app, `take` though another computer has it
    pub fn open(self: &Rc<Self>, take: bool) {
        self.state.set(State::Opening);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(data) = data_dir() {
            let shelf = self.clone();
            self.owner.run(|| {
                spawn(async move {
                    match Held::on_disk(data, take).await {
                        Ok(held) => shelf.hold(held),
                        Err(error) => shelf.state.set(State::Closed(error)),
                    }
                })
            });
            return;
        }
        let _ = take;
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
            loop {
                shelf.reading_again.set(false);
                shelf.refused.set(None);
                shelf.read_all(&held).await;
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

    pub fn rename(self: &Rc<Self>, name: String) {
        let Some(held) = self.held() else {
            return;
        };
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

    /// A flight, with the number it keeps as long as the app runs
    pub fn entry(&self, row: FlightRow) -> Rc<Entry> {
        let mut numbers = self.numbers.borrow_mut();
        let next = numbers.len();
        let id = *numbers.entry(row.id.clone()).or_insert(next);
        Rc::new(Entry::new(id, row))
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
        let query = Query {
            text: self.search.get_untracked(),
            trash,
            tags: self.tag.get_untracked().into_iter().collect(),
            ..Query::default()
        };
        // All of them are there to count
        let all = !trash && query.text.is_empty() && query.tags.is_empty();
        match work(look(held.library(), query)).await {
            Ok(looked) => {
                let waits = |row: &&FlightRow| row.state == FlightState::Waiting;
                let waiting = looked.found.iter().filter(waits).count();
                let entries = looked.found.into_iter().map(|row| self.entry(row));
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
                    self.stats.set(Rc::new(looked.stats));
                    self.trashed.set(looked.trashed);
                    self.has_trash.set(looked.has_trash);
                    self.name.set(looked.name);
                    self.state.set(State::Open);
                });
            }
            Err(error) => self.state.set(State::Closed(error)),
        }
    }

    pub fn find(self: &Rc<Self>, text: &str) {
        self.search.set(text.to_owned());
        self.refresh();
    }

    /// Lists the flights with a tag, or all of them
    pub fn show_tag(self: &Rc<Self>, tag: Option<String>) {
        self.tag.set(tag);
        self.show_trash(false);
    }

    pub fn show_trash(self: &Rc<Self>, trash: bool) {
        self.trash_asked.set(trash);
        self.refresh();
    }

    /// Changes a flight, then shows it so; `failed` is told why it wasn't
    pub fn change(
        self: &Rc<Self>,
        id: &str,
        change: Change,
        done: impl FnOnce(Result<(), String>) + 'static,
    ) {
        let Some(held) = self.held() else {
            return;
        };
        let (shelf, id) = (self.clone(), id.to_owned());
        let change = async move {
            let library = held.library();
            let ids = [id.clone()];
            let changed = work(async move {
                match change {
                    Change::Edit(edit) => {
                        library.edit(&ids, &edit).await?;
                        // It may not be among those found any more
                        return Ok(Some(library.detail(&ids[0]).await?.row));
                    }
                    Change::Remove => library.delete(&ids).await?,
                    Change::Restore => library.restore(&ids).await?,
                    Change::Erase => library.purge(&ids).await?,
                }
                Ok(None)
            });
            let changed = changed.await.map(|row| {
                let number = shelf.numbers.borrow().get(&id).copied();
                let entry = row.map(|row| shelf.entry(row));
                shelf.rows.update(|rows| {
                    let rows = Rc::make_mut(rows);
                    match (number, entry) {
                        (Some(number), Some(entry)) => drop(rows.insert(number, entry)),
                        (Some(number), None) => drop(rows.remove(&number)),
                        _ => {}
                    }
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

/// What is done to a flight
pub enum Change {
    /// Its name, color, tags or notes
    Edit(Edit),
    /// To the trash, or for good without one
    Remove,
    Restore,
    /// Out of the trash, for good
    Erase,
}
