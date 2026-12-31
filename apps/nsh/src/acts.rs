//! What a right click offers on flights, of the list or in their tab, and what the user writes
//! about them where they were pressed.

use std::rc::Rc;

use dronerefly_library::FlightRow;
use nsh_base::ContextMenuElement;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::dates;
use crate::export;
use crate::flights::Entry;
use crate::icons;
use crate::info::{color_in_common, colors, finder, note_card, paint, told};
use crate::menu::{Row, floating, menu_on};
use crate::shelf::Shelf;

/// What is written in place of the menu
#[derive(Debug, Clone, Copy, PartialEq)]
enum Writing {
    /// Of all the flights asked about
    Tags,
    /// Of the only one
    Note,
    Date,
}

#[derive(Clone, PartialEq)]
pub struct Asked {
    pub of: Vec<Rc<Entry>>,
    /// They are in the trash
    pub trash: bool,
}

#[derive(Clone, Copy)]
pub struct Acts {
    writing: Signal<Option<Writing>>,
    /// The flights asked about last, and where
    ids: Signal<Rc<Vec<usize>>>,
    at: Signal<Point<Points>>,
}

impl Acts {
    pub fn new() -> Acts {
        Acts {
            writing: signal(None),
            ids: signal(Rc::default()),
            at: signal(Point::default()),
        }
    }

    /// Puts on what shows flights the menu of those that `asked` tells
    pub fn menu(
        &self,
        tabs: &Rc<Tabs>,
        on: View,
        open: Signal<bool>,
        asked: impl Fn() -> Option<Asked> + 'static,
    ) -> ContextMenuElement {
        let (acts, tabs, asked) = (*self, tabs.clone(), Rc::new(asked));
        let of = asked.clone();
        let ask = move |at| {
            let Some(asked) = asked() else {
                return false;
            };
            let ids = asked.of.iter().map(|entry| entry.id).collect();
            batch(|| {
                acts.writing.set(None);
                acts.ids.set(Rc::new(ids));
                acts.at.set(at);
            });
            true
        };
        menu_on(on, open, ask, move || {
            of().map_or(Vec::new(), |asked| actions(&tabs, &asked, acts.writing))
        })
    }

    /// Has the date of this flight written, where it was pressed
    pub fn date(&self, id: usize, at: Point<Points>) {
        batch(|| {
            self.ids.set(Rc::new(vec![id]));
            self.at.set(at);
            self.writing.set(Some(Writing::Date));
        });
    }
}

/// What is written, over the window
pub fn layer(tabs: &Rc<Tabs>) -> View {
    let Acts { writing, ids, at } = tabs.acts;
    let rows = tabs.shelf.rows;
    let of = computed(move || {
        let ids = ids.get();
        rows.with(|rows| ids.iter().filter_map(|id| rows.get(id).cloned()).collect())
    });
    let one = told(tabs, move || ids.with(|ids| ids.first().copied()));
    let tabs = tabs.clone();
    view().child(dynamic(move || {
        let which = writing.get()?;
        let tabs = tabs.clone();
        let open = signal(true);
        effect(move || {
            if !open.get() {
                writing.set(None);
            }
        });
        let content = untracked(|| match which {
            Writing::Tags => finder(&tabs, of, open),
            Writing::Note => note_card(&tabs, one, open),
            Writing::Date => dates::card(&tabs, one, open),
        });
        let side = move || match which {
            Writing::Date => dates::side(at.get()),
            Writing::Tags | Writing::Note => (Placement::Bottom, Align::Start),
        };
        let written = overlay()
            .anchor_point(move || at.get())
            .placement(move || side().0)
            .align(move || side().1)
            .on_press_outside(move |_: &Point<Points>| open.set(false))
            .child(floating(content));
        Some(written.into_element())
    }))
}

fn actions(tabs: &Rc<Tabs>, asked: &Asked, writing: Signal<Option<Writing>>) -> Vec<Row> {
    let of = &asked.of;
    let choice = |icon: &'static str, name: &'static str, act: fn(&Rc<Tabs>, &[Rc<Entry>])| {
        let (tabs, of) = (tabs.clone(), of.clone());
        Row::act(icon, name, "", move || act(&tabs, &of))
    };
    if asked.trash {
        let mut rows = Vec::new();
        if untracked(|| tabs.shelf.deletes(&of[0].row)) {
            rows.push(choice(icons::RESET, "Restore", |tabs, of| {
                tabs.restore(&of[0])
            }));
        }
        if tabs.shelf.can.with_untracked(|can| can.purge) {
            rows.push(choice(icons::TRASH, "Delete permanently", |tabs, of| {
                tabs.erase(&of[0]);
            }));
        }
        return rows;
    }
    // A tab may show a flight of another library than the one listed
    let ours = tabs
        .shelf
        .rows
        .with_untracked(|rows| of.iter().all(|entry| rows.contains_key(&entry.id)));
    let all = |may: fn(&Shelf, &FlightRow) -> bool| {
        ours && untracked(|| of.iter().all(|entry| may(&tabs.shelf, &entry.row)))
    };
    let (alone, edits) = (of.len() == 1, all(Shelf::edits));
    let mut rows = Vec::new();
    if !alone {
        rows.push(Row::Heading(format!("{} flights", of.len()).into()));
    }
    if edits {
        let (tabs, of) = (tabs.clone(), of.clone());
        rows.push(Row::Drawn(Rc::new(move |close| {
            let (tabs, of) = (tabs.clone(), of.clone());
            let now = color_in_common(&of);
            let pick = move |color| {
                close();
                paint(&tabs, &of, color);
            };
            colors(move || now, Rc::new(pick)).px(px(8.0)).pb(px(4.0))
        })));
    }
    if alone {
        rows.push(choice(icons::OPEN, "Open", |tabs, of| {
            tabs.open(&of[0], true)
        }));
    }
    if edits {
        rows.push(Row::act(icons::TAG, "Tags", "", move || {
            writing.set(Some(Writing::Tags));
        }));
    }
    if edits && alone {
        rows.push(Row::act(icons::NOTE, "Note", "", move || {
            writing.set(Some(Writing::Note));
        }));
        if all(Shelf::dates) && dates::is_open(&of[0]) {
            rows.push(Row::act(icons::CALENDAR, "Date", "", move || {
                writing.set(Some(Writing::Date));
            }));
        }
        rows.push(choice(icons::PENCIL, "Rename", |tabs, of| {
            tabs.rename(&of[0])
        }));
    }
    rows.push(choice(icons::EXPORT, "Export", |tabs, of| {
        export::ask(tabs, of.to_vec())
    }));
    if all(Shelf::deletes) {
        let remove = match tabs.shelf.has_trash.get_untracked() {
            true => "Move to trash",
            false => "Remove",
        };
        rows.push(choice(icons::TRASH, remove, |tabs, of| tabs.remove(of)));
    }
    rows
}
