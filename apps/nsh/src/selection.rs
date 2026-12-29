//! The flights selected in the list, which its menu acts on all at once. One alone is the one
//! shown; selecting several changes nothing elsewhere.

use std::rc::Rc;

use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::flights::Entry;

#[derive(Clone, Copy)]
pub struct Selection {
    ids: Signal<Rc<Vec<usize>>>,
    /// Where a range starts: the last one pressed alone
    from: Signal<Option<usize>>,
}

impl Selection {
    pub fn new() -> Selection {
        Selection {
            ids: signal(Rc::default()),
            from: signal(None),
        }
    }

    pub fn has(&self, id: usize) -> bool {
        self.ids.with(|ids| ids.contains(&id))
    }

    pub fn ids(&self) -> Rc<Vec<usize>> {
        self.ids.get()
    }

    pub fn only(&self, id: usize) {
        self.from.set(Some(id));
        self.ids.set(Rc::new(vec![id]));
    }

    pub fn toggle(&self, id: usize) {
        self.from.set(Some(id));
        self.ids.update(|ids| {
            let ids = Rc::make_mut(ids);
            match ids.iter().position(|one| *one == id) {
                Some(at) => drop(ids.remove(at)),
                None => ids.push(id),
            }
        });
    }

    /// From the last one pressed to this one, in the order they are listed
    pub fn reach(&self, id: usize, listed: &[usize]) {
        let place = |id| listed.iter().position(|one| *one == id);
        let from = self.from.get_untracked().and_then(place);
        let (Some(from), Some(to)) = (from, place(id)) else {
            return self.only(id);
        };
        let range = &listed[from.min(to)..=from.max(to)];
        self.ids.set(Rc::new(range.to_vec()));
    }

    pub fn all(&self, listed: Vec<usize>) {
        self.ids.set(Rc::new(listed));
    }

    /// The flight shown is the one selected, unless several are
    pub fn follow(&self, shown: Option<usize>) {
        if self.ids.with_untracked(|ids| ids.len() > 1) {
            return;
        }
        match shown {
            Some(id) => self.only(id),
            None => self.clear(),
        }
    }

    pub fn clear(&self) {
        self.from.set(None);
        self.ids.set(Rc::default());
    }
}

/// The flights selected, as they are now, of those listed: nothing is done to one that isn't seen
pub type Chosen = Memo<Vec<Rc<Entry>>>;

pub fn chosen(tabs: &Tabs) -> Chosen {
    let (picked, shelf) = (tabs.picked, &tabs.shelf);
    let (found, rows, trash) = (shelf.found, shelf.rows, shelf.trash);
    computed(move || {
        let ids = picked.ids();
        if ids.is_empty() || trash.get() {
            return Vec::new();
        }
        let found = found.get();
        let of = found.iter().filter(|entry| ids.contains(&entry.id));
        rows.with(|rows| {
            of.map(|entry| rows.get(&entry.id).unwrap_or(entry).clone())
                .collect()
        })
    })
}
