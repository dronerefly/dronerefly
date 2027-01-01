//! The flights open when the app is left, opened again at the next start.

use std::path::PathBuf;
use std::rc::Rc;

use dronerefly_library::FlightState;
use nsh_core::prelude::*;
use nsh_core::storage::Storage;
use serde::{Deserialize, Serialize};

use crate::app::Tabs;
use crate::flights::Entry;
use crate::shelf::State;

const NAME: &str = "session";

/// The tabs of one library: those of the others are left out, for it to be the only one opened
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    library: PathBuf,
    /// The ids of the flights, in the order of the tabs
    flights: Vec<String>,
    /// None for the overview
    shown: Option<String>,
    /// The one only looked at
    passing: Option<String>,
}

/// Opens the flights again once the library is there, then keeps those open
pub fn start(tabs: &Rc<Tabs>) {
    let read = |json: String| serde_json::from_str::<Kept>(&json).ok();
    let kept = Storage::get_item(NAME).and_then(read).unwrap_or_default();
    let (tabs, begun) = (tabs.clone(), signal(false));
    let state = tabs.shelf.state;
    effect(move || {
        if state.get() != State::Open || begun.get_untracked() {
            return;
        }
        begun.set(true);
        let (of, kept) = (tabs.clone(), kept.clone());
        tabs.shelf.spawn(async move {
            open_again(&of, kept).await;
            // Not before: those still to open would be forgotten
            of.owner.run(|| keep(&of));
        });
    });
}

async fn open_again(tabs: &Rc<Tabs>, kept: Kept) {
    if kept.library != tabs.libraries.current.get_untracked() {
        return;
    }
    let Some(held) = tabs.shelf.held() else {
        return;
    };
    let found = tabs.shelf.rows.get_untracked();
    let entry = |id: &String| -> Option<Rc<Entry>> {
        let is_it = |entry: &&Rc<Entry>| entry.row.id == *id && entry.row.deleted_at.is_none();
        let entry = found.values().find(is_it)?;
        (entry.row.state == FlightState::Ready).then(|| entry.clone())
    };
    let entries: Vec<_> = kept.flights.iter().filter_map(entry).collect();
    let is_shown = |entry: &Rc<Entry>| kept.shown.as_ref() == Some(&entry.row.id);
    // The one to look at first
    let mut order: Vec<_> = entries.iter().collect();
    order.sort_by_key(|entry| !is_shown(entry));
    let places: Vec<usize> = entries.iter().map(|entry| entry.id).collect();
    for entry in order {
        // One that can't be read any more says so once it is asked for
        let Ok(flight) = held.flight(&entry.row).await else {
            continue;
        };
        let passes = kept.passing.as_ref() == Some(&entry.row.id);
        tabs.bring_back(entry, &flight, &places, passes, is_shown(entry));
    }
}

fn keep(tabs: &Rc<Tabs>) {
    let tabs = tabs.clone();
    effect(move || {
        let open = tabs.open.get();
        let (shown, passing) = (tabs.shown.get(), tabs.passing());
        // While another library opens, the tabs are those of the one before
        if tabs.shelf.state.get() != State::Open {
            return;
        }
        let Some(held) = tabs.shelf.held() else {
            return;
        };
        let own = open.iter().map(|tab| &tab.entry);
        let own = own.filter(|entry| entry.home.as_ref() == Some(&held));
        let named = |id: Option<usize>| {
            let entry = own.clone().find(|entry| Some(entry.id) == id)?;
            Some(entry.row.id.clone())
        };
        let kept = Kept {
            library: tabs.libraries.current.get_untracked(),
            flights: own.clone().map(|entry| entry.row.id.clone()).collect(),
            shown: named(shown),
            passing: named(passing),
        };
        if let Ok(json) = serde_json::to_string(&kept) {
            let _ = Storage::set_item(NAME, json);
        }
    });
}
