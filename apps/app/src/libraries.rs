//! The libraries, of this computer and of servers: the list of them, the one shown, and those made,
//! opened, taken off the list or erased.

#[cfg(not(target_arch = "wasm32"))]
use dronerefly_library_local::has_database;
use nsh_core::prelude::*;
use nsh_core::storage::Storage;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::app::Tabs;
#[cfg(not(target_arch = "wasm32"))]
use crate::folders::{ask_folder, ask_new, close_unused, own_folder};
use crate::icons::{self, icon};
use crate::look::{self, Clicked, RADIUS, small};
use crate::menu::Row;
use crate::opening::{self, LogFile};
use crate::preferences::{self, Page};
use crate::servers::{self, OnServer, Server};
use crate::shelf::{State, Wanted};

const NAME: &str = "libraries";
/// Over the libraries that aren't on a server
pub const HERE: &str = if cfg!(target_arch = "wasm32") {
    "This page"
} else {
    "This computer"
};
/// Where the flights that go with the page are, which have no folder
#[cfg(target_arch = "wasm32")]
pub const SESSION: &str = "session";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// As it was called when it was last open
    pub name: String,
    pub path: PathBuf,
    /// Where it was being moved when the app stopped: it is whole in one or the other
    #[serde(default)]
    moving_to: Option<PathBuf>,
    /// The library of a server, whose folder is what is kept of it here
    #[serde(default)]
    pub on: Option<OnServer>,
}

impl Place {
    pub fn new(name: String, path: PathBuf) -> Place {
        Place {
            name,
            path,
            moving_to: None,
            on: None,
        }
    }

    pub fn on_server(name: String, path: PathBuf, on: OnServer) -> Place {
        Place {
            on: Some(on),
            ..Place::new(name, path)
        }
    }

    /// Where it is, if the app stopped while it moved
    #[cfg(not(target_arch = "wasm32"))]
    fn settle(&mut self) {
        if let Some(to) = self.moving_to.take()
            && !has_database(&self.path)
            && has_database(&to)
        {
            self.path = to;
        }
    }
}

/// As it is kept from one start to the next
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    places: Vec<Place>,
    servers: Vec<Server>,
    current: PathBuf,
}

#[cfg(target_arch = "wasm32")]
impl Kept {
    /// What this page shows of it: the libraries of the server that gave it alone, else its own
    /// flights and the servers signed in to. Gives whether a server gave it.
    fn on_the_page(&mut self) -> bool {
        let given = servers::of_the_page();
        self.places.retain(|place| match (&place.on, &given) {
            (Some(on), Some(server)) => on.server == server.address,
            (on, _) => on.is_some(),
        });
        let served = given.is_some();
        match given {
            Some(server) => {
                let mut before = self.servers.iter();
                let before = before.find(|known| known.address == server.address);
                let known = before.cloned().unwrap_or_default();
                self.servers = vec![Server {
                    account: known.account,
                    page: known.page,
                    manage: known.manage,
                    ..server
                }];
            }
            None => {
                let own = Place::new("This session".to_owned(), SESSION.into());
                self.places.insert(0, own);
            }
        }
        if !self.places.iter().any(|place| place.path == self.current) {
            let first = self.places.first().map(|place| place.path.clone());
            self.current = first.unwrap_or_default();
        }
        served
    }
}

#[derive(Clone, Copy)]
pub struct Libraries {
    pub places: Signal<Vec<Place>>,
    /// Those signed in to, or signed out of
    pub servers: Signal<Vec<Server>>,
    /// The folder of the one shown
    pub current: Signal<PathBuf>,
    /// The page came from a server: it has the libraries of this one alone
    pub served: bool,
}

impl Libraries {
    pub fn new() -> Libraries {
        let read = |json: String| serde_json::from_str::<Kept>(&json).ok();
        let mut kept = Storage::get_item(NAME).and_then(read).unwrap_or_default();
        #[cfg(not(target_arch = "wasm32"))]
        for place in &mut kept.places {
            let shown = kept.current == place.path;
            place.settle();
            if shown {
                kept.current.clone_from(&place.path);
            }
        }
        #[cfg(target_arch = "wasm32")]
        let served = kept.on_the_page();
        #[cfg(not(target_arch = "wasm32"))]
        let served = false;
        Libraries {
            places: signal(kept.places),
            servers: signal(kept.servers),
            current: signal(kept.current),
            served,
        }
    }

    pub fn place(&self, path: &Path) -> Option<Place> {
        let place = |places: &Vec<Place>| places.iter().find(|place| place.path == path).cloned();
        self.places.with_untracked(place)
    }

    /// Keeps where a library goes, until it is there
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_moving(&self, path: &Path, to: Option<PathBuf>) {
        self.places.update(|places| {
            if let Some(place) = places.iter_mut().find(|place| place.path == path) {
                place.moving_to = to;
            }
        });
    }

    /// A library is in another folder
    #[cfg(not(target_arch = "wasm32"))]
    pub fn moved(&self, from: &Path, to: &Path) {
        self.places.update(|places| {
            if let Some(place) = places.iter_mut().find(|place| place.path == from) {
                to.clone_into(&mut place.path);
            }
        });
        if self.current.get_untracked() == from {
            self.current.set(to.to_owned());
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn has(&self, path: &Path) -> bool {
        self.place(path).is_some()
    }

    /// The last one of this computer stays: there is always one to add flights to
    #[cfg(not(target_arch = "wasm32"))]
    pub fn can_remove(&self) -> bool {
        self.places
            .with(|places| places.iter().filter(|place| place.on.is_none()).count() > 1)
    }

    pub fn is_empty(&self) -> bool {
        self.places.with_untracked(Vec::is_empty)
    }

    /// Where the one shown is, on a server
    pub fn shown_on(&self) -> Option<OnServer> {
        self.place(&self.current.get_untracked())?.on
    }

    pub fn is_on_server(&self) -> bool {
        let Libraries {
            places,
            current,
            served,
            ..
        } = *self;
        served
            || current.with(|current| {
                places.with(|places| {
                    let place = places.iter().find(|place| place.path == *current);
                    place.is_some_and(|place| place.on.is_some())
                })
            })
    }

    pub fn server(&self, address: &str) -> Option<Server> {
        self.servers.with(|servers| {
            let server = servers.iter().find(|server| server.address == address);
            server.cloned()
        })
    }

    /// What a server is called, told apart from another one of the same name
    pub fn called(&self, address: &str) -> String {
        self.servers.with(|servers| {
            let Some(server) = servers.iter().find(|server| server.address == address) else {
                return address.to_owned();
            };
            let same = |other: &&Server| other.title() == server.title();
            match servers.iter().filter(same).count() {
                0 | 1 => server.title().to_owned(),
                _ => format!("{} ({})", server.title(), server.host),
            }
        })
    }

    /// The folders of the libraries of a server
    pub fn of_server(&self, address: &str) -> Vec<PathBuf> {
        self.places.with_untracked(|places| {
            let is_there =
                |place: &&Place| place.on.as_ref().is_some_and(|on| on.server == address);
            let paths = places.iter().filter(is_there);
            paths.map(|place| place.path.clone()).collect()
        })
    }
}

/// Opens the library shown last, or the first one the server of the page offers
#[cfg(target_arch = "wasm32")]
pub fn start(tabs: &Rc<Tabs>) {
    keep(tabs);
    match tabs.libraries.is_empty() {
        true => servers::enter(tabs),
        false => show(tabs, false, false),
    }
    servers::start(tabs);
}

/// Keeps the list from now on, each library under the name it has now
pub fn keep(tabs: &Tabs) {
    let Libraries {
        places, current, ..
    } = tabs.libraries;
    let (name, state) = (tabs.shelf.name, tabs.shelf.state);
    let servers = tabs.libraries.servers;
    effect(move || {
        let mut kept = Kept {
            servers: servers.get(),
            places: places.get(),
            current: current.get(),
        };
        if state.get() == State::Open {
            rename_in(&mut kept.places, &kept.current, name.get());
        }
        if let Ok(json) = serde_json::to_string(&kept) {
            let _ = Storage::set_item(NAME, json);
        }
    });
    if tabs.libraries.served {
        return;
    }
    // Those another tab of the browser added or removed, each showing its own
    Storage::on_change(move |change| {
        if change.key() == Some(NAME)
            && let Some(kept) = Storage::get_item(NAME)
            && let Ok(kept) = serde_json::from_str::<Kept>(&kept)
        {
            batch(|| {
                servers.set(kept.servers);
                places.set(kept.places);
            });
        }
    });
}

fn rename_in(places: &mut [Place], path: &Path, name: String) {
    if let Some(place) = places.iter_mut().find(|place| place.path == path) {
        place.name = name;
    }
}

/// Opens the current library
pub fn show(tabs: &Rc<Tabs>, create: bool, take: bool) {
    let path = tabs.libraries.current.get_untracked();
    let Some(Place { name, path, on, .. }) = tabs.libraries.place(&path) else {
        return;
    };
    let server = on.as_ref().map(|on| on.server.clone());
    // It opens at the end of what is done to it
    #[cfg(not(target_arch = "wasm32"))]
    if tabs.upkeep.holds(&path) {
        tabs.shelf.leave();
        return tabs.shelf.name.set(name);
    }
    tabs.shelf.open(Wanted {
        root: path,
        name,
        create,
        take,
        on,
    });
    // What the server offers may have changed since
    if let Some(address) = server {
        let of = tabs.clone();
        tabs.shelf.spawn(async move {
            if let Ok(remote) = servers::remote(&address).await {
                servers::offers(&of, remote).await;
            }
        });
    }
}

/// Tries again to open the current library, `take` though another computer has it
pub fn again(tabs: &Rc<Tabs>, take: bool) {
    show(tabs, false, take);
}

/// Shows another library. The flights open stay in their tabs.
pub fn switch(tabs: &Rc<Tabs>, path: &Path) {
    go_to(tabs, path, false);
}

pub fn go_to(tabs: &Rc<Tabs>, path: &Path, create: bool) {
    let Libraries {
        places, current, ..
    } = tabs.libraries;
    tabs.show(None);
    if current.get_untracked() == path && !create {
        return;
    }
    if tabs.shelf.state.get_untracked() == State::Open {
        let (before, name) = (current.get_untracked(), tabs.shelf.name.get_untracked());
        places.update(|places| rename_in(places, &before, name));
    }
    tabs.picked.clear();
    current.set(path.to_owned());
    show(tabs, create, false);
    #[cfg(not(target_arch = "wasm32"))]
    close_unused(tabs);
}

/// One of a few things to do, in a dialog
pub fn choice(path: &'static str, name: String, act: impl Fn() + 'static) -> View {
    view()
        .flex_row()
        .items_center()
        .min_h(px(40.0))
        .px(px(12.0))
        .gap(px(10.0))
        .rounded(px(RADIUS))
        .hover(|s| s.bg(look::hover()))
        .label(name.clone())
        .on_click(act)
        .child(icon(path).size(px(16.0)).text_color(look::ink_2()))
        .child(text(name).flex_1().number_of_lines(1u32))
}

/// Closes the tabs of a library
pub fn close_tabs(tabs: &Rc<Tabs>, path: &Path) {
    let open = tabs.open.get_untracked();
    for tab in open {
        let home = tab.entry.home.as_ref().and_then(|home| home.root());
        if home.as_deref() == Some(path) {
            tabs.close(tab.entry.id);
        }
    }
}

/// Closes the tabs of libraries, and shows another one if one of them was the one shown
pub fn leave_all(tabs: &Rc<Tabs>, paths: &[PathBuf]) {
    for path in paths {
        close_tabs(tabs, path);
    }
    let Libraries {
        places, current, ..
    } = tabs.libraries;
    if paths.contains(&current.get_untracked()) {
        let other = |places: &Vec<Place>| {
            let mut others: Vec<_> = places
                .iter()
                .filter(|place| !paths.contains(&place.path))
                .collect();
            // Those of this computer open without a network
            others.sort_by_key(|place| place.on.is_some());
            others.first().map(|place| place.path.clone())
        };
        if let Some(other) = places.with_untracked(other) {
            switch(tabs, &other);
        }
    }
}

/// Takes libraries of a server off the list
pub fn take_off(tabs: &Rc<Tabs>, paths: &[PathBuf]) {
    if paths.is_empty() {
        return;
    }
    leave_all(tabs, paths);
    let places = tabs.libraries.places;
    places.update(|places| places.retain(|place| !paths.contains(&place.path)));
}

/// The rows of the menu under the name of the library
pub fn rows(tabs: &Rc<Tabs>) -> Vec<Row> {
    let mut rows = shown_rows(tabs);
    rows.push(Row::Line);
    match tabs.libraries.served {
        true => rows.extend(account_rows(tabs)),
        false => rows.extend(adding(tabs)),
    }
    rows.push(Row::Line);
    rows
}

/// The libraries themselves, under where they are
pub fn shown_rows(tabs: &Rc<Tabs>) -> Vec<Row> {
    let Libraries {
        places, current, ..
    } = tabs.libraries;
    let (places, current) = (places.get(), current.get());
    let shelf = &tabs.shelf;
    let trouble = trouble(tabs);
    let row = |place: Place| {
        let on = place.path == current;
        let name = match on {
            true => shelf.name.get(),
            false => place.name.clone(),
        };
        let of = tabs.clone();
        let says = trouble.filter(|_| on).unwrap_or_default();
        Row::Place {
            icon: icon_of(&place, !says.is_empty()),
            name,
            says,
            on,
            pick: Rc::new(move || switch(&of, &place.path)),
        }
    };
    let servers = tabs.libraries.servers.get();
    let mut rows = Vec::new();
    if !tabs.libraries.served && (cfg!(not(target_arch = "wasm32")) || !servers.is_empty()) {
        rows.push(Row::Heading(HERE.into()));
    }
    let here = places.iter().filter(|place| place.on.is_none());
    rows.extend(here.cloned().map(row));
    for server in servers {
        let is_there = |place: &&Place| {
            let on = place.on.as_ref();
            on.is_some_and(|on| on.server == server.address)
        };
        let there: Vec<_> = places.iter().filter(is_there).cloned().collect();
        rows.push(Row::Heading(tabs.libraries.called(&server.address).into()));
        if there.is_empty() {
            let of = tabs.clone();
            rows.push(Row::act(icons::CLOUD, "No library yet", "", move || {
                preferences::open(&of, Page::Libraries);
            }));
        }
        rows.extend(there.into_iter().map(row));
    }
    rows
}

/// The ways to have another library
pub fn adding(tabs: &Rc<Tabs>) -> Vec<Row> {
    let mut rows = Vec::new();
    #[cfg(not(target_arch = "wasm32"))]
    if own_folder().is_some() {
        let (new, folder) = (tabs.clone(), tabs.clone());
        rows.extend([
            Row::act(icons::PLUS, "New library", "", move || ask_new(&new, None)),
            Row::act(icons::FOLDER, "Open library", "", move || {
                ask_folder(&folder);
            }),
            Row::Line,
        ]);
    }
    let of = tabs.clone();
    rows.push(Row::act(icons::CLOUD, "Connect to server", "", move || {
        servers::ask(&of);
    }));
    rows
}

/// What the user is to the server that gave the page
pub fn account_rows(tabs: &Rc<Tabs>) -> Vec<Row> {
    let servers = tabs.libraries.servers.get();
    let Some(server) = servers.into_iter().next() else {
        return Vec::new();
    };
    let goes = |icon, name, page: Option<String>| {
        page.map(|page| Row::act(icon, name, "", move || servers::open_page(&page)))
    };
    let (of, address) = (tabs.clone(), server.address);
    let out = Row::act(icons::OUT, "Sign out", "", move || {
        servers::sign_out(&of, &address, false);
    });
    let account = goes(icons::USER, "Your account", server.page);
    let manage = goes(icons::LIBRARY, "Manage the server", server.manage);
    account.into_iter().chain(manage).chain([out]).collect()
}

/// The icon of where a library is
pub fn icon_of(place: &Place, is_in_trouble: bool) -> &'static str {
    match (&place.on, is_in_trouble) {
        (None, _) => icons::HERE,
        (Some(_), false) => icons::CLOUD,
        (Some(_), true) => icons::CLOUD_OFF,
    }
}

/// What is out of the ordinary with the library shown, in two or three words
pub fn trouble(tabs: &Tabs) -> Option<&'static str> {
    use dronerefly_library::LibraryError;

    let shelf = &tabs.shelf;
    match shelf.state.get() {
        State::Closed(error) => Some(match error {
            // It offers none
            LibraryError::NotFound(_) if tabs.libraries.served => return None,
            LibraryError::Unavailable(_) if tabs.libraries.is_on_server() => "Unreachable",
            LibraryError::Unavailable(_) => "Not found",
            LibraryError::SignedOut => "Signed out",
            LibraryError::NoAccess => "No access",
            LibraryError::InUse(_) => "In use",
            LibraryError::Newer => "Update required",
            LibraryError::Damaged(_) => "Damaged",
            _ => "Unavailable",
        }),
        State::Open if shelf.away.get().is_some() => Some("Offline"),
        _ => None,
    }
}

/// Adds logs to another library than the one shown, which takes none
pub fn ask_where(tabs: &Rc<Tabs>, files: Vec<LogFile>) {
    let name = tabs.shelf.name.get_untracked();
    let why = match untracked(|| tabs.shelf.away.get()).is_some() {
        true => format!("{name} is offline."),
        false => format!("You have read-only access to {name}."),
    };
    let title = match files.len() {
        1 => "Choose a library for this log",
        _ => "Choose a library for these logs",
    };
    let current = tabs.libraries.current.get_untracked();
    let mut places = tabs.libraries.places.get_untracked();
    places.retain(|place| place.path != current && place.on.as_ref().is_none_or(|on| on.adds));
    if places.is_empty() {
        return tabs.opening.fail(why);
    }
    places.sort_by_key(|place| place.on.is_some());
    let files = Rc::new(RefCell::new(files));
    let (tabs, dialogs) = (tabs.clone(), tabs.dialogs);
    dialogs.show(title, 440.0, move || {
        let choices = places.iter().cloned().map(|place| {
            let (tabs, files) = (tabs.clone(), files.clone());
            choice(icon_of(&place, false), place.name.clone(), move || {
                dialogs.close();
                switch(&tabs, &place.path);
                opening::open(&tabs, files.take());
            })
        });
        view()
            .px(px(8.0))
            .pb(px(10.0))
            .child(small(why.clone()).px(px(12.0)).pb(px(8.0)))
            .children(choices.collect::<Vec<_>>())
    });
}
