//! The list of the libraries, where each is, and the one that takes the logs the current one
//! doesn't.

use dronerefly_flight_views::internal::widgets::Tone;
use std::path::{Path, PathBuf};

use dronerefly_library::Edit;
use serde::{Deserialize, Serialize};

use super::widths::Widths;
use super::{Asked, Libraries};

/// What is kept between launches
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub places: Vec<Place>,
    pub current: usize,
    pub widths: Widths,
    pub view: LibraryView,
    /// The map of the flights is aerial imagery
    pub satellite: bool,
    /// Those the user signed in to
    pub servers: Vec<Server>,
    /// What a server didn't answer to, sent when it does
    pub unsent: Vec<Unsent>,
}

/// A change that didn't reach its server
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unsent {
    /// The [`Place::path`] of its library
    pub library: PathBuf,
    pub flights: Vec<String>,
    pub edit: Edit,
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
    /// Its folder, or where what is seen of it is kept when it is on a server
    pub path: PathBuf,
    pub on: Option<OnServer>,
    /// It lasts as long as the app, and has no folder
    pub in_memory: bool,
    /// The library that takes the logs this one doesn't
    pub instead: Option<PathBuf>,
    /// Where it was being moved when the app stopped: it is in one or the other
    pub moving_to: Option<PathBuf>,
}

/// A server the user signed in to
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub address: String,
    /// As people call it
    pub host: String,
    pub account: Option<String>,
    /// The page of the account
    pub page: Option<String>,
    /// The page where libraries are made, for those who may
    pub manage: Option<String>,
}

/// Where a library that isn't on this computer is
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OnServer {
    /// The address of its [`Server`]
    pub server: String,
    pub id: String,
    pub url: String,
    /// The user could add flights to it when it was last seen
    pub adds: bool,
    /// The page of its members, for those who manage them
    pub manage: Option<String>,
}

impl Libraries {
    /// The server of the current library
    pub fn server(&self) -> Option<&Server> {
        let place = self.kept.places.get(self.kept.current)?;
        self.server_of(place)
    }

    pub fn server_of(&self, place: &Place) -> Option<&Server> {
        let address = &place.on.as_ref()?.server;
        let mut servers = self.kept.servers.iter();
        servers.find(|server| server.address == *address)
    }

    pub(super) fn position(&self, path: &Path) -> Option<usize> {
        self.kept.places.iter().position(|place| place.path == path)
    }

    /// The other libraries that take flights
    pub(super) fn destinations(&self) -> Vec<usize> {
        let places = self.kept.places.iter().enumerate();
        let takes = |place: &Place| place.on.as_ref().is_none_or(|on| on.adds);
        places
            .filter(|(index, place)| *index != self.kept.current && takes(place))
            .map(|(index, _)| index)
            .collect()
    }

    /// Takes a library off the list, and opens another one if it was the current one, new when there
    /// is no other. Gives its name.
    pub(super) fn take_off(&mut self, index: usize) -> String {
        let name = self.kept.places.remove(index).name;
        self.asked.push(Asked::Save);
        if self.kept.places.is_empty() {
            self.none_left();
        } else if index == self.kept.current {
            self.kept.current = 0;
            self.open(false, None);
        } else if index < self.kept.current {
            self.kept.current -= 1;
        }
        name
    }

    /// The last library went off the list: a new one takes its place on a computer. In a browser, the
    /// one in memory always is, but on the page of a server.
    pub(super) fn none_left(&mut self) {
        self.kept.current = 0;
        self.close();
        #[cfg(not(target_arch = "wasm32"))]
        if self.served_by().is_none() {
            self.create(super::on_disk::FIRST, None);
        }
    }

    /// Asks where logs are to go, as the current library doesn't take them
    pub fn ask_where(&mut self, why: Why) {
        if self.elsewhere.is_some() {
            return;
        }
        if self.served_by().is_some() {
            self.toast(why.said(self.name()), Tone::Warning);
            return self.nowhere();
        }
        let current = self.kept.places.get(self.kept.current);
        let instead = current.and_then(|place| place.instead.clone());
        let known = instead.filter(|_| why == Why::ReadOnly);
        let destinations = self.destinations();
        let known = known.and_then(|path| self.position(&path));
        if let Some(known) = known.filter(|known| destinations.contains(known)) {
            return self.go_to(known);
        }
        self.elsewhere = Some(Elsewhere {
            same: why == Why::ReadOnly,
            why,
            to: destinations.first().copied(),
        });
    }

    /// The logs that wait go to this library
    pub(super) fn go_to(&mut self, to: usize) {
        self.keep_typed();
        self.kept.current = to;
        self.asked.push(Asked::Save);
        self.open(false, None);
    }

    /// Where the logs go was chosen
    pub(super) fn chosen_where(&mut self) {
        let Some(elsewhere) = self.elsewhere.take() else {
            return;
        };
        let Some(to) = elsewhere.to.filter(|to| *to < self.kept.places.len()) else {
            // No other one takes them: a new one, on this computer
            #[cfg(not(target_arch = "wasm32"))]
            self.create(super::on_disk::FIRST, None);
            // There, the one in memory always does
            #[cfg(target_arch = "wasm32")]
            self.nowhere();
            return;
        };
        let path = self.kept.places[to].path.clone();
        let same = elsewhere.same && elsewhere.why == Why::ReadOnly;
        if let Some(place) = self.kept.places.get_mut(self.kept.current) {
            if same {
                place.instead = Some(path);
            }
        }
        self.go_to(to);
    }

    /// The logs that wait go nowhere
    pub(super) fn nowhere(&mut self) {
        self.elsewhere = None;
        self.given.clear();
        self.asked.push(Asked::Nowhere);
    }
}

/// The question of where logs go
pub struct Elsewhere {
    pub why: Why,
    /// The library chosen
    pub to: Option<usize>,
    /// It is the same each time
    pub same: bool,
}

/// Why the current library doesn't take logs
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    ReadOnly,
    /// The server can't be reached, or the library isn't open
    NotOpen,
    /// The library refused this log
    Refused(String),
}

impl Why {
    /// Of the library of this name
    pub(super) fn said(&self, name: &str) -> String {
        match self {
            Why::ReadOnly => format!("You can look at {name}, but not add flights to it."),
            Why::NotOpen => format!("{name} can't take flights for now: it can't be reached."),
            Why::Refused(why) => why.clone(),
        }
    }
}
