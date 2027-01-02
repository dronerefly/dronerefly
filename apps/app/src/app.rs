//! The window: the flights, those open as tabs, and the one shown.

use std::cell::Cell;
use std::mem;
use std::rc::Rc;
use std::slice;
use std::sync::Arc;
use std::time::Duration;

use dronerefly_library::{Edit, Fields, FlightRow, FlightState};
use dronerefly_library_memory::Taken;
use dronerefly_model::Flight;
use dronerefly_session::Direction;
use nsh_core::FadingEdge;
use nsh_core::desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes, WindowMode};
use nsh_core::element::create_root;
use nsh_core::element::desktop::{title_bar, window as app_window, window_state};
use nsh_core::keymap::OverFocused;
use nsh_core::platform::Os;
use nsh_core::prelude::*;

use crate::about;
use crate::acts::{self, Acts, Asked};
use crate::controls::button;
use crate::current::Current;
use crate::export::{self, Exporting};
use crate::filter;
use crate::flight::{Opened, Say, flight};
use crate::flights::{Entry, waiting};
use crate::gallery::gallery;
use crate::held::{Held, NO_KEYS, sentence, told};
use crate::icons::{self, icon, logo};
use crate::info::{color_of, dot, written};
use crate::libraries::{self, Libraries};
use crate::list::{count, list, mark};
use crate::look::{self, CHROME, CONTENT, Clicked, FONT, INK, icon_button, line, pressed_icon};
use crate::menu::{Dialogs, Row};
use crate::notices::{More, Says};
use crate::opening::{self, Opening};
use crate::palette;
use crate::phone::{self, is_phone};
use crate::preferences::{self, Page};
use crate::reorder::{self, Reorder};
use crate::selection::{Chosen, Selection, chosen};
use crate::session;
use crate::settings;
use crate::shelf::{Change, Shelf};
use crate::shortcuts;
use crate::slide::{slide, slide_up};
use crate::sounds::{self, Tone};
use crate::start::start;
#[cfg(not(target_arch = "wasm32"))]
use crate::upkeep::{self, Upkeep};

pub const BAR: f32 = 40.0;

const INTER: &[u8] = crate::map::INTER;
const MONO: &[u8] = include_bytes!("../../../assets/fonts/GeistMono-Variable.ttf");

/// How long what a closed tab took outlives it
const LEFT: Duration = Duration::from_secs(1);

/// How far the name of a flight only looked at leans
const LEAN: Radians = Radians(-0.2);

/// The flights open, of those of the library
pub struct Tabs {
    pub shelf: Rc<Shelf>,
    pub libraries: Libraries,
    #[cfg(not(target_arch = "wasm32"))]
    pub upkeep: Upkeep,
    #[cfg(not(target_arch = "wasm32"))]
    pub updates: Rc<crate::updates::Updates>,
    /// The flight asked for last, while it is read, and whether its tab is to stay
    asked: Cell<Option<(usize, bool)>>,
    pub open: Signal<Vec<Rc<Opened>>>,
    /// The flight whose tab the next one takes, as it was only looked at
    passing: Signal<Option<usize>>,
    /// The flight shown; none for the overview
    pub shown: Signal<Option<usize>>,
    /// The flights selected in the list
    pub picked: Selection,
    /// The one under the pointer in the list, which the map of the flights shows apart
    pub pointed: Signal<Option<usize>>,
    /// The one picked last on that map, which the list goes to
    pub sought: Signal<Option<usize>>,
    /// Those shown, the last one first
    pub recent: Signal<Vec<usize>>,
    pub list: Signal<bool>,
    /// What a right click offers
    pub acts: Acts,
    pub dialogs: Dialogs,
    pub opening: Opening,
    pub exporting: Exporting,
    pub owner: Owner,
}

impl Tabs {
    /// Shows a flight, in its tab when it has one, else read from the library. Its tab stays when
    /// it is to be kept, else the next flight takes it.
    pub fn open(self: &Rc<Self>, entry: &Rc<Entry>, keep: bool) {
        // Already being read, as by the first press of two
        if let Some((id, kept)) = self.asked.get().filter(|(id, _)| *id == entry.id) {
            return self.asked.set(Some((id, kept || keep)));
        }
        self.asked.set(None);
        if self.is_open(entry.id) {
            if keep {
                self.keep(entry.id);
            }
            return self.show(Some(entry.id));
        }
        match entry.row.state {
            FlightState::Ready => {}
            // DJI isn't asked each time one is looked at
            FlightState::Waiting if !keep => return self.tell_waiting(entry),
            FlightState::Waiting => return self.open_waiting(entry),
            FlightState::Failed => {
                let why = entry.row.error.clone();
                let says = why.unwrap_or(format!("Couldn't read {}.", entry.title));
                return self.opening.fail(says);
            }
        }
        let Some(held) = entry.home.clone() else {
            return;
        };
        self.asked.set(Some((entry.id, keep)));
        let (tabs, entry) = (self.clone(), entry.clone());
        self.owner.run(|| {
            spawn(async move {
                let read = held.flight(&entry.row).await;
                // Another one was asked for since
                let Some((_, kept)) = tabs.asked.get().filter(|(id, _)| *id == entry.id) else {
                    return;
                };
                tabs.asked.set(None);
                match read {
                    Ok(flight) => {
                        // Pressed a second time meanwhile, it still takes the tab it was to take
                        tabs.show_flight(&entry, &flight, keep);
                        if kept {
                            tabs.keep(entry.id);
                        }
                    }
                    Err(why) => tabs.opening.fail(why),
                }
            })
        });
    }

    /// Shows a flight in place of the only one open, even one that was to stay
    pub fn open_alone(self: &Rc<Self>, entry: &Rc<Entry>) {
        let only = self.open.with_untracked(|open| match &open[..] {
            [only] => Some(only.entry.id),
            _ => None,
        });
        if only.is_some() {
            self.passing.set(only);
        }
        self.open(entry, false);
    }

    /// Asks for the keys of an encrypted flight, then shows it, or tells why it still waits
    fn open_waiting(self: &Rc<Self>, entry: &Rc<Entry>) {
        let has_key = !cfg!(target_arch = "wasm32") && has_key();
        let has_key = has_key && !entry.is_on_server();
        let Some(held) = entry.home.clone().filter(|_| has_key) else {
            return self.tell_waiting(entry);
        };
        let (tabs, entry) = (self.clone(), entry.clone());
        self.shelf.spawn(async move {
            let row = match held.read_again(&entry.row.id).await {
                Ok(row) => row,
                Err(error) => return tabs.opening.fail(told(&error)),
            };
            tabs.shelf.refresh();
            match row.state {
                FlightState::Waiting => tabs.tell_waiting(&tabs.shelf.entry(Some(&held), row)),
                _ => tabs.open(&tabs.shelf.entry(Some(&held), row), true),
            }
        });
    }

    /// Says why a flight waits, with the way to the key when there is none
    pub fn tell_waiting(self: &Rc<Self>, entry: &Entry) {
        let tabs = self.clone();
        let settings = |name| {
            let open = move || preferences::open(&tabs, Page::Dji);
            More::Act(name, Rc::new(open))
        };
        let more = match untracked(waiting) {
            _ if cfg!(target_arch = "wasm32") || entry.is_on_server() => More::Nothing,
            (_, true) => settings("Change key"),
            _ if has_key() => More::Nothing,
            _ => settings("Add key"),
        };
        let says = why_waiting(entry, &entry.title).tone(Tone::Warning);
        self.opening.say(says, more);
    }

    /// Shows a flight already read
    pub fn show_flight(self: &Rc<Self>, entry: &Rc<Entry>, flight: &Arc<Flight>, keep: bool) {
        if self.is_open(entry.id) {
            if keep {
                self.keep(entry.id);
            }
            return self.show(Some(entry.id));
        }
        // What a tab keeps lives as long as it is open, not as the row that opened it
        let (_, tab) = self
            .owner
            .run(|| create_root(|| Opened::new(entry, flight)));
        let passing = self.passing.get_untracked().filter(|_| !keep);
        let left = batch(|| {
            let mut left = None;
            self.open.update(|open| {
                let at = open.iter().position(|tab| Some(tab.entry.id) == passing);
                match at {
                    Some(at) => {
                        open[at].player.pause();
                        tab.show_as(&open[at]);
                        left = Some(mem::replace(&mut open[at], tab));
                    }
                    None => open.push(tab),
                }
            });
            if !keep {
                self.passing.set(Some(entry.id));
            }
            self.show(Some(entry.id));
            left
        });
        if let Some(left) = left {
            self.let_go(left);
            #[cfg(not(target_arch = "wasm32"))]
            crate::folders::close_unused(self);
        }
    }

    /// Opens the tab a flight had when the app was left, at its place among `places`, the flights
    /// that were open. It isn't shown if the user went to another one meanwhile.
    pub fn bring_back(
        &self,
        entry: &Rc<Entry>,
        flight: &Arc<Flight>,
        places: &[usize],
        passes: bool,
        is_shown: bool,
    ) {
        if self.is_open(entry.id) {
            return;
        }
        let (_, tab) = self
            .owner
            .run(|| create_root(|| Opened::new(entry, flight)));
        let place = |id: usize| places.iter().position(|other| *other == id);
        let own = place(entry.id);
        batch(|| {
            self.open.update(|open| {
                let after = open.iter().position(|tab| place(tab.entry.id) > own);
                // Those opened meanwhile come after all of them
                let new = open.iter().position(|tab| place(tab.entry.id).is_none());
                open.insert(after.or(new).unwrap_or(open.len()), tab);
            });
            if passes && self.passing.get_untracked().is_none() {
                self.passing.set(Some(entry.id));
            }
            if is_shown && self.shown.get_untracked().is_none() && self.asked.get().is_none() {
                self.show(Some(entry.id));
            }
        });
    }

    /// The flight only looked at, followed
    pub fn passing(&self) -> Option<usize> {
        self.passing.get()
    }

    /// The tab of a flight stays, whatever is looked at next
    fn keep(&self, id: usize) {
        if self.passing.get_untracked() == Some(id) {
            self.passing.set(None);
        }
    }

    fn let_go(&self, tab: Rc<Opened>) {
        self.shelf.spawn(async move {
            // What drew it ends first
            timer(LEFT).await;
            tab.let_go();
        });
    }

    /// Back to the flight shown as the only one selected
    pub fn unselect(&self) {
        self.picked.clear();
        self.picked.follow(self.shown.get_untracked());
    }

    fn is_open(&self, id: usize) -> bool {
        self.open
            .with_untracked(|open| open.iter().any(|tab| tab.entry.id == id))
    }

    /// Asks for the name of a flight
    pub fn rename(self: &Rc<Self>, entry: &Rc<Entry>) {
        let (tabs, of) = (self.clone(), entry.clone());
        self.dialogs
            .ask_name("Rename flight", &entry.title, move |name| {
                tabs.name(&of, name);
            });
    }

    /// Names a flight. An empty name gives back that of its log.
    pub fn name(self: &Rc<Self>, entry: &Rc<Entry>, name: String) {
        let renamed = Entry::new(
            entry.id,
            FlightRow {
                name: Some(name.clone()).filter(|name| !name.is_empty()),
                ..entry.row.clone()
            },
        );
        let (tabs, id) = (self.clone(), entry.id);
        let change = Change::Edit(Edit {
            set: Fields {
                name: Some(name),
                ..Fields::default()
            },
            ..Edit::default()
        });
        self.shelf.change(
            slice::from_ref(entry),
            change,
            move |changed| match changed {
                Ok(()) => tabs.open.with_untracked(|open| {
                    if let Some(tab) = open.iter().find(|tab| tab.entry.id == id) {
                        tab.title.set(renamed.title);
                    }
                }),
                Err(why) => tabs.opening.fail(why),
            },
        );
    }

    /// Takes flights off the library, to its trash when it has one
    pub fn remove(self: &Rc<Self>, entries: &[Rc<Entry>]) {
        let (tabs, of) = (self.clone(), entries.to_vec());
        let in_memory = |entry: &Rc<Entry>| matches!(entry.home, Some(Held::Memory(_)));
        let taken = entries.first().filter(|entry| in_memory(entry));
        let taken = taken.map(|_| Taken::default());
        let remove = taken.clone().map_or(Change::Remove, Change::Take);
        self.shelf.change(entries, remove, move |removed| {
            if let Err(why) = removed {
                return tabs.opening.fail(why);
            }
            tabs.picked.clear();
            for entry in &of {
                tabs.close(entry.id);
            }
            #[cfg(target_arch = "wasm32")]
            let links = {
                let ids: Vec<&str> = of.iter().map(|entry| &*entry.row.id).collect();
                crate::links::forget(&tabs, &ids)
            };
            let what = match of.as_slice() {
                [entry] => entry.title.to_string(),
                of => count(of.len()),
            };
            let (said, back) = match (taken, tabs.shelf.has_trash.get_untracked()) {
                (Some(taken), _) => ("Removed", Some(Change::PutBack(taken))),
                (None, true) => ("Moved to trash", Some(Change::Restore)),
                (None, false) => ("Removed", None),
            };
            let undo = back.map(|back| {
                let tabs = tabs.clone();
                More::Act(
                    "Undo",
                    Rc::new(move || {
                        tabs.change(&of, back.clone());
                        #[cfg(target_arch = "wasm32")]
                        crate::links::keep_again(&tabs, &links);
                    }),
                )
            });
            let says = Says::from((said, what)).tone(Tone::Gone);
            tabs.opening.say(says, undo.unwrap_or(More::Nothing));
        });
    }

    pub fn restore(self: &Rc<Self>, entry: &Rc<Entry>) {
        self.change(slice::from_ref(entry), Change::Restore);
    }

    /// Erases a flight of the trash for good, once confirmed
    pub fn erase(self: &Rc<Self>, entry: &Rc<Entry>) {
        let (tabs, entry, dialogs) = (self.clone(), entry.clone(), self.dialogs);
        dialogs.show("Delete this flight permanently?", 420.0, move || {
            let (tabs, entry) = (tabs.clone(), entry.clone());
            let from = match entry.is_on_server() {
                true => "the server for everyone",
                false => "this computer",
            };
            let says = format!(
                "{} and the original log will be deleted from {from}. This can't be undone.",
                entry.title
            );
            view()
                .px(px(20.0))
                .pb(px(18.0))
                .gap(px(16.0))
                .child(text(says).text_color(look::ink_2()))
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap(px(8.0))
                        .child(button("Cancel", false, move || dialogs.close()))
                        .child(button("Erase", true, move || {
                            dialogs.close();
                            tabs.change(slice::from_ref(&entry), Change::Erase);
                        })),
                )
        });
    }

    pub fn change(self: &Rc<Self>, entries: &[Rc<Entry>], change: Change) {
        let tabs = self.clone();
        self.shelf.change(entries, change, move |changed| {
            if let Err(why) = changed {
                tabs.opening.fail(why);
            }
        });
    }

    pub fn show(&self, id: Option<usize>) {
        if let Some(before) = self.current().filter(|tab| Some(tab.entry.id) != id) {
            before.player.pause();
            before.reduce();
        }
        // One still being read would take its place
        self.asked.set(None);
        self.shown.set(id);
        self.picked.follow(id);
        if let Some(id) = id {
            self.recent.update(|recent| {
                recent.retain(|seen| *seen != id);
                recent.insert(0, id);
            });
        }
    }

    /// Closes a tab, and its library if nothing else shows it
    fn close_tab(self: &Rc<Self>, id: usize) {
        self.close(id);
        #[cfg(not(target_arch = "wasm32"))]
        crate::folders::close_unused(self);
    }

    pub fn close(&self, id: usize) {
        let Some(at) = self
            .open
            .with_untracked(|open| open.iter().position(|tab| tab.entry.id == id))
        else {
            return;
        };
        if self.shown.get_untracked() == Some(id) {
            // Its neighbor, the one before it if there is one
            let next = self.open.with_untracked(|open| {
                let beside = at.checked_sub(1).unwrap_or(at + 1);
                open.get(beside).map(|tab| tab.entry.id)
            });
            self.show(next);
        }
        self.keep(id);
        let mut left = None;
        self.open.update(|open| left = Some(open.remove(at)));
        if let Some(left) = left {
            self.let_go(left);
        }
    }

    pub fn close_shown(self: &Rc<Self>) {
        if let Some(id) = self.shown.get_untracked() {
            self.close_tab(id);
        }
    }

    /// The flights selected in the list, else the one shown
    pub fn at_hand(&self, chosen: Chosen) -> Vec<Rc<Entry>> {
        let chosen = chosen.get_untracked();
        match self.current() {
            Some(tab) if chosen.is_empty() => vec![tab.entry.clone()],
            _ => chosen,
        }
    }

    /// What the tab shown is named, followed
    fn title(&self) -> SharedString {
        if self.is_empty() {
            return "Welcome".into();
        }
        self.shown_now()
            .map_or("Overview".into(), |tab| tab.title.get())
    }

    /// The flight shown, followed
    pub fn shown_now(&self) -> Option<Rc<Opened>> {
        let id = self.shown.get()?;
        self.open
            .with(|open| open.iter().find(|tab| tab.entry.id == id).cloned())
    }

    /// Whether a panel has the whole window, followed: the list and the tabs leave it their room
    pub fn is_enlarged(&self) -> bool {
        self.shown_now().is_some_and(|tab| tab.enlarged().is_some())
    }

    /// Shows the list or hides it: over an enlarged panel, it comes back with the rest
    pub fn turn_list(&self) {
        if untracked(|| self.is_enlarged()) {
            self.reduce();
            self.list.set(true);
        } else {
            self.list.update(|shown| *shown = !*shown);
        }
    }

    fn reduce(&self) {
        if let Some(tab) = self.current() {
            tab.reduce();
        }
    }

    /// The web app on its own site, rather than the one a server gives to its users
    pub fn is_showcase(&self) -> bool {
        untracked(os) == Os::Web && !self.libraries.served
    }

    /// Whether the web app has no flight yet, or no more, followed: its first page has the whole
    /// window then, as there is nothing to list
    pub fn is_empty(&self) -> bool {
        self.is_showcase()
            && !self.libraries.is_on_server()
            && self.open.with(Vec::is_empty)
            && self.shelf.stats.with(|stats| stats.total.flights == 0)
    }

    fn current(&self) -> Option<Rc<Opened>> {
        let id = self.shown.get_untracked()?;
        self.open
            .with_untracked(|open| open.iter().find(|tab| tab.entry.id == id).cloned())
    }
}

fn has_key() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return untracked(crate::key::is_set);
    #[cfg(target_arch = "wasm32")]
    false
}

fn has_trouble() -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    return untracked(crate::key::trouble).map(|trouble| trouble.to_string());
    #[cfg(target_arch = "wasm32")]
    None
}

/// Why an encrypted flight isn't read: what DJI said, when there is a key
pub fn why_waiting(entry: &Entry, name: &str) -> Says {
    let why = match &entry.row.error {
        _ if entry.is_on_server() => "The server has no DJI key to open this flight. Ask the \
                                      server administrator to add one."
            .to_owned(),
        Some(error) if has_key() => sentence(&has_trouble().unwrap_or(error.clone())),
        _ => NO_KEYS.to_owned(),
    };
    (format!("{name} is encrypted"), why).into()
}

/// The root of the app
#[component]
pub fn App() -> impl IntoElement {
    for font in [INTER, MONO] {
        // Without it the texts take the system's
        drop(register_font(font));
    }
    settings::keep();
    sounds::load();
    let dialogs = Dialogs::new();
    let tabs = Rc::new(Tabs {
        shelf: Shelf::new(),
        libraries: Libraries::new(),
        #[cfg(not(target_arch = "wasm32"))]
        upkeep: Upkeep::new(),
        #[cfg(not(target_arch = "wasm32"))]
        updates: crate::updates::Updates::new(dialogs),
        asked: Cell::new(None),
        open: signal(Vec::new()),
        passing: signal(None),
        shown: signal(None),
        picked: Selection::new(),
        pointed: signal(None),
        sought: signal(None),
        recent: signal(Vec::new()),
        list: signal(true),
        acts: Acts::new(),
        dialogs,
        opening: Opening::new(),
        exporting: Exporting::new(),
        owner: Owner::current(),
    });
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::folders::start(&tabs);
        tabs.updates.start();
    }
    #[cfg(target_arch = "wasm32")]
    {
        let linked = crate::links::of_the_page(&tabs);
        libraries::start(&tabs);
        opening::open(&tabs, linked);
    }
    session::start(&tabs);
    crate::server_pages::settle_clashes(&tabs);
    #[cfg(not(target_arch = "wasm32"))]
    shortcuts::menus(&tabs, chosen(&tabs));
    let named = tabs.clone();
    app_window()
        .id("main")
        .title(move || format!("{} - DroneRefly", named.title()))
        // Where the user left it
        .restore_bounds(true)
        .attributes(attributes())
        .content(move || content(&tabs))
}

/// The app draws the bar of its window, around the system's buttons
fn attributes() -> WindowAttributes {
    let mut bar = TitleBarOptions::default();
    bar.style = TitleBarStyle::Hidden;
    bar.height = Some(px(BAR));
    let mut attributes = WindowAttributes::default();
    attributes.title_bar = Some(bar);
    attributes
}

fn content(tabs: &Rc<Tabs>) -> View {
    keys(tabs);
    let (of, told) = (tabs.clone(), tabs.clone());
    let say: Say = Rc::new(move |says, more| of.opening.say(says, more));
    let dialogs = tabs.dialogs;
    let (small, large) = (tabs.clone(), tabs.clone());
    let said = say.clone();
    opening::receive(view(), tabs)
        .flex_1()
        .bg(CONTENT)
        .font_family(FONT)
        .text_size(px(13.0))
        .line_height(px(18.0))
        .text_color(INK)
        .child(
            when(is_phone, move || phone::content(&small, &said))
                .otherwise(move || wide(&large, &say)),
        )
        .child(acts::layer(tabs))
        // What is told is seen over the settings too
        .child(dialogs.layer(move || opening::notices(&told)))
        .child(opening::layer(tabs))
}

/// The window of a computer: the list beside the tabs
fn wide(tabs: &Rc<Tabs>, say: &Say) -> View {
    let (noted, say) = (tabs.clone(), say.clone());
    let open = tabs.open;
    let (shown, listed, dialogs) = (tabs.shown, tabs.list, tabs.dialogs);
    let of = tabs.clone();
    // What an enlarged panel took of the room of the list and of the tabs
    let taken = computed(move || of.shown_now().map_or(0.0, |tab| tab.grown()));
    let list = slide(listed, taken, list(tabs));
    let row = slide_up(BAR, move || taken.get(), tab_row(tabs));
    let of = tabs.clone();
    let is_empty = computed(move || of.is_empty());
    let of = tabs.clone();
    let first = when(is_empty, move || gallery(&of));
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(bar(tabs))
        .child(first)
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .flex_row()
                .style_when(move || is_empty.get(), |s| s.hidden())
                .child(list)
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(row)
                        .child(
                            view()
                                .flex_1()
                                .min_h(px(0.0))
                                .style_when(move || shown.get().is_some(), |s| s.hidden())
                                .child(start(tabs)),
                        )
                        // Each stays as it was while another one shows
                        .child(each(
                            move || open.get(),
                            |tab| tab.entry.id,
                            move |tab, _| {
                                let tab = tab.get_untracked();
                                let id = tab.entry.id;
                                flight(&tab, dialogs, written(&noted, id), say.clone())
                                    .style_when(move || shown.get() != Some(id), |s| s.hidden())
                            },
                        ))
                        .child(filter::beside(&tabs.shelf, move || {
                            listed.get() && taken.get() == 0.0
                        })),
                ),
        )
}

fn keys(tabs: &Rc<Tabs>) {
    let on = |key: &str, act: fn(&Rc<Tabs>)| {
        let tabs = tabs.clone();
        on_key(key, move |_| {
            // Not to the flight under it
            if !tabs.dialogs.is_open() {
                act(&tabs);
            }
        });
    };
    let set = tabs.clone();
    on_key("mod+,", move |_| preferences::open(&set, Page::General));
    let chosen = chosen(tabs);
    let picked = tabs.clone();
    on_key("enter", move |_| {
        if picked.dialogs.is_open() {
            return;
        }
        if let [entry] = chosen.get_untracked().as_slice() {
            picked.open(entry, true);
        }
    });
    on("mod+a", |tabs| {
        let found = tabs.shelf.found.get_untracked();
        tabs.picked
            .all(found.iter().map(|entry| entry.id).collect());
    });
    let opened = tabs.clone();
    on_key("mod+o", move |_| opening::pick(&opened));
    fn with(tabs: &Tabs, act: impl Fn(&Rc<Opened>)) {
        if let Some(tab) = tabs.current() {
            act(&tab);
        }
    }
    let played = tabs.clone();
    effect(move || {
        // Bound only then: elsewhere it presses what the keyboard is on, as Enter always does
        if played.shown.get().is_none() || played.dialogs.shows() {
            return;
        }
        let tabs = played.clone();
        let first = KeyOptions {
            for_focus: true,
            over_focused: OverFocused::Always,
            ..KeyOptions::default()
        };
        on_key_with("space", first, move |_| {
            with(&tabs, |tab| tab.player.toggle());
        });
    });
    on("left", |tabs| with(tabs, |tab| tab.player.skip(-10.0)));
    on("right", |tabs| with(tabs, |tab| tab.player.skip(10.0)));
    on("shift+left", |tabs| {
        with(tabs, |tab| tab.player.step(Direction::Previous));
    });
    on("shift+right", |tabs| {
        with(tabs, |tab| tab.player.step(Direction::Next));
    });
    on("t", |tabs| {
        with(tabs, |_| {
            let timeline = settings::settings().timeline;
            timeline.update(|timeline| timeline.short = !timeline.short);
        });
    });
    on("mod+b", |tabs| tabs.turn_list());
    on("w", Tabs::close_shown);
    // Browsers keep it for their own tab on Windows and Linux
    on("ctrl+w", Tabs::close_shown);
    // Where the slash is typed with Shift, its key is called as on a US keyboard: the French one,
    // then the German, the Italian and the Spanish ones. Browsers open their own help with it.
    for slash in ["mod+/", "shift+mod+/", "shift+mod+.", "shift+mod+7"] {
        on(slash, shortcuts::show);
    }
    let found = tabs.clone();
    on_key("mod+k", move |_| palette::turn(&found, chosen));
    let exported = tabs.clone();
    on_key("mod+e", move |_| {
        if !exported.dialogs.is_open() {
            export::ask(&exported, exported.at_hand(chosen));
        }
    });
    for number in 0..=9 {
        // Some keyboards type the digits with Shift
        for key in [number.to_string(), format!("shift+{number}")] {
            let tabs = tabs.clone();
            on_key(&key, move |_| number_pressed(&tabs, number));
        }
    }
    let typed = tabs.clone();
    on_key_char(KeyOptions::default(), move |text| {
        if let Some((_, number)) = FRENCH_DIGITS.iter().find(|(key, _)| *key == text) {
            number_pressed(&typed, *number);
        }
    });
    let left = tabs.clone();
    on_key("escape", move |_| match left.dialogs.is_open() {
        true => left.dialogs.close(),
        false if untracked(|| left.is_enlarged()) => left.reduce(),
        false if left.shelf.filtering.get_untracked() => left.shelf.filtering.set(false),
        false => left.unselect(),
    });
}

/// What the digits' keys type without Shift on the French keyboards of Macs and PCs. The accented
/// letters are left out: the key is then called by its digit.
const FRENCH_DIGITS: [(&str, usize); 7] = [
    ("&", 1),
    ("\"", 3),
    ("'", 4),
    ("(", 5),
    ("-", 6),
    ("_", 8),
    ("!", 8),
];

/// Shows a view of the flight by its number, 0 for the overview
fn number_pressed(tabs: &Rc<Tabs>, number: usize) {
    if tabs.dialogs.is_open() {
        return;
    }
    if number == 0 {
        tabs.show(None);
    } else if let Some(tab) = tabs.current() {
        tab.show(number - 1);
    }
}

/// The menu of the library: the others, and the settings
pub fn library_rows(tabs: &Rc<Tabs>) -> Vec<Row> {
    let mut rows = libraries::rows(tabs);
    let set = tabs.clone();
    rows.push(Row::act(icons::SETTINGS, "Settings", "mod+,", move || {
        preferences::open(&set, Page::General);
    }));
    rows
}

/// The bar of the window, with what it shows: the library is named over its flights, and the tabs
/// are over what they show. In full screen it goes, but while a Mac shows the buttons of the
/// window, with the pointer at the top: it is then under them, over the rest.
fn bar(tabs: &Rc<Tabs>) -> View {
    let told = tabs.clone();
    #[cfg(not(target_arch = "wasm32"))]
    let newer = Some(crate::updates::mark(&tabs.updates));
    #[cfg(target_arch = "wasm32")]
    let newer = None::<AnyElement>;
    let is_full = || window_state().is_some_and(|window| window.mode == WindowMode::FullScreen);
    view()
        .flex_row()
        .items_center()
        .h(px(BAR))
        .flex_none()
        .gap(px(8.0))
        .bg(CHROME)
        .border_b_1()
        .border_color(line())
        .pl(move || px(title_bar().left.0.max(12.0)))
        .pr(move || px(title_bar().right.0))
        .window_drag(true)
        .style_when(is_full, |s| {
            s.absolute().top_0().left_0().right_0().z_index(1)
        })
        .style_when(
            move || is_full() && title_bar().left.0 <= 0.0,
            |s| s.hidden(),
        )
        // The system's buttons are there on a Mac
        .children((!cfg!(target_os = "macos")).then(brand))
        .child(view().flex_1())
        .child(
            view()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(2.0))
                .mr(px(6.0))
                .children(newer)
                .child(pressed_icon(
                    icons::github(),
                    "View on GitHub",
                    about::source,
                ))
                .child(icon_button(icons::INFO, "About DroneRefly", move || {
                    about::show(&told);
                })),
        )
        // In the middle of the window, whatever is at the ends of the bar
        .child(
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .pointer_events(PointerEvents::BoxNone)
                .child(palette::field(tabs, chosen(tabs))),
        )
}

fn brand() -> View {
    view()
        .flex_row()
        .items_center()
        .flex_none()
        .gap(px(8.0))
        .child(logo().size(px(20.0)))
        .child(text("DroneRefly").font_weight(FontWeight::SEMIBOLD))
}

/// The tabs, over what they show
fn tab_row(tabs: &Rc<Tabs>) -> View {
    let listed = tabs.list;
    view()
        .flex_row()
        .h(px(BAR))
        .flex_none()
        .bg(CHROME)
        // Over the list while it is there
        .child(when(
            move || !listed.get(),
            move || {
                let show = icon_button(icons::SIDE, "Show sidebar", move || listed.set(true));
                view()
                    .flex_none()
                    .h_full()
                    .justify_center()
                    .px(px(6.0))
                    .child(show)
            },
        ))
        .child(strip(tabs))
}

/// The overview and the flights open, then what goes on
fn strip(tabs: &Rc<Tabs>) -> View {
    let (shown, open) = (tabs.shown, tabs.open);
    let all = tabs.clone();
    let overview = view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .h_full()
        .px(px(13.0))
        .window_drag(false)
        .hover(|s| s.bg(look::hover_unless(move || shown.get().is_none())))
        .test_id("tab-overview")
        .on_click(move || all.show(None))
        .child(
            icon(icons::OVERVIEW)
                .size(px(16.0))
                .text_color(look::ink_2()),
        )
        .child(text("Overview").text_color(look::ink_2()));
    let progress = opening::progress(tabs);
    let exporting = export::progress(tabs);
    #[cfg(not(target_arch = "wasm32"))]
    let exporting = view()
        .flex_row()
        .child(exporting)
        .child(upkeep::progress(tabs));
    let ordered = tabs.clone();
    let order = Reorder::new(
        move || open.with_untracked(|open| open.iter().map(|tab| tab.entry.id).collect()),
        move |which, before| {
            // Put in its place, it is there to stay
            ordered.keep(which);
            open.update(|open| reorder::take(open, |tab| tab.entry.id, &which, before.as_ref()));
        },
    );
    let mark_of_order = order.mark();
    let tabs = tabs.clone();
    let current = Current::new();
    let is_held = order.is_held();
    // While one is dragged they aren't where they are laid out: each has its own color
    let colored = move |tab: View, is_shown: Box<dyn Fn() -> bool>| {
        tab.style_when(move || is_held() && is_shown(), |s| s.bg(CONTENT))
    };
    let overview = look::as_tab(overview, move || shown.get().is_none());
    let overview = current.tab(overview, move || shown.get().is_none());
    let overview = colored(overview, Box::new(move || shown.get().is_none()));
    let mark = current.mark().top_0().bottom_0().bg(CONTENT);
    let mark = mark.style_when(is_held, |s| s.hidden());
    // Opened or shown from elsewhere, it may be out of sight
    current.reveals();
    let flights = view()
        .flex_row()
        .flex_none()
        .h_full()
        .child(each(
            move || open.get(),
            |tab| tab.entry.id,
            move |opened, _| {
                let opened = opened.get_untracked();
                let id = opened.entry.id;
                let is_shown = move || shown.get() == Some(id);
                let drawn = current.tab(tab(&tabs, &opened), is_shown);
                let tabs = tabs.clone();
                order.tab(id, colored(drawn, Box::new(is_shown)), move || {
                    tab(&tabs, &opened)
                })
            },
        ))
        .child(mark_of_order);
    view()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .test_id("tabs")
        .role(AccessibilityRole::Tablist)
        .label("Open flights")
        .child(mark)
        .child(overview.flex_none())
        // They keep their width, and scroll once they are too many
        .child(
            scroll()
                .horizontal()
                .scrollbar(false)
                .fading_edge_length(|| FadingEdge::both(px(24.0)))
                .flex_grow(0.0)
                .flex_shrink_1()
                .min_w(px(0.0))
                .h_full()
                .test_id("flights-open")
                .child(flights),
        )
        .child(view().flex_1())
        .child(progress)
        .child(exporting)
}

fn tab(tabs: &Rc<Tabs>, opened: &Rc<Opened>) -> View {
    let (entry, title) = (&opened.entry, opened.title);
    let id = entry.id;
    let (shown, passing) = (tabs.shown, tabs.passing);
    let (picked, closed) = (tabs.clone(), tabs.clone());
    let (acts, rows, first) = (tabs.acts, tabs.shelf.rows, entry.clone());
    let asked = move || {
        let now = rows.with_untracked(|rows| rows.get(&id).cloned());
        Some(Asked {
            of: vec![now.unwrap_or(first.clone())],
            trash: false,
        })
    };
    let as_opened = color_of(entry);
    let color = computed(move || {
        // Of another library, as it was when it was opened
        rows.with(|rows| rows.get(&id).map_or(as_opened, |entry| color_of(entry)))
    });
    let drawn = view()
        .flex_row()
        .items_center()
        .h_full()
        .pl(px(13.0))
        .pr(px(8.0))
        .gap(px(8.0))
        .window_drag(false)
        .group()
        .hover(|s| s.bg(look::hover_unless(move || shown.get() == Some(id))))
        .test_id("tab")
        .on_click(move |press: &PressEvent| {
            picked.show(Some(id));
            if press.clicks > 1 {
                picked.keep(id);
            }
        })
        .child(mark(entry, 22.0))
        .child(dynamic(move || color.get().map(dot)))
        .child(
            text(move || title.get())
                .flex_shrink_1()
                .number_of_lines(1u32)
                // Leaning, as italics do: the font has none, and not every platform makes them
                .style_when(move || passing.get() == Some(id), |s| s.skew_x(LEAN))
                .style_when(
                    move || shown.get() != Some(id),
                    |s| s.text_color(look::ink_2()),
                ),
        )
        .child(
            // Out of the way of a long title until the pointer is on the tab. It counts in the
            // width of the tab either way, which stays the same.
            view()
                .flex_row()
                .justify_end()
                .w(px(28.0))
                // With the padding of the tab, as much as before its mark
                .min_w(px(5.0))
                .ml(px(-8.0))
                .flex_shrink(1000.0)
                .overflow_hidden()
                .opacity(0.0)
                .group_hover(|s| s.flex_shrink(0.0).opacity(1.0))
                .group_focus_visible(|s| s.flex_shrink(0.0).opacity(1.0))
                .group_focus_within(|s| s.flex_shrink(0.0).opacity(1.0))
                .child(
                    icon_button(icons::CLOSE, "Close", move || closed.close_tab(id))
                        .size(px(20.0))
                        .test_id("close"),
                ),
        );
    let drawn = look::as_tab(drawn, move || shown.get() == Some(id)).label(move || title.get());
    let menu = acts.menu(tabs, drawn, signal(false), asked).h_full();
    view().h_full().max_w(px(184.0)).flex_none().child(menu)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub mod tests {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use dronerefly_flight_log::{ExportFlight, Format, open as open_log};
    use nsh_core::platform::{Idiom, Os};
    use nsh_engine::{EngineConfig, Root};
    use nsh_testing::{DragOptions, Headless};

    use super::*;

    pub const WAIT: Duration = Duration::from_secs(5);

    /// The app, which keeps its flights in memory without a folder
    pub fn start(data: Option<&Path>) -> Headless {
        start_as_wide_as(1440.0, data)
    }

    fn start_as_wide_as(width: f32, data: Option<&Path>) -> Headless {
        let mut config = EngineConfig::new(Root::of::<App>());
        config.viewport = size(px(width), px(900.0));
        config.data_dir = data.map(Path::to_owned);
        config.environment.os = Os::MacOs;
        config.environment.idiom = Idiom::Desktop;
        Headless::start(config).unwrap()
    }

    /// The app with an example open
    fn open() -> Headless {
        let mut app = start(None);
        app.wait_for("Replay a flight").unwrap();
        app.press("label:Front Range foothills").unwrap();
        app.wait_for("Flight states").unwrap();
        app
    }

    pub fn open_row(app: &mut Headless, name: &str) {
        let row = format!("id:list >> label:{name}");
        app.wait_for(&row).unwrap();
        let pressed = Instant::now();
        app.press(&row).unwrap();
        app.press(&row).unwrap();
        // The first one shows the flight, which may outlast the time of a double click
        if pressed.elapsed() > Duration::from_millis(400) {
            app.press(&row).unwrap();
        }
    }

    /// The app again on the folder of one that was closed, until this shows: what the first one was
    /// doing may hold the library for a while
    fn start_again(data: &Path, until: &str) -> Headless {
        let mut app = start(Some(data));
        let end = Instant::now() + WAIT * 6;
        while app
            .wait_for_within(until, Duration::from_millis(500))
            .is_err()
        {
            assert!(Instant::now() < end, "{until} never showed");
            if app.shows("Try again") {
                app.press("label:Try again").unwrap();
            }
        }
        app
    }

    /// Opens something by these steps until it shows: a menu made again during a press, as its
    /// library changes, loses it
    fn insist(app: &mut Headless, until: &str, step: impl Fn(&mut Headless)) {
        for _ in 0..5 {
            step(app);
            if app.wait_for_within(until, Duration::from_secs(2)).is_ok() {
                return;
            }
        }
        app.wait_for(until).unwrap();
    }

    /// Presses the middle of the map of all flights, as many times in a row, until this shows: the
    /// map may still be on its way to the flights
    fn press_land(app: &mut Headless, times: usize, until: &str) {
        for _ in 0..10 {
            for _ in 0..times {
                let by = point(px(1.0), px(1.0));
                app.drag("id:land", by, DragOptions::default()).unwrap();
            }
            // Longer than a double click of the tests
            if app
                .wait_for_within(until, Duration::from_millis(1600))
                .is_ok()
            {
                return;
            }
        }
        app.wait_for(until).unwrap();
    }

    /// Waits for these flights in the list, which comes a little after what is told of them
    pub fn listed(app: &mut Headless, names: &[&str]) {
        for name in names {
            app.wait_for(&format!("id:list >> label:{name}")).unwrap();
        }
    }

    /// Waits for what is written about the flight shown, among its details
    pub fn card(app: &mut Headless) {
        app.wait_for("id:info").unwrap();
    }

    pub fn add(app: &mut Headless, logs: &[&str]) {
        let logs = logs.iter().map(|name| fixture(name)).collect();
        app.on_open_dialog(logs).unwrap();
        // A server tells first what may be done there
        app.wait_for("label:Add flights").unwrap();
        app.press("label:Add flights").unwrap();
        app.press("label:Add files").unwrap();
    }

    #[test]
    fn the_flight_plays_then_pauses() {
        let mut app = open();
        app.press("label:Play").unwrap();
        app.wait_for("label:Pause").unwrap();
        app.press("label:Pause").unwrap();
        app.wait_for("label:Play").unwrap();
    }

    #[test]
    fn a_view_shows_its_panels_and_hides_the_others() {
        let mut app = open();
        app.wait_for("Flight states").unwrap();
        app.press("Path").unwrap();
        app.wait_for("label:Distance").unwrap();
        app.wait_for_gone("Flight states", WAIT).unwrap();
    }

    #[test]
    fn a_flight_opens_in_a_tab_of_its_own_and_closes() {
        let mut app = open();
        add(&mut app, &["v11_spark.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        open_row(&mut app, "v11_mavic2");
        // In the list, and on its tab
        app.wait_for("text:v11_mavic2 >> nth=1").unwrap();
        app.hover("id:tab >> nth=1").unwrap();
        app.press("id:tab >> nth=1 >> label:Close").unwrap();
        app.wait_for_gone("text:v11_mavic2 >> nth=1", WAIT).unwrap();
        app.wait_for("Flight states").unwrap();
    }

    #[test]
    fn a_long_title_makes_room_for_the_cross_under_the_pointer_only() {
        let mut app = open();
        let width = |app: &Headless, of: &str| {
            let at = app.screen().layout(of).unwrap().unwrap();
            at.bounds.size.width.0
        };
        let title = "id:tab >> text:Front Range foothills";
        let (tab, whole) = (width(&app, "id:tab"), width(&app, title));
        app.hover("id:tab").unwrap();
        assert!(width(&app, title) < whole - 15.0);
        assert_eq!(width(&app, "id:tab"), tab);
    }

    #[test]
    fn a_title_pressed_folds_its_panel() {
        let mut app = open();
        app.wait_for("Video started").unwrap();
        app.press("Events").unwrap();
        app.wait_for_gone("Video started", WAIT).unwrap();
    }

    #[test]
    fn an_enlarged_panel_has_the_whole_window_until_escape() {
        let mut app = open();
        let width = |app: &Headless| {
            let panel = app.screen().layout("id:details").unwrap().unwrap();
            panel.bounds.size.width.0
        };
        // It takes a while to be there
        let goes_to = |app: &mut Headless, to: f32| {
            let end = std::time::Instant::now() + WAIT;
            while (width(app) - to).abs() >= 1.0 {
                assert!(std::time::Instant::now() < end, "{} for {to}", width(app));
                app.wait(Duration::from_millis(10)).unwrap();
            }
        };
        app.settle();
        let before = width(&app);
        let enlarge = |app: &mut Headless| {
            app.press("id:details >> label:Enlarge").unwrap();
            app.wait_for_gone("id:tabs", WAIT).unwrap();
        };
        enlarge(&mut app);
        app.wait_for_gone("id:list", WAIT).unwrap();
        app.wait_for_gone("id:view", WAIT).unwrap();
        goes_to(&mut app, 1440.0);
        // The flight is still played
        app.wait_for("label:Play").unwrap();

        // What is open over it is left first, or what is typed in it
        app.press("label:Add tag").unwrap();
        app.wait_for("id:tag").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:tag", WAIT).unwrap();
        app.press("label:Edit note").unwrap();
        app.wait_for("id:note").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:note", WAIT).unwrap();
        app.press_key("mod+/").unwrap();
        app.wait_for("Exit enlarged panel").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("Exit enlarged panel", WAIT).unwrap();
        goes_to(&mut app, 1440.0);

        app.press_key("escape").unwrap();
        app.wait_for("id:tabs").unwrap();
        app.wait_for("id:list").unwrap();
        goes_to(&mut app, before);

        // Its button takes it back too, and so does the key of the list
        enlarge(&mut app);
        app.press("label:Back to view").unwrap();
        app.wait_for("id:tabs").unwrap();
        enlarge(&mut app);
        app.press_key("mod+b").unwrap();
        app.wait_for("id:list").unwrap();
        goes_to(&mut app, before);
    }

    #[test]
    fn the_menus_of_an_enlarged_map_are_left_before_it() {
        let mut app = open();
        app.press("id:map >> label:Enlarge").unwrap();
        app.wait_for_gone("id:tabs", WAIT).unwrap();
        app.press("label:Display").unwrap();
        app.wait_for("id:display").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:display", WAIT).unwrap();
        app.wait_for_gone("id:tabs", WAIT).unwrap();
        // Another flight is shown in its view
        app.press_key("0").unwrap();
        app.wait_for("id:tabs").unwrap();
        app.press("id:tab").unwrap();
        app.wait_for("label:Enlarge").unwrap();
        app.wait_for("id:tabs").unwrap();
    }

    #[test]
    fn the_web_app_welcomes_until_it_has_a_flight_and_once_it_has_none() {
        let mut config = EngineConfig::new(Root::of::<App>());
        config.viewport = nsh_core::prelude::size(px(1440.0), px(900.0));
        config.environment.os = Os::Web;
        config.environment.idiom = Idiom::Desktop;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("Explore a flight").unwrap();
        assert_eq!(app.screen().count("id:list"), Ok(0));
        assert_eq!(app.screen().count("id:tabs"), Ok(0));

        // An example is a flight as the others
        app.press("label:Rocky Mountains").unwrap();
        app.wait_for("id:title >> text:Rocky Mountains").unwrap();
        app.wait_for_gone("id:gallery", WAIT).unwrap();
        listed(&mut app, &["Rocky Mountains"]);
        add(&mut app, &["v11_spark.txt"]);
        app.wait_for("id:title >> text:v11_spark").unwrap();
        listed(&mut app, &["Rocky Mountains", "v11_spark"]);
        app.press("id:tab-overview").unwrap();
        app.wait_for("text:2 flights").unwrap();
        assert_eq!(app.screen().count("id:gallery"), Ok(0));

        // Without any left, it is back
        app.press_key("mod+a").unwrap();
        app.right_click("id:list >> label:v11_spark").unwrap();
        app.press("label:Remove").unwrap();
        app.wait_for("Explore a flight").unwrap();
        app.press("label:Undo").unwrap();
        app.wait_for_gone("id:gallery", WAIT).unwrap();
        listed(&mut app, &["Rocky Mountains", "v11_spark"]);

        // Several at once show the list
        app.press_key("mod+a").unwrap();
        app.right_click("id:list >> label:v11_spark").unwrap();
        app.press("label:Remove").unwrap();
        app.wait_for("Explore a flight").unwrap();
        let logs = ["v8_mavicpro.txt", "v11_mavic2.txt"];
        app.on_open_dialog(logs.map(fixture).into()).unwrap();
        app.press("id:gallery >> label:Choose files").unwrap();
        listed(&mut app, &["v8_mavicpro", "v11_mavic2"]);
    }

    #[test]
    fn notices_pile_up_and_spread_under_the_pointer() {
        let mut app = open();
        app.wait_for("id:notice >> text:Example added").unwrap();
        let logs = ["v8_phantom3.txt", "v11_mavic2.txt", "v14_mini4pro.txt"];
        add(&mut app, &logs);
        app.wait_for("text:3 flights").unwrap();
        let played = |app: &Headless| {
            let calls = app.audio_calls().into_iter();
            calls.filter(|call| call.command == "play").count()
        };
        app.wait_for("id:notice >> nth=1 >> label:Show details")
            .unwrap();
        assert_eq!(played(&app), 2);
        // One over the other, then both to be read
        let height = |app: &Headless| {
            let stack = app.screen().layout("id:notices").unwrap().unwrap();
            stack.bounds.size.height.0
        };
        let piled = height(&app);
        app.hover("label:Show details").unwrap();
        assert!(height(&app) > piled + 20.0);
        app.press("label:Show details").unwrap();
        app.wait_for("id:notice >> text:Example added").unwrap();
        app.wait_for_gone("label:Show details", WAIT).unwrap();
        // Not a sound once they are turned off
        app.press_key("mod+,").unwrap();
        app.press("label:Notification sounds").unwrap();
        app.press("label:Close settings").unwrap();
        add(&mut app, &["v11_spark.txt", "v14_mini4pro.txt"]);
        app.wait_for("text:1 of 2 files failed").unwrap();
        assert_eq!(played(&app), 2);
    }

    #[test]
    fn confirmations_are_turned_off_but_not_what_failed() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        app.press_key("mod+,").unwrap();
        app.press("label:Show confirmations").unwrap();
        app.press("label:Close settings").unwrap();
        add(&mut app, &["v11_spark.txt", "v14_mini4pro.txt"]);
        app.wait_for("text:1 of 2 files failed").unwrap();
        app.press("label:Dismiss").unwrap();
        app.wait_for_gone("id:notice", WAIT).unwrap();
        add(&mut app, &["v11_mavic2.txt", "v11_mavic2enterprise.txt"]);
        app.wait_for("text:3 flights").unwrap();
        assert!(!app.shows("2 flights added"));
    }

    #[test]
    fn updates_are_looked_for_until_turned_off() {
        let data = tempfile::tempdir().unwrap();
        let switch = "label:Check for updates at startup";
        let is_on = |app: &mut Headless| {
            app.wait_for("Replay a flight").unwrap();
            app.press_key("mod+,").unwrap();
            app.wait_for(switch).unwrap();
            let state = app.screen().accessibility_state(switch).unwrap();
            state.checked == Some(nsh_core::Checked::True)
        };
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        app.press_key("mod+k").unwrap();
        app.wait_for("text:Check for updates").unwrap();
        app.press_key("escape").unwrap();
        assert!(is_on(&mut app));
        app.press(switch).unwrap();
        drop(app);
        assert!(!is_on(&mut start(Some(data.path()))));
    }

    #[test]
    fn the_tabs_scroll_to_the_one_shown_and_the_overview_stays() {
        // Room for two of them
        let mut app = start_as_wide_as(760.0, None);
        app.wait_for("Replay a flight").unwrap();
        let logs = [
            "v11_mavic2",
            "v11_spark",
            "v11_mavic2enterprise",
            "v8_mavicpro",
        ];
        for log in logs {
            // Alone, it opens
            add(&mut app, &[&format!("{log}.txt")]);
            app.wait_for(&format!("id:title >> text:{log}")).unwrap();
        }
        let span = |app: &Headless, at: &str| {
            let at = app.screen().layout(at).unwrap()?;
            let start = at.bounds.origin.x.0;
            Some((start, start + at.bounds.size.width.0))
        };
        let is_seen = |app: &Headless, log: &str| {
            let (from, to) = span(app, "id:flights-open").unwrap();
            let tab = span(app, &format!("id:flights-open >> label:{log}"));
            tab.is_some_and(|(start, end)| from <= start && end <= to && end - start > 80.0)
        };
        let overview = span(&app, "id:tab-overview");
        // The last one opened, then the first one pressed in the list
        for log in [logs[3], logs[0]] {
            if log == logs[0] {
                assert!(!is_seen(&app, log));
                app.press(&format!("id:list >> label:{log}")).unwrap();
            }
            let until = Instant::now() + WAIT;
            while !is_seen(&app, log) {
                assert!(Instant::now() < until, "{log} is out of sight");
                let _ = app.wait_for_gone("id:tabs", Duration::from_millis(50));
            }
        }
        assert!(!is_seen(&app, logs[3]));
        assert_eq!(span(&app, "id:tab-overview"), overview);
    }

    #[test]
    fn what_is_under_the_tab_shown_follows_it() {
        let mut app = open();
        app.wait_for("Video started").unwrap();
        // Its tab, then its view
        for (tabs, shown, other) in [
            ("id:tabs", "id:tab", "id:tab-overview"),
            ("id:views", "label:Flight", "label:Battery"),
        ] {
            let span = |app: &Headless, at: &str| {
                let at = app
                    .screen()
                    .layout(&format!("{tabs} >> {at}"))
                    .unwrap()
                    .unwrap();
                (at.bounds.origin.x.0, at.bounds.size.width.0)
            };
            assert_eq!(span(&app, "id:current"), span(&app, shown));
            app.press(&format!("{tabs} >> {other}")).unwrap();
            assert_eq!(span(&app, "id:current"), span(&app, other));
            app.press(&format!("{tabs} >> {shown}")).unwrap();
        }
    }

    #[test]
    fn the_timeline_shows_what_is_picked_and_keeps_it() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        app.press("label:Front Range foothills").unwrap();
        app.wait_for("label:Timeline settings").unwrap();
        app.press("label:Timeline settings").unwrap();
        app.wait_for("label:State >> text:Flight mode").unwrap();
        app.press("label:Graph >> text:Height").unwrap();
        app.press("id:more >> label:Throttle").unwrap();
        app.wait_for("label:Graph >> text:Throttle").unwrap();
        app.press("label:State").unwrap();
        app.press("id:more >> label:Motors").unwrap();
        app.wait_for("label:State >> text:Motors").unwrap();
        // One menu at a time
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:more", WAIT).unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("label:State", WAIT).unwrap();
        drop(app);

        let mut app = start(Some(data.path()));
        app.wait_for("id:list >> label:Front Range foothills")
            .unwrap();
        open_row(&mut app, "Front Range foothills");
        app.wait_for("label:Timeline settings").unwrap();
        app.press("label:Timeline settings").unwrap();
        app.wait_for("label:State >> text:Motors").unwrap();
        app.wait_for("label:Graph >> text:Throttle").unwrap();
    }

    #[test]
    fn the_timeline_pulled_down_becomes_small_and_stays_so() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        app.press("label:Front Range foothills").unwrap();
        app.wait_for("label:Back 10 s").unwrap();
        let pull = |app: &mut Headless, by| {
            let by = point(px(0.0), px(by));
            app.drag("id:timeline-edge", by, DragOptions::default())
                .unwrap();
        };
        // Up, then down a little: it is only less high
        pull(&mut app, -100.0);
        pull(&mut app, 40.0);
        app.wait_for("label:Back 10 s").unwrap();
        pull(&mut app, 100.0);
        app.wait_for_gone("label:Back 10 s", WAIT).unwrap();
        drop(app);

        let mut app = start(Some(data.path()));
        app.wait_for("id:list >> label:Front Range foothills")
            .unwrap();
        open_row(&mut app, "Front Range foothills");
        app.wait_for("label:Play").unwrap();
        app.wait_for_gone("label:Back 10 s", WAIT).unwrap();
        pull(&mut app, -60.0);
        app.wait_for("label:Back 10 s").unwrap();
    }

    #[test]
    fn a_side_panel_pulled_too_narrow_closes() {
        let mut app = open();
        let pull = |app: &mut Headless, edge: &str, by| {
            app.drag(edge, point(px(by), px(0.0)), DragOptions::default())
                .unwrap();
        };
        app.wait_for("Search flights").unwrap();
        pull(&mut app, "id:list-edge", -60.0);
        app.wait_for("Search flights").unwrap();
        pull(&mut app, "id:list-edge", -250.0);
        app.wait_for_gone("Search flights", WAIT).unwrap();
        app.press("label:Show sidebar").unwrap();
        app.wait_for("Search flights").unwrap();
        app.wait_for_gone("label:Show sidebar", WAIT).unwrap();
        app.press("label:Hide sidebar").unwrap();
        app.wait_for_gone("Search flights", WAIT).unwrap();
        app.wait_for("label:Show sidebar").unwrap();
    }

    #[test]
    fn a_title_pressed_by_a_hand_that_moves_folds_its_panel() {
        let mut app = open();
        app.wait_for("Video started").unwrap();
        let title = "id:events >> label:Events >> nth=0";
        app.drag(title, point(px(3.0), px(2.0)), DragOptions::default())
            .unwrap();
        app.wait_for_gone("Video started", WAIT).unwrap();
    }

    #[test]
    fn a_title_dragged_moves_its_panel_and_leaves_it_open() {
        let mut app = open();
        app.wait_for("Video started").unwrap();
        let title = "id:events >> label:Events >> nth=0";
        app.drag(title, point(px(-300.0), px(60.0)), DragOptions::default())
            .unwrap();
        app.right_click("id:view >> nth=0").unwrap();
        app.wait_for("label:Reset to the original").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for("Video started").unwrap();
    }

    #[test]
    fn escape_drops_the_panel_dragged_where_it_was() {
        let mut app = open();
        app.wait_for("Video started").unwrap();
        let title = "id:events >> label:Events >> nth=0";
        let at = |app: &Headless| {
            let events = app.screen().layout("id:events").unwrap().unwrap();
            events.bounds.origin
        };
        let before = at(&app);
        let by = point(px(-300.0), px(60.0));
        app.drag_and_hold(title, by, DragOptions::default())
            .unwrap();
        app.press_key("escape").unwrap();
        app.drop_held().unwrap();
        app.settle();
        assert_eq!(at(&app), before);
        app.drag(title, by, DragOptions::default()).unwrap();
        app.settle();
        assert_ne!(at(&app), before);
    }

    #[test]
    fn a_column_is_taken_away_and_put_back_without_closing_the_menu() {
        let mut app = open();
        app.press("label:Data").unwrap();
        app.wait_for("id:frames >> text:Sats").unwrap();
        app.press("id:frames >> label:Columns").unwrap();
        let sats = "role:menuitemcheckbox[Satellites]";
        let is_on = |app: &Headless| {
            let state = app.screen().accessibility_state(sats).unwrap();
            state.checked == Some(nsh_core::Checked::True)
        };
        assert!(is_on(&app));
        app.press(sats).unwrap();
        app.wait_for_gone("id:frames >> text:Sats", WAIT).unwrap();
        assert!(!is_on(&app));
        app.press(sats).unwrap();
        app.settle();
        assert!(is_on(&app));
    }

    #[test]
    fn the_lines_of_a_view_are_pulled_after_another_view_was_shown() {
        let mut app = open();
        app.press("label:Data").unwrap();
        app.wait_for("id:frames").unwrap();
        app.wait_for("id:frames >> label:Columns").unwrap();
        // Over the frames, where the view before has one that lies the other way: down until they
        // fold
        app.drag(
            "id:splitter >> nth=1",
            point(px(0.0), px(500.0)),
            DragOptions::default(),
        )
        .unwrap();
        app.wait_for_gone("id:frames >> label:Columns", WAIT)
            .unwrap();
    }

    #[test]
    fn the_panels_of_a_view_ready_move_but_neither_come_nor_go() {
        let mut app = open();
        app.wait_for("Video started").unwrap();
        app.wait_for_gone("label:Remove from view", WAIT).unwrap();
        app.right_click("id:view >> nth=0").unwrap();
        app.wait_for("label:Duplicate to customize").unwrap();
        for not in ["Add panel", "Rename", "Delete", "Reset to the original"] {
            app.wait_for_gone(&format!("label:{not}"), WAIT).unwrap();
        }
        app.press_key("escape").unwrap();
        app.press("id:events >> label:Events >> nth=0").unwrap();
        app.wait_for_gone("Video started", WAIT).unwrap();
        app.right_click("id:view >> nth=0").unwrap();
        app.press("label:Reset to the original").unwrap();
        app.wait_for("Video started").unwrap();
    }

    #[test]
    fn a_view_of_ones_own_is_made_named_and_deleted() {
        let mut app = open();
        app.press("label:New view").unwrap();
        // Its name is asked for in its tab
        app.wait_for("This view is empty.").unwrap();
        app.type_text("id:in-place", "Mine").unwrap();
        app.press("label:Add panel").unwrap();
        app.press("label:Sticks").unwrap();
        app.wait_for("id:remote").unwrap();
        app.wait_for("label:Mine").unwrap();
        app.wait_for_gone("This view is empty.", WAIT).unwrap();
        app.press("label:Remove from view").unwrap();
        app.wait_for("This view is empty.").unwrap();
        app.right_click("label:Mine").unwrap();
        app.press("label:Delete").unwrap();
        app.wait_for_gone("label:Mine", WAIT).unwrap();
        app.press("label:Undo").unwrap();
        app.wait_for("label:Mine").unwrap();
        app.wait_for("This view is empty.").unwrap();
    }

    #[test]
    fn only_the_views_of_ones_own_change_place_after_those_ready() {
        let mut app = open();
        app.wait_for("id:view >> nth=5 >> text:Data").unwrap();
        for name in ["One", "Two"] {
            app.press("label:New view").unwrap();
            app.type_text("id:in-place", name).unwrap();
            app.press_key("enter").unwrap();
            app.wait_for(&format!("label:{name}")).unwrap();
        }
        app.wait_for("id:view >> nth=7 >> text:Two").unwrap();
        let far = |app: &mut Headless, name: &str, by: f32| {
            let by = point(px(by), px(0.0));
            app.drag(&format!("label:{name}"), by, DragOptions::default())
                .unwrap();
        };
        far(&mut app, "Two", -600.0);
        app.wait_for("id:view >> nth=6 >> text:Two").unwrap();
        far(&mut app, "Path", 300.0);
        app.wait_for("id:view >> nth=1 >> text:Path").unwrap();
        // A right click shows the view it is on
        app.right_click("label:Path").unwrap();
        app.wait_for("label:Distance").unwrap();
    }

    #[test]
    fn the_views_are_kept_for_every_flight_of_the_kind() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        open_row(&mut app, "v11_spark");
        app.wait_for("id:events").unwrap();
        app.press("id:events >> label:Events >> nth=0").unwrap();
        app.right_click("id:view >> nth=0").unwrap();
        app.press("label:Duplicate to customize").unwrap();
        app.type_text("id:in-place", "Mine").unwrap();
        app.press_key("enter").unwrap();
        app.wait_for("label:Mine").unwrap();
        app.press("id:map >> label:Remove from view").unwrap();
        drop(app);

        let mut app = start(Some(data.path()));
        app.wait_for("2 flights").unwrap();
        open_row(&mut app, "v11_mavic2");
        app.wait_for("id:map").unwrap();
        app.right_click("id:view >> nth=0").unwrap();
        app.wait_for("label:Reset to the original").unwrap();
        app.press_key("escape").unwrap();
        app.press("label:Mine").unwrap();
        app.wait_for("id:events").unwrap();
        app.right_click("label:Mine").unwrap();
        app.wait_for("label:Rename").unwrap();
    }

    #[test]
    fn a_view_of_ones_own_is_on_every_flight() {
        let mut app = open();
        app.press("label:New view").unwrap();
        app.type_text("id:in-place", "Mine").unwrap();
        app.press_key("enter").unwrap();
        app.press("label:Add panel").unwrap();
        app.press("label:Gimbal").unwrap();
        app.wait_for_gone("This view is empty.", WAIT).unwrap();
        // One that knows nothing of the gimbal
        add(&mut app, &["v11_mavic2.txt"]);
        app.wait_for("id:tab >> nth=1 >> text:v11_mavic2").unwrap();
        app.press("label:Mine").unwrap();
        app.wait_for("This flight has no data for this view.")
            .unwrap();
        app.wait_for("text:Gimbal").unwrap();
    }

    #[test]
    fn a_flight_dragged_by_its_tab_changes_place() {
        let mut app = open();
        add(&mut app, &["v11_spark.txt"]);
        app.wait_for("id:tab >> nth=1 >> text:v11_spark").unwrap();
        let by = point(px(-200.0), px(0.0));
        let hold = |app: &mut Headless| {
            app.drag_and_hold("id:tab >> nth=1", by, DragOptions::default())
                .unwrap();
            // Its copy, and where it goes: the place of the first one
            app.wait_for("id:dragged >> text:v11_spark").unwrap();
            let start = |at: &str| {
                let at = app.screen().layout(at).unwrap().unwrap();
                at.bounds.origin.x.0
            };
            assert_eq!(start("id:drop-place"), start("id:tab >> nth=0") + 2.0);
        };
        hold(&mut app);
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:dragged", WAIT).unwrap();
        app.drop_held().unwrap();
        app.wait_for("id:tab >> nth=1 >> text:v11_spark").unwrap();
        hold(&mut app);
        app.drop_held().unwrap();
        app.wait_for_gone("id:dragged", WAIT).unwrap();
        app.wait_for("id:tab >> nth=0 >> text:v11_spark").unwrap();
    }

    #[test]
    fn the_table_shows_the_records() {
        let mut app = open();
        app.press("label:Data").unwrap();
        app.wait_for("id:frames").unwrap();
        app.wait_for("Time").unwrap();
        app.press("label:Rows").unwrap();
        app.press("label:1 Hz").unwrap();
    }

    #[test]
    fn a_log_opens_in_its_tab_once() {
        let mut app = start(None);
        add(&mut app, &["v11_spark.txt"]);
        // In the list, and on its tab
        app.wait_for("id:list >> label:v11_spark").unwrap();
        app.wait_for("1 flight").unwrap();
        add(&mut app, &["v11_spark.txt"]);
        app.wait_for("1 flight").unwrap();
        app.wait_for_gone("text:v11_spark >> nth=3", WAIT).unwrap();
    }

    #[test]
    fn several_logs_join_the_list_and_say_what_failed() {
        let mut app = start(None);
        add(
            &mut app,
            &["v8_phantom3.txt", "README.md", "v11_mavic2.txt"],
        );
        app.wait_for("1 of 3 files failed").unwrap();
        app.press("label:Show details").unwrap();
        app.wait_for("README.md isn't a supported flight log.")
            .unwrap();
        app.wait_for("2 flights").unwrap();
    }

    #[test]
    fn a_search_narrows_the_list() {
        let mut app = start(None);
        add(&mut app, &["v8_phantom3.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights").unwrap();
        app.type_text("id:search", "mavic").unwrap();
        app.wait_for("1 of 2 flights").unwrap();
        app.wait_for_gone("v8_phantom3", WAIT).unwrap();
    }

    #[test]
    fn filters_narrow_the_list_and_the_totals_until_taken_off() {
        let mut app = start(None);
        add(&mut app, &["v8_phantom3.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        app.wait_for("id:list >> label:v11_mavic2").unwrap();
        app.right_click("id:list >> label:v11_mavic2").unwrap();
        app.press("label:Red").unwrap();
        app.press("label:Filter").unwrap();
        app.press("id:filters >> label:Red").unwrap();
        app.wait_for("1 of 2 flights").unwrap();
        app.wait_for("of 2, filtered").unwrap();
        app.wait_for_gone("id:list >> label:Humacao, PR", WAIT)
            .unwrap();
        // Both at once leave none
        app.press("id:filters >> label:7 days").unwrap();
        app.wait_for("No matching flights").unwrap();
        app.press("id:filters >> label:Clear all").unwrap();
        app.wait_for("id:list >> label:Humacao, PR").unwrap();
        app.wait_for_gone("id:chips", WAIT).unwrap();
    }

    #[test]
    fn the_filters_stay_beside_the_list_until_closed() {
        let mut app = start(None);
        add(&mut app, &["v8_phantom3.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        app.wait_for("id:list >> label:v11_mavic2").unwrap();
        app.press("label:Filter").unwrap();
        app.wait_for("id:filters >> text:2 flights").unwrap();
        // None has any
        assert!(!app.shows("id:filters >> text:Tags"));
        for kind in ["Aircraft", "Batteries"] {
            app.wait_for(&format!("id:filters >> text:{kind}")).unwrap();
        }
        // The flights are worked on meanwhile
        app.press("id:list >> label:v11_mavic2").unwrap();
        app.wait_for("label:Play").unwrap();
        app.wait_for("id:filters").unwrap();
        // With the list, and back
        app.press_key("mod+b").unwrap();
        app.wait_for_gone("id:filters", WAIT).unwrap();
        app.press_key("mod+b").unwrap();
        app.wait_for("id:filters").unwrap();
        app.press("label:Close filters").unwrap();
        app.wait_for_gone("id:filters", WAIT).unwrap();
        app.press("label:Filter").unwrap();
        app.wait_for("id:filters").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:filters", WAIT).unwrap();
    }

    #[test]
    fn aircraft_are_filtered_by_the_name_in_their_log_or_by_model() {
        let mut app = start(None);
        add(&mut app, &["v11_spark.txt", "v8_mavic2enterprise.txt"]);
        app.wait_for("2 flights added").unwrap();
        app.press("label:Filter").unwrap();
        app.press("id:filters >> label:Mavic 2 Enterprise").unwrap();
        listed(&mut app, &["v8_mavic2enterprise"]);
        // The other one of the same kind is added to it
        app.press("id:filters >> label:Profesor").unwrap();
        listed(&mut app, &["v11_spark", "v8_mavic2enterprise"]);
        app.press("id:filters >> label:Mavic 2 Enterprise").unwrap();
        listed(&mut app, &["v11_spark"]);
        app.press("id:filters >> label:Clear").unwrap();
        listed(&mut app, &["v11_spark", "v8_mavic2enterprise"]);
    }

    #[test]
    fn a_flight_removed_from_the_session_is_put_back_as_it_was() {
        let mut app = start(None);
        add(&mut app, &["v8_phantom3.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        app.wait_for("id:list >> label:v11_mavic2").unwrap();
        app.right_click("id:list >> label:v11_mavic2").unwrap();
        app.press("label:Red").unwrap();
        app.right_click("id:list >> label:v11_mavic2").unwrap();
        app.press("label:Remove").unwrap();
        app.wait_for("Removed").unwrap();
        app.wait_for_gone("id:list >> label:v11_mavic2", WAIT)
            .unwrap();
        app.press("label:Undo").unwrap();
        app.wait_for("id:list >> label:v11_mavic2").unwrap();
        app.press("label:Filter").unwrap();
        app.press("id:filters >> label:Red").unwrap();
        listed(&mut app, &["v11_mavic2"]);
    }

    #[test]
    fn the_flights_are_listed_in_another_order() {
        let mut app = start(None);
        add(&mut app, &["v8_phantom3.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        app.press("label:Sort").unwrap();
        app.press("label:Height").unwrap();
        // The months go with the dates
        app.wait_for_gone("text:1 flight, 1 min", WAIT).unwrap();
        app.wait_for("text:Height").unwrap();
    }

    #[test]
    fn the_logs_of_a_folder_are_added() {
        let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for name in ["v11_spark.txt", "v11_mavic2.txt"] {
            std::fs::copy(fixture(name), folder.path().join(name)).unwrap();
        }
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        app.on_open_dialog(vec![folder.path().to_owned()]).unwrap();
        app.press("label:Add flights").unwrap();
        app.press("label:Add folder").unwrap();
        app.wait_for("2 flights added").unwrap();
    }

    #[test]
    fn the_flights_are_there_at_the_next_start() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        app.wait_for("My flights").unwrap();
        add(&mut app, &["v8_phantom3.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        drop(app);

        let mut app = start(Some(data.path()));
        app.wait_for("2 flights").unwrap();
        open_row(&mut app, "v11_mavic2");
        app.wait_for("Flight states").unwrap();
    }

    #[test]
    fn a_flight_is_renamed_put_in_the_trash_and_taken_back() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt"]);
        app.wait_for("id:list >> label:v11_spark").unwrap();
        app.long_press("id:list >> label:v11_spark").unwrap();
        app.press("label:Rename").unwrap();
        app.type_text("id:name", " again").unwrap();
        app.press("label:Rename").unwrap();
        app.wait_for("id:list >> label:v11_spark again").unwrap();

        app.long_press("id:list >> label:v11_spark again").unwrap();
        app.press("label:Move to trash").unwrap();
        // Its tab goes with it
        app.wait_for("Replay a flight").unwrap();
        app.press("label:Undo").unwrap();
        app.wait_for("id:list >> label:v11_spark again").unwrap();

        app.long_press("id:list >> label:v11_spark again").unwrap();
        app.press("label:Move to trash").unwrap();
        app.wait_for("Replay a flight").unwrap();
        app.press("label:Trash, 1").unwrap();
        app.wait_for("Trash, 1 flight").unwrap();
        app.press("id:list >> label:v11_spark again").unwrap();
        app.press("label:Delete permanently").unwrap();
        app.press("label:Erase").unwrap();
        app.wait_for("Trash, 0 flights").unwrap();
    }

    #[test]
    fn a_library_that_is_open_elsewhere_says_where() {
        let data = tempfile::tempdir().unwrap();
        let mut first = start(Some(data.path()));
        first.wait_for("Replay a flight").unwrap();
        let mut second = start(Some(data.path()));
        second.wait_for("label:Try again").unwrap();
        // It is this computer: there is nothing to take
        second.wait_for_gone("label:Open here", WAIT).unwrap();
        drop(first);
        second.press("label:Try again").unwrap();
        second.wait_for("Replay a flight").unwrap();
    }

    #[test]
    fn an_encrypted_log_waits_in_the_list() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v14_mini4pro.txt"]);
        app.wait_for("Needs a DJI key").unwrap();
    }

    #[test]
    fn the_overview_shows_the_flights_on_a_map_and_keeps_it() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v11_mavic2.txt"]);
        app.press("id:tab-overview").unwrap();
        app.wait_for("flight time").unwrap();
        app.press("id:overview >> label:Map").unwrap();
        app.wait_for("id:atlas").unwrap();
        app.wait_for("label:Fit all flights").unwrap();
        app.type_text("id:search", "spark").unwrap();
        app.wait_for("of 2, filtered").unwrap();
        // Alone in the middle of the map, two presses open it
        press_land(&mut app, 2, "Flight states");
        app.press("id:tab-overview").unwrap();
        app.wait_for("id:atlas").unwrap();
        drop(app);

        let mut app = start(Some(data.path()));
        app.wait_for("id:atlas").unwrap();
        app.press("id:overview >> label:Totals").unwrap();
        app.wait_for_gone("id:atlas", WAIT).unwrap();
        app.wait_for("flight time").unwrap();
    }

    #[test]
    fn the_flights_in_sight_on_the_map_are_listed_alone() {
        let mut app = start(None);
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v11_mavic2enterprise.txt"]);
        app.wait_for("text:2 flights added").unwrap();
        app.press("id:tab-overview").unwrap();
        app.press("id:overview >> label:Map").unwrap();
        app.wait_for("label:Fit all flights").unwrap();
        app.wait_for_gone("Show only this flight", WAIT).unwrap();
        // One flight comes to the middle, and the other goes out of the view
        let by = point(px(500.0), px(300.0));
        app.drag("id:land", by, DragOptions::default()).unwrap();
        app.wait_for("Show only this flight").unwrap();
        app.press("label:Show only this flight").unwrap();
        app.wait_for("of 2, filtered").unwrap();
        app.wait_for_gone("id:list >> label:v11_spark", WAIT)
            .unwrap();
        listed(&mut app, &["v11_mavic2enterprise"]);
        app.wait_for_gone("Show only this flight", WAIT).unwrap();
        // The totals are of those too
        app.press("id:overview >> label:Totals").unwrap();
        app.wait_for("flight time").unwrap();
        app.press("label:Remove the filter In this area").unwrap();
        listed(&mut app, &["v11_spark", "v11_mavic2enterprise"]);
    }

    #[test]
    fn the_flights_without_a_position_are_listed_from_the_map() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v14_mini4pro.txt"]);
        app.wait_for("id:list >> label:v14_mini4pro").unwrap();
        app.press("id:tab-overview").unwrap();
        app.press("id:overview >> label:Map").unwrap();
        app.press("label:Show 1 flight without position").unwrap();
        app.wait_for_gone("id:list >> label:v11_spark", WAIT)
            .unwrap();
        listed(&mut app, &["v14_mini4pro"]);
        app.press("label:Remove the filter Without position")
            .unwrap();
        listed(&mut app, &["v11_spark", "v14_mini4pro"]);
        // From the panel too, by its date
        app.press("label:Filter").unwrap();
        app.press("id:filters >> label:Without date").unwrap();
        app.wait_for_gone("id:list >> label:v11_spark", WAIT)
            .unwrap();
        app.press("id:filters >> label:Without date").unwrap();
        app.press_key("escape").unwrap();
        // Called by its file, it is found by it
        app.type_text("id:search", "v14").unwrap();
        app.wait_for_gone("id:list >> label:v11_spark", WAIT)
            .unwrap();
        listed(&mut app, &["v14_mini4pro"]);
    }

    #[test]
    fn a_flight_pressed_on_the_map_is_told_before_it_opens() {
        let mut app = start(None);
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v11_mavic2enterprise.txt"]);
        app.wait_for("text:2 flights added").unwrap();
        app.press("id:tab-overview").unwrap();
        app.press("id:overview >> label:Map").unwrap();
        app.type_text("id:search", "spark").unwrap();
        app.wait_for("of 2, filtered").unwrap();
        press_land(&mut app, 1, "id:picked >> v11_spark");
        // The search has the keys no more
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:picked", WAIT).unwrap();
        // Not the second press of a double click
        app.wait(Duration::from_millis(1600)).unwrap();
        press_land(&mut app, 1, "id:picked >> v11_spark");
        app.press("id:picked >> label:Open").unwrap();
        app.wait_for("Flight states").unwrap();
    }

    #[test]
    fn the_units_change_what_is_open_and_are_kept() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        app.press("label:Front Range foothills").unwrap();
        app.wait_for("20.6 m/s").unwrap();
        app.wait_for("text:Example added").unwrap();
        app.press("label:Library").unwrap();
        app.press("label:Settings").unwrap();
        app.press("label:km/h").unwrap();
        app.press("label:Feet").unwrap();
        app.press("label:Close settings").unwrap();
        app.wait_for("74.1 km/h").unwrap();
        app.wait_for("139 ft").unwrap();
        drop(app);

        let mut app = start(Some(data.path()));
        // The example joined the library
        app.wait_for("id:list >> label:Front Range foothills")
            .unwrap();
        open_row(&mut app, "Front Range foothills");
        app.wait_for("74.1 km/h").unwrap();
    }

    #[test]
    fn a_key_that_cannot_be_read_is_told_and_tried_again() {
        let data = tempfile::tempdir().unwrap();
        // Not a file: it can't be read
        let kept = data.path().join("dji-api-key.debug");
        std::fs::create_dir(&kept).unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        settings_of(&mut app, "DJI key");
        app.wait_for("Couldn't read the App Key").unwrap();
        app.wait_for("id:app-key").unwrap();
        std::fs::remove_dir(&kept).unwrap();
        std::fs::write(&kept, "abcdefghijklmnop").unwrap();
        app.press("label:Try again").unwrap();
        app.wait_for("App Key saved").unwrap();
        app.wait_for_gone("Couldn't read the App Key", WAIT)
            .unwrap();
    }

    #[test]
    fn a_mapbox_token_is_checked_kept_and_removed() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        settings_of(&mut app, "Map");
        app.type_text("id:mapbox-token", "sk.secret").unwrap();
        app.press("label:Save").unwrap();
        app.wait_for("This is a secret token. Use a public token, which starts with pk.")
            .unwrap();
        app.clear("id:mapbox-token").unwrap();
        app.type_text("id:mapbox-token", "pk.bad").unwrap();
        app.press("label:Save").unwrap();
        app.wait_for("Mapbox rejected this token. Check it in your Mapbox account.")
            .unwrap();
        app.clear("id:mapbox-token").unwrap();
        app.type_text("id:mapbox-token", " pk.good ").unwrap();
        app.press("label:Save").unwrap();
        app.wait_for("Token saved").unwrap();
        app.press("label:Satellite imagery").unwrap();
        drop(app);

        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        settings_of(&mut app, "Map");
        app.wait_for("Token saved").unwrap();
        app.press("label:Remove").unwrap();
        app.wait_for("id:mapbox-token").unwrap();
    }

    #[test]
    fn a_key_is_checked_kept_and_removed() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v14_mini4pro.txt"]);
        app.wait_for("label:Add key").unwrap();
        app.press("label:Add key").unwrap();
        app.wait_for("1 flight waiting for a key").unwrap();
        app.type_text("id:app-key", "wrong").unwrap();
        app.press("label:Save").unwrap();
        app.wait_for(crate::key::REFUSED).unwrap();
        app.clear("id:app-key").unwrap();
        app.type_text("id:app-key", "abcdefghijklmnop").unwrap();
        app.press("label:Save").unwrap();
        // The window closes while DJI is asked
        app.press("label:Close settings").unwrap();
        app.press("label:Library").unwrap();
        app.press("label:Settings").unwrap();
        app.press("label:DJI key").unwrap();
        app.wait_for("App Key saved").unwrap();
        drop(app);

        let mut app = start_again(data.path(), "DJI returned no key");
        app.press("label:Library").unwrap();
        app.press("label:Settings").unwrap();
        app.press("label:DJI key").unwrap();
        app.wait_for("Stored in a file (debug build).").unwrap();
        app.press("label:Remove").unwrap();
        app.wait_for("label:Open DJI Developer").unwrap();
    }

    #[test]
    fn a_flight_tells_what_its_key_became() {
        for (key, told, act) in [
            ("wrong", "DJI rejected the key", Some("label:Change key")),
            ("offline", "Couldn't reach DJI", None),
            ("abcdefghijklmnop", "DJI returned no key", None),
        ] {
            let data = tempfile::tempdir().unwrap();
            // Taken by DJI once, and not any more
            std::fs::write(data.path().join("dji-api-key.debug"), key).unwrap();
            let mut app = start(Some(data.path()));
            app.wait_for("Replay a flight").unwrap();
            add(&mut app, &["v14_mini4pro.txt"]);
            app.wait_for(told).unwrap();
            let Some(act) = act else {
                continue;
            };
            app.wait_for(act).unwrap();
            app.press(act).unwrap();
            app.wait_for("DJI rejected this key. Remove it and enter another one.")
                .unwrap();
            // Without it, the flight needs one again
            app.press("label:Remove").unwrap();
            app.wait_for("Needs a DJI key").unwrap();
        }
    }

    #[test]
    fn what_is_written_about_a_flight_is_kept() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        app.wait_for("id:list >> label:v11_mavic2").unwrap();
        open_row(&mut app, "v11_spark");
        card(&mut app);
        app.press("label:Add tag").unwrap();
        app.type_text("label:Find or create a tag", "sea").unwrap();
        app.press("label:Create sea").unwrap();
        app.wait_for("label:Remove sea").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:tag", WAIT).unwrap();
        app.press("label:Edit note").unwrap();
        app.type_text("id:note", "Windy over the bay").unwrap();
        // Before it was kept, another one is shown
        open_row(&mut app, "v11_mavic2");
        app.wait_for("id:info >> text:v11_mavic2.txt").unwrap();
        open_row(&mut app, "v11_spark");
        card(&mut app);
        app.wait_for("Windy over the bay").unwrap();
        app.press("id:info >> label:Show the flights with sea")
            .unwrap();
        app.wait_for("label:Remove the filter sea").unwrap();
        app.wait_for_gone("id:list >> label:v11_mavic2", WAIT)
            .unwrap();
        // Out of what is listed, it is still told about
        app.press("label:Remove sea").unwrap();
        app.wait_for("0 of 2 flights").unwrap();
        app.wait_for("Windy over the bay").unwrap();
        // Those open would be again
        app.press_key("w").unwrap();
        app.press_key("ctrl+w").unwrap();
        app.wait_for_gone("id:tab", WAIT).unwrap();
        drop(app);

        let mut app = start(Some(data.path()));
        app.wait_for("2 flights").unwrap();
        // Without opening it
        app.right_click("id:list >> label:v11_spark").unwrap();
        app.press("label:Note").unwrap();
        app.wait_for("Windy over the bay").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:info", WAIT).unwrap();
    }

    #[test]
    fn the_tags_of_the_flight_shown_are_among_its_details() {
        let mut app = open();
        app.right_click("id:tab").unwrap();
        app.wait_for("label:Tags").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("label:Tags", WAIT).unwrap();
        app.right_click("id:tab").unwrap();
        app.press("label:Tags").unwrap();
        for tag in ["sea", "wind"] {
            app.type_text("label:Find or create a tag", tag).unwrap();
            app.press_key("enter").unwrap();
            app.wait_for(&format!("label:Show the flights with {tag}"))
                .unwrap();
        }
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:tag", WAIT).unwrap();
        app.press("label:Show the flights with wind").unwrap();
        app.wait_for("label:Remove the filter wind").unwrap();
    }

    #[test]
    fn a_flight_looked_at_leaves_its_tab_to_the_next_until_kept() {
        let mut app = start(None);
        let logs = ["v11_spark.txt", "v11_mavic2.txt", "v8_phantom3.txt"];
        add(&mut app, &logs);
        app.wait_for("3 flights added").unwrap();
        listed(&mut app, &["v11_spark", "v11_mavic2", "Humacao, PR"]);
        app.press("id:list >> label:v11_spark").unwrap();
        app.wait_for("id:tab >> text:v11_spark").unwrap();
        app.press("label:Battery").unwrap();
        app.wait_for_gone("Flight states", WAIT).unwrap();
        // The next one takes its tab, on the same view
        app.press("id:list >> label:v11_mavic2").unwrap();
        app.wait_for("id:tab >> text:v11_mavic2").unwrap();
        app.wait_for_gone("id:tab >> text:v11_spark", WAIT).unwrap();
        app.wait_for_gone("Flight states", WAIT).unwrap();
        // Kept, it leaves it to none
        app.press("id:tab").unwrap();
        app.press("id:tab").unwrap();
        app.press("id:list >> label:Humacao, PR").unwrap();
        app.wait_for("id:tab >> nth=1 >> text:Humacao, PR").unwrap();
        app.wait_for("id:tab >> nth=0 >> text:v11_mavic2").unwrap();
        open_row(&mut app, "v11_spark");
        app.wait_for("id:tab >> nth=1 >> text:v11_spark").unwrap();
        app.press("id:list >> label:Humacao, PR").unwrap();
        app.wait_for("id:tab >> nth=2 >> text:Humacao, PR").unwrap();
    }

    #[test]
    fn several_flights_are_changed_at_once() {
        let mut app = start(None);
        add(
            &mut app,
            &["v11_spark.txt", "v11_mavic2.txt", "v8_phantom3.txt"],
        );
        app.wait_for("3 flights added").unwrap();
        listed(&mut app, &["v11_spark", "v11_mavic2", "Humacao, PR"]);
        let pressed = |app: &mut Headless, name: &str, key: &str| {
            app.hold_keys(key, true).unwrap();
            app.press(&format!("id:list >> label:{name}")).unwrap();
            app.hold_keys(key, false).unwrap();
        };
        // The menu of one of those selected is about them all
        let asked = |app: &mut Headless, what: &str| {
            app.right_click("id:list >> label:v11_mavic2").unwrap();
            app.wait_for(what).unwrap();
        };
        app.press("id:list >> label:v11_spark").unwrap();
        pressed(&mut app, "v11_mavic2", "mod");
        asked(&mut app, "label:Tags");
        app.wait_for_gone("label:Rename", WAIT).unwrap();
        app.press("label:Tags").unwrap();
        app.type_text("label:Find or create a tag", "sea").unwrap();
        app.press_key("enter").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:tag", WAIT).unwrap();
        // It closed the tags, not the selection
        asked(&mut app, "label:Green");
        app.wait_for_gone("label:Rename", WAIT).unwrap();
        app.press("label:Green").unwrap();
        // The one they have is taken off, then given again
        asked(&mut app, "label:Remove Green");
        app.press_key("escape").unwrap();
        app.wait_for_gone("label:Remove Green", WAIT).unwrap();
        asked(&mut app, "label:Remove Green");
        app.press("label:Remove Green").unwrap();
        app.wait_for_gone("label:Remove Green", WAIT).unwrap();
        asked(&mut app, "label:Green");
        app.press("label:Green").unwrap();
        app.press("label:Filter").unwrap();
        app.press("id:filters >> label:Green").unwrap();
        app.wait_for("id:filters >> label:sea").unwrap();
        app.wait_for_gone("id:list >> label:Humacao, PR", WAIT)
            .unwrap();
        app.press("id:filters >> label:Clear all").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for("id:list >> label:Humacao, PR").unwrap();
        app.wait_for_gone("id:filters", WAIT).unwrap();

        // From the menu of another one, which is then the only one selected
        app.right_click("id:list >> label:Humacao, PR").unwrap();
        app.wait_for("label:Rename").unwrap();
        app.press("label:Tags").unwrap();
        app.type_text("label:Find or create a tag", "land").unwrap();
        app.press("label:Create land").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:tag", WAIT).unwrap();

        app.press_key("mod+a").unwrap();
        asked(&mut app, "label:Tags");
        app.wait_for_gone("label:Rename", WAIT).unwrap();
        // Once for the menu, once for the selection
        app.press_key("escape").unwrap();
        app.wait_for_gone("label:Tags", WAIT).unwrap();
        app.press_key("escape").unwrap();
        asked(&mut app, "label:Rename");
        app.press_key("escape").unwrap();
        app.wait_for_gone("label:Rename", WAIT).unwrap();
        app.press_key("mod+a").unwrap();
        asked(&mut app, "label:Remove");
        app.press("label:Remove").unwrap();
        app.wait_for("Removed").unwrap();
        app.wait_for("0 flights").unwrap();
    }

    #[test]
    fn a_range_is_selected_then_taken_off_and_put_back() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        let logs = ["v11_spark.txt", "v11_mavic2.txt", "v8_phantom3.txt"];
        add(&mut app, &logs);
        app.wait_for("3 flights added").unwrap();
        listed(&mut app, &["v11_spark", "v11_mavic2", "Humacao, PR"]);
        // The first and the last of the list
        app.press("id:list >> label:v11_mavic2").unwrap();
        app.hold_keys("shift", true).unwrap();
        app.press("id:list >> label:Humacao, PR").unwrap();
        app.hold_keys("shift", false).unwrap();
        app.right_click("id:list >> label:v11_mavic2").unwrap();
        app.press("label:Move to trash").unwrap();
        app.wait_for("Moved to trash").unwrap();
        app.wait_for("label:Trash, 3").unwrap();
        app.press("label:Undo").unwrap();
        app.wait_for("id:list >> label:v11_spark").unwrap();
        app.wait_for_gone("label:Trash, 3", WAIT).unwrap();
    }

    #[test]
    fn a_flight_its_aircraft_and_its_battery_are_named() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt"]);
        app.wait_for("id:list >> label:v11_spark").unwrap();
        card(&mut app);
        for (what, name, shown) in [
            ("label:Name this aircraft", "Old one", "Old one"),
            ("label:Name this battery", "Third", "Third"),
        ] {
            app.press(what).unwrap();
            app.type_text("id:in-place", name).unwrap();
            app.press_key("enter").unwrap();
            app.wait_for_gone("id:in-place", WAIT).unwrap();
            app.wait_for(&format!("id:info >> {shown}")).unwrap();
        }
        // Escape leaves it as it was
        app.press("label:Name this aircraft").unwrap();
        app.type_text("id:in-place", "Not this").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:in-place", WAIT).unwrap();
        app.wait_for("id:info >> Old one").unwrap();
        drop(app);

        let mut app = start(Some(data.path()));
        app.wait_for("1 flight").unwrap();
        open_row(&mut app, "v11_spark");
        card(&mut app);
        app.wait_for("id:info >> Old one").unwrap();
        app.wait_for("id:info >> Third").unwrap();
    }

    #[test]
    fn the_totals_name_the_equipment_and_list_its_flights() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        app.press("id:tab-overview").unwrap();
        app.type_text("id:search", "spark").unwrap();
        app.wait_for("of 2, filtered").unwrap();
        for (what, name, place) in [
            ("label:Rename this aircraft", "Old one", "id:aircraft"),
            ("label:Rename this battery", "Third", "id:batteries"),
        ] {
            app.press(what).unwrap();
            app.type_text("id:in-place", name).unwrap();
            app.press_key("enter").unwrap();
            app.wait_for_gone("id:in-place", WAIT).unwrap();
            app.wait_for(&format!("{place} >> text:{name}")).unwrap();
        }
        // The battery tells what it flew on
        app.wait_for("id:batteries >> text:Old one").unwrap();
        app.wait_for("id:months >> label:Hours").unwrap();
        app.press("label:Clear search").unwrap();
        app.wait_for_gone("of 2, filtered", WAIT).unwrap();
        // Its name lists its flights alone, then all of them again
        app.press("id:aircraft >> text:Old one").unwrap();
        app.wait_for("of 2, filtered").unwrap();
        listed(&mut app, &["v11_spark"]);
        app.press("id:aircraft >> text:Old one").unwrap();
        listed(&mut app, &["v11_spark", "v11_mavic2"]);
    }

    #[test]
    fn a_drag_over_the_bars_lists_the_flights_of_their_days() {
        let mut app = start(None);
        app.wait_for("Replay a flight").unwrap();
        // Of 2018, then of 2019
        add(&mut app, &["v8_mavicpro.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        app.press("id:tab-overview").unwrap();
        // From the middle to the end: the last months
        let to_the_end = point(px(2000.0), px(0.0));
        app.drag("id:history", to_the_end, DragOptions::default())
            .unwrap();
        app.wait_for("of 2, filtered").unwrap();
        listed(&mut app, &["v11_mavic2"]);
        app.wait_for("id:chips").unwrap();
        app.press("label:Remove the filter 15 Oct 2018 to 3 Mar 2019")
            .unwrap();
        listed(&mut app, &["v8_mavicpro", "v11_mavic2"]);
        app.wait_for_gone("id:chips", WAIT).unwrap();
    }

    #[test]
    fn a_dialog_has_the_notices_over_it_and_escape_closes_it() {
        let mut app = open();
        add(&mut app, &["v11_spark.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        app.press_key("mod+,").unwrap();
        app.wait_for("role:dialog[Settings] >> 2 flights added")
            .unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("role:dialog[Settings]", WAIT).unwrap();
        app.wait_for("2 flights added").unwrap();
    }

    #[test]
    fn the_keys_are_told_from_other_keyboards_too() {
        let mut app = open();
        for slash in ["mod+/", "shift+mod+."] {
            app.press_key(slash).unwrap();
            app.wait_for("role:dialog[Keyboard shortcuts]").unwrap();
            app.press_key("escape").unwrap();
            app.wait_for_gone("role:dialog[Keyboard shortcuts]", WAIT)
                .unwrap();
        }
        // A French keyboard types a dash for 6, and 1 with Shift
        for (key, view) in [
            ("6", "Data"),
            ("1", "Flight"),
            ("-", "Data"),
            ("shift+1", "Flight"),
        ] {
            app.press_key(key).unwrap();
            app.settle();
            let shown = app.screen().selected(&format!("role:tab[{view}]"));
            assert_eq!(shown, Ok(true), "{key}");
        }
        app.press_key("shift+0").unwrap();
        app.wait_for("text:Aircraft").unwrap();
    }

    #[test]
    fn the_bar_names_the_tab_shown_and_leads_to_what_the_app_is() {
        let mut app = open();
        app.wait_for("id:title >> text:Front Range foothills")
            .unwrap();
        app.press("id:tab-overview").unwrap();
        app.wait_for("id:title >> text:Search flights and actions")
            .unwrap();
        app.press("label:About DroneRefly").unwrap();
        app.wait_for("role:dialog[About DroneRefly] >> text:MIT")
            .unwrap();
    }

    #[test]
    fn what_is_typed_finds_a_flight_a_view_or_an_action() {
        let mut app = open();
        add(&mut app, &["v11_spark.txt"]);
        app.wait_for("id:title >> text:v11_spark").unwrap();
        // The last one shown before this one comes first
        app.press("label:Search flights and actions").unwrap();
        app.wait_for("role:dialog[Go to] >> text:Recent flights")
            .unwrap();
        app.press_key("enter").unwrap();
        app.wait_for("id:title >> text:Front Range foothills")
            .unwrap();
        app.wait_for_gone("role:dialog[Go to]", WAIT).unwrap();
        // By what it flew with
        app.press_key("mod+k").unwrap();
        let field = "label:Find a flight or an action";
        app.wait_for("role:dialog[Go to]").unwrap();
        app.type_text(field, "spark").unwrap();
        app.wait_for("role:dialog[Go to] >> text:Flights").unwrap();
        app.press_key("enter").unwrap();
        app.wait_for("id:title >> text:v11_spark").unwrap();
        // A view, then an action, which opens its own dialog
        app.press_key("mod+k").unwrap();
        app.wait_for("role:dialog[Go to]").unwrap();
        app.type_text(field, "batt").unwrap();
        app.press_key("enter").unwrap();
        app.wait_for_gone("role:dialog[Go to]", WAIT).unwrap();
        app.press_key("mod+k").unwrap();
        app.wait_for("role:dialog[Go to]").unwrap();
        app.type_text(field, "preferences").unwrap();
        app.press_key("enter").unwrap();
        app.wait_for("role:dialog[Settings]").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("role:dialog[Settings]", WAIT).unwrap();
        // Its keys close it too
        app.press_key("mod+k").unwrap();
        app.wait_for("role:dialog[Go to]").unwrap();
        app.press_key("mod+k").unwrap();
        app.wait_for_gone("role:dialog[Go to]", WAIT).unwrap();
    }

    #[test]
    fn the_flights_open_and_the_sort_are_there_at_the_next_start() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v8_phantom3.txt"]);
        listed(&mut app, &["v11_spark", "Humacao, PR"]);
        open_row(&mut app, "v11_spark");
        app.wait_for("id:tab >> text:v11_spark").unwrap();
        open_row(&mut app, "Humacao, PR");
        app.wait_for("id:tab >> text:Humacao, PR").unwrap();
        app.press("id:tab >> text:v11_spark").unwrap();
        app.wait_for("id:title >> text:v11_spark").unwrap();
        app.press("label:Sort").unwrap();
        app.press("label:Name").unwrap();
        app.wait_for("label:Sort >> text:Name").unwrap();
        drop(app);

        let mut app = start(Some(data.path()));
        app.wait_for("id:title >> text:v11_spark").unwrap();
        app.wait_for("id:tab >> text:Humacao, PR").unwrap();
        app.wait_for("label:Sort >> text:Name").unwrap();
        let left = |of: &str| app.screen().layout(of).unwrap().unwrap().bounds.origin.x;
        assert!(left("id:tab >> text:v11_spark") < left("id:tab >> text:Humacao, PR"));
        // Those closed stay closed
        app.press_key("w").unwrap();
        app.wait_for_gone("id:tab >> text:v11_spark", WAIT).unwrap();
        drop(app);
        let mut app = start(Some(data.path()));
        app.wait_for("id:title >> text:Humacao, PR").unwrap();
        assert_eq!(app.screen().count("id:tab >> text:v11_spark"), Ok(0));
    }

    #[test]
    fn the_columns_of_the_frames_are_pulled_and_moved_for_good() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        app.press("label:Front Range foothills").unwrap();
        app.wait_for("Flight states").unwrap();
        app.press("label:Data").unwrap();
        app.wait_for("id:frames >> text:Time").unwrap();
        let left = |app: &Headless, name: &str| {
            let title = format!("id:frames >> text:{name}");
            app.screen()
                .layout(&title)
                .unwrap()
                .unwrap()
                .bounds
                .origin
                .x
                .0
        };
        let (sats, height) = (left(&app, "Sats"), left(&app, "Height (m)"));
        assert!(sats < height);
        // What comes after it goes along
        let by = |x: f32| point(px(x), px(0.0));
        app.drag(
            "id:resize:gnss_satellites",
            by(60.0),
            DragOptions::default(),
        )
        .unwrap();
        let now = left(&app, "Height (m)");
        assert!((now - height - 60.0).abs() < 2.0, "{height} {now}");
        // By its title, over the next one
        app.drag("id:frames >> text:Sats", by(140.0), DragOptions::default())
            .unwrap();
        assert!(left(&app, "Sats") > left(&app, "Height (m)"));
        let sats = left(&app, "Sats");
        drop(app);

        let mut app = start(Some(data.path()));
        app.wait_for("id:tab").unwrap();
        app.press("label:Data").unwrap();
        app.wait_for("id:frames >> text:Time").unwrap();
        assert!((left(&app, "Sats") - sats).abs() < 2.0);
        // The keys stay those of the player, once a row was pressed
        app.press("id:frames >> text:0:00.5").unwrap();
        app.press_key("space").unwrap();
        app.wait_for("label:Pause").unwrap();
        app.press_key("space").unwrap();
        // The usual ones again
        app.press("id:frames >> label:Columns").unwrap();
        app.press("Default columns").unwrap();
        app.settle();
        assert!((left(&app, "Height (m)") - height).abs() < 2.0);
    }

    #[test]
    fn the_keys_are_told_and_export_what_is_at_hand() {
        let mut app = open();
        app.press_key("mod+/").unwrap();
        app.wait_for("role:dialog[Keyboard shortcuts] >> text:Play or pause")
            .unwrap();
        // Not under it
        app.press_key("mod+e").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("role:dialog[Keyboard shortcuts]", WAIT)
            .unwrap();
        assert_eq!(app.screen().count("role:dialog"), Ok(0));
        app.press_key("mod+e").unwrap();
        app.wait_for("role:dialog[Export Front Range foothills]")
            .unwrap();
        app.press_key("escape").unwrap();
        // What is known of the flight can be copied, not what it is about
        let is_copied = |of: &str| app.screen().in_selectable_view(of);
        assert_eq!(is_copied("id:info >> text:2.00 km"), Ok(true));
        assert_eq!(is_copied("id:info >> text:Air time"), Ok(false));
    }

    #[test]
    fn the_keyboard_stays_in_a_dialog_and_presses_what_it_is_on() {
        let mut app = open();
        app.wait_for("role:tab[Overview]").unwrap();
        app.wait_for("role:tab[Path]").unwrap();
        app.press_key("mod+,").unwrap();
        // The first page has it, then the next one
        app.wait_for("role:tab[General]").unwrap();
        app.press_key("down").unwrap();
        app.wait_for("role:tab[Map] >> text:Map").unwrap();
        app.wait_for_gone("label:Meters", WAIT).unwrap();
        app.press_key("up").unwrap();
        app.wait_for("label:Meters").unwrap();
        // All around it, without a press of what is under
        for _ in 0..60 {
            app.press_key("tab").unwrap();
        }
        app.press_key("escape").unwrap();
        app.wait_for_gone("role:dialog[Settings]", WAIT).unwrap();
        app.wait_for("label:Play").unwrap();
    }

    #[test]
    fn the_keyboard_goes_through_a_menu_and_leaves_the_playback() {
        let mut app = open();
        app.press("label:Timeline settings").unwrap();
        app.wait_for("role:menuitem[Graph]").unwrap();
        // To the state, into its menu, back, then to the graph's
        for key in ["down", "right"] {
            app.press_key(key).unwrap();
        }
        app.wait_for("role:menuitemcheckbox[Motors]").unwrap();
        app.press_key("left").unwrap();
        app.wait_for_gone("id:more", WAIT).unwrap();
        for key in ["down", "right"] {
            app.press_key(key).unwrap();
        }
        app.wait_for("id:more >> label:Speed").unwrap();
        for key in ["escape", "escape"] {
            app.press_key(key).unwrap();
        }
        app.wait_for_gone("role:menuitem[Graph]", WAIT).unwrap();
        // The arrows would have moved the playhead
        app.wait_for("text:0:00").unwrap();
    }

    #[test]
    fn the_display_of_the_map_is_set_in_its_panel_and_kept() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt"]);
        app.wait_for("id:map").unwrap();
        app.press("label:Display").unwrap();
        app.wait_for("id:display >> 6 shown").unwrap();
        // The panel stays open while it is set
        app.press("id:display >> label:Map").unwrap();
        app.press("id:display >> label:Status").unwrap();
        // Each menu opens beside it, in place of the one before
        app.press("id:display >> label:Light").unwrap();
        app.press("id:more >> label:Dusk").unwrap();
        app.press("id:display >> label:Color").unwrap();
        app.wait_for_gone("id:more >> label:Dusk", WAIT).unwrap();
        app.press("id:more >> label:Height").unwrap();
        app.press("id:display >> label:Figures").unwrap();
        app.press("id:more >> label:Height").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:more", WAIT).unwrap();
        app.wait_for("id:display >> text:Dusk").unwrap();
        app.wait_for("id:display >> text:Height").unwrap();
        app.wait_for("id:display >> 5 shown").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:display", WAIT).unwrap();
        drop(app);

        let mut app = start(Some(data.path()));
        app.wait_for("1 flight").unwrap();
        open_row(&mut app, "v11_spark");
        app.wait_for("id:map").unwrap();
        app.press("label:Display").unwrap();
        app.wait_for("id:display >> text:Height").unwrap();
        app.wait_for("id:display >> 5 shown").unwrap();
    }

    #[test]
    fn space_plays_and_pauses_whatever_was_clicked_before() {
        let mut app = open();
        app.wait_for("label:Play").unwrap();
        for (clicked, then) in [
            ("label:Toggle 3D", "label:Pause"),
            ("label:Piloting", "label:Play"),
            ("label:Play", "label:Play"),
        ] {
            app.press(clicked).unwrap();
            app.press_key("space").unwrap();
            app.wait_for(then).unwrap();
        }
        // In a field it is typed
        app.type_text("id:search", "a b").unwrap();
        app.press_key("space").unwrap();
        app.wait_for("label:Play").unwrap();
    }

    #[test]
    fn space_plays_and_pauses_whatever_the_keyboard_is_on() {
        let mut app = open();
        app.wait_for("label:Play").unwrap();
        let playing = |app: &Headless| app.screen().count("label:Pause").unwrap();
        // From one to the next: only the field of the search takes it
        let mut typed = 0;
        for _ in 0..5 {
            app.press_key("tab").unwrap();
            let before = playing(&app);
            app.press_key("space").unwrap();
            typed += usize::from(playing(&app) == before);
        }
        assert!(typed <= 1, "{typed}");
        // None of what it was on was pressed
        app.wait_for("id:map").unwrap();
        assert_eq!(app.screen().count("role:dialog"), Ok(0));
        // In a dialog it presses what it is on
        app.press_key("mod+,").unwrap();
        app.wait_for("role:tab[General]").unwrap();
        app.press_key("tab").unwrap();
        let before = playing(&app);
        app.press_key("space").unwrap();
        assert_eq!(playing(&app), before);
    }

    #[test]
    fn the_map_still_draws_once_its_camera_changed_on_the_way() {
        let mut app = open();
        app.wait_for("label:Toggle 3D >> 2D").unwrap();
        app.press("label:Display").unwrap();
        for camera in ["Follow", "Free", "Follow", "Free"] {
            app.press(&format!("id:display >> label:{camera}")).unwrap();
        }
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:display", WAIT).unwrap();
        // Its button says what a frame of the map told
        app.press("label:Toggle 3D").unwrap();
        app.wait_for("label:Toggle 3D >> 3D").unwrap();
        // The view comes out of the aircraft's place tilted
        app.press("label:Display").unwrap();
        for camera in ["FPV", "Pilot", "FPV", "Free"] {
            app.press(&format!("id:display >> label:{camera}")).unwrap();
        }
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:display", WAIT).unwrap();
        app.wait_for("label:Toggle 3D >> 2D").unwrap();
        app.press("label:Toggle 3D").unwrap();
        app.wait_for("label:Toggle 3D >> 3D").unwrap();
    }

    #[test]
    fn the_map_of_each_view_has_a_display_and_a_camera_of_its_own() {
        let mut app = open();
        // The whole flight is in 3D, the others in 2D until told otherwise
        app.wait_for("label:Toggle 3D >> 2D").unwrap();
        app.press("label:Display").unwrap();
        app.wait_for("id:display >> text:Speed").unwrap();
        app.press("id:display >> label:Figures").unwrap();
        app.press("id:more >> label:Height").unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:more", WAIT).unwrap();
        app.wait_for("id:display >> 5 shown").unwrap();
        app.press_key("escape").unwrap();

        app.press("label:Path").unwrap();
        app.wait_for("label:Toggle 3D >> 3D").unwrap();
        app.press("label:Display").unwrap();
        app.wait_for("id:display >> text:Height").unwrap();
        app.wait_for("id:display >> 6 shown").unwrap();
        app.press_key("escape").unwrap();
        app.press("label:Sensors").unwrap();
        app.press("label:Toggle 3D").unwrap();
        app.wait_for("label:Toggle 3D >> 2D").unwrap();
        app.press("label:Path").unwrap();
        app.wait_for("label:Toggle 3D >> 3D").unwrap();

        app.press("label:Flight").unwrap();
        app.wait_for("label:Toggle 3D >> 2D").unwrap();
        app.press("label:Display").unwrap();
        app.wait_for("id:display >> 5 shown").unwrap();
    }

    #[test]
    fn tags_are_typed_one_after_the_other() {
        let mut app = start(None);
        add(&mut app, &["v11_spark.txt"]);
        app.wait_for("id:list >> label:v11_spark").unwrap();
        card(&mut app);
        app.press("label:Add tag").unwrap();
        app.wait_for("id:tag").unwrap();
        // The field keeps the keyboard
        for (typed, tag) in [("sea", "sea"), ("wind", "wind"), ("SEA", "sea")] {
            app.type_text("label:Find or create a tag", typed).unwrap();
            app.press_key("enter").unwrap();
            app.wait_for(&format!("label:Remove {tag}")).unwrap();
        }
        // One there is found by a part of its name, under the one to create
        app.type_text("label:Find or create a tag", "win").unwrap();
        app.wait_for("Create win").unwrap();
        app.press_key("down").unwrap();
        app.press_key("enter").unwrap();
        app.wait_for_gone("label:Remove wind", WAIT).unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:tag", WAIT).unwrap();
        app.wait_for("label:Remove sea").unwrap();
    }

    #[test]
    fn a_flight_is_exported_from_its_tab_and_from_the_list() {
        let (data, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v14_mini4pro.txt"]);
        app.wait_for("Needs a DJI key").unwrap();
        open_row(&mut app, "v11_spark");
        app.wait_for("id:tab").unwrap();
        app.right_click("id:tab").unwrap();
        app.press("label:Export").unwrap();
        let saved = out.path().join("saved.geojson");
        app.on_save_dialog(Some(saved.clone())).unwrap();
        app.press("label:GeoJSON").unwrap();
        app.wait_for("id:notice >> text:saved.geojson").unwrap();
        let track = std::fs::read_to_string(&saved).unwrap();
        assert!(track.contains("LineString"), "{track}");
        // Hidden on the screen, left out of the files
        assert!(!track.contains("0C0A"));

        // An encrypted one has only its log
        app.long_press("id:list >> label:v14_mini4pro").unwrap();
        app.press("label:Export").unwrap();
        app.wait_for("Export v14_mini4pro").unwrap();
        app.wait_for_gone("label:GPX", WAIT).unwrap();
        let log = out.path().join("log.txt");
        app.on_save_dialog(Some(log.clone())).unwrap();
        app.press("label:Original log").unwrap();
        app.wait_for("id:notice >> text:log.txt").unwrap();
        let original = std::fs::read(fixture("v14_mini4pro.txt")).unwrap();
        assert_eq!(std::fs::read(log).unwrap(), original);
    }

    #[test]
    fn the_columns_of_the_table_are_exported() {
        let (data, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut app = start(Some(data.path()));
        add(&mut app, &["v11_spark.txt"]);
        card(&mut app);
        app.press("Data").unwrap();
        let saved = out.path().join("table.csv");
        app.on_save_dialog(Some(saved.clone())).unwrap();
        app.press("label:Export these columns as CSV").unwrap();
        app.wait_for("id:notice >> text:table.csv").unwrap();
        let table = std::fs::read_to_string(saved).unwrap();
        let names = table.lines().next().unwrap();
        assert!(names.starts_with("time_s,date_time,"), "{names}");
        // Those shown alone
        assert!(
            names.contains("height") && !names.contains("latitude"),
            "{names}"
        );
    }

    #[test]
    fn the_images_follow_each_other_and_are_saved() {
        let (data, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut app = start(Some(data.path()));
        add(&mut app, &["v8_mavicpro_2017.txt"]);
        card(&mut app);
        app.wait_for("label:Image").unwrap();
        app.press("id:snapshots >> label:Image >> label:Enlarge >> nth=0")
            .unwrap();
        app.wait_for("1 of 4").unwrap();
        app.press("label:Next image").unwrap();
        app.wait_for("2 of 4").unwrap();
        app.press_key("left").unwrap();
        app.wait_for("1 of 4").unwrap();
        // None is before it
        app.press_key("left").unwrap();
        app.wait_for("1 of 4").unwrap();
        let saved = out.path().join("first.jpg");
        app.on_save_dialog(Some(saved.clone())).unwrap();
        app.press("label:Save image").unwrap();
        app.wait_for("id:notice >> text:first.jpg").unwrap();
        assert!(std::fs::read(saved).unwrap().starts_with(&[0xFF, 0xD8]));
    }

    #[test]
    fn all_the_flights_listed_are_exported_to_a_folder() {
        let (data, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(out.path().join("v11_spark.gpx"), "mine").unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        let logs = ["v11_spark.txt", "v11_mavic2.txt", "v14_mini4pro.txt"];
        add(&mut app, &logs);
        app.wait_for("1 of 3 files failed").unwrap();
        listed(&mut app, &["v11_spark", "v11_mavic2", "v14_mini4pro"]);
        // From the first to the last
        app.press("id:list >> label:v14_mini4pro").unwrap();
        app.hold_keys("shift", true).unwrap();
        app.press("id:list >> label:v11_spark").unwrap();
        app.hold_keys("shift", false).unwrap();
        app.right_click("id:list >> label:v11_mavic2").unwrap();
        app.press("label:Export").unwrap();
        app.wait_for("Export 3 flights").unwrap();
        app.on_open_dialog(vec![out.path().to_owned()]).unwrap();
        app.press("label:GPX").unwrap();
        app.wait_for("1 failed").unwrap();
        let read = |name: &str| std::fs::read_to_string(out.path().join(name)).unwrap();
        // What was there stays
        assert_eq!(read("v11_spark.gpx"), "mine");
        assert!(read("v11_spark 2.gpx").contains("<trkpt"));
        assert!(read("v11_mavic2.gpx").contains("<gpx"));
    }

    #[test]
    fn the_height_above_the_ground_is_in_the_table_and_on_the_screen() {
        let (data, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        // Whether its tab is open or not
        app.long_press("id:list >> label:v11_spark").unwrap();
        app.press("label:Export").unwrap();
        let saved = out.path().join("spark.csv");
        app.on_save_dialog(Some(saved.clone())).unwrap();
        app.press("label:CSV").unwrap();
        app.wait_for("id:notice >> text:spark.csv").unwrap();
        let table = std::fs::read_to_string(saved).unwrap();
        let names = table.lines().next().unwrap();
        assert!(names.contains("height_above_ground_m,"), "{names}");
        open_row(&mut app, "v11_spark");
        app.wait_for("Flight states").unwrap();
        app.press("Path").unwrap();
        app.wait_for("label:AGL").unwrap();
    }

    /// Another library, made from the menu
    fn new_library(app: &mut Headless, name: &str) {
        app.press("label:Library").unwrap();
        app.press("label:New library").unwrap();
        app.type_text("id:new-library", name).unwrap();
        app.press("label:Create").unwrap();
        app.wait_for("Replay a flight").unwrap();
    }

    /// The page of a library, out of the list of them
    fn library_page(app: &mut Headless, name: &str) {
        settings_of(app, "Libraries");
        let page = format!("role:dialog >> label:{name}");
        app.wait_for(&page).unwrap();
        app.press(&page).unwrap();
    }

    fn settings_of(app: &mut Headless, name: &str) {
        // Each comes a little after the press before, on a slow computer
        let page = format!("label:{name}");
        insist(app, "label:Settings", |app| {
            app.press("label:Library").unwrap();
        });
        insist(app, &page, |app| {
            // Gone if the press before was only slow
            let _ = app.press("label:Settings");
        });
        app.press(&page).unwrap();
    }

    #[test]
    fn each_library_has_its_flights_and_the_last_one_shown_comes_back() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt"]);
        app.wait_for("Flight states").unwrap();
        new_library(&mut app, "Work");
        assert!(data.path().join("libraries/Work/library.db").exists());
        app.wait_for_gone("id:list >> label:v11_spark", WAIT)
            .unwrap();
        add(&mut app, &["v11_mavic2.txt"]);
        app.wait_for("id:list >> label:v11_mavic2").unwrap();
        // The flight of the first one is still in its tab, and may be exported there
        app.press("text:v11_spark").unwrap();
        app.wait_for("Flight states").unwrap();
        drop(app);

        let mut app = start(Some(data.path()));
        app.wait_for("id:list >> label:v11_mavic2").unwrap();
        app.press("label:Library").unwrap();
        app.press("label:My flights").unwrap();
        app.wait_for("id:list >> label:v11_spark").unwrap();
        app.wait_for_gone("id:list >> label:v11_mavic2", WAIT)
            .unwrap();
    }

    #[test]
    fn a_date_is_written_where_the_log_tells_none() {
        let data = tempfile::tempdir().unwrap();
        let log = std::fs::read(fixture("v8_phantom3.txt")).unwrap();
        let mut flight = open_log(log, Default::default()).unwrap();
        flight.start = None;
        let undated = data.path().join("undated.refly");
        std::fs::write(&undated, flight.export(Format::Refly).unwrap()).unwrap();
        let mut app = start(Some(&data.path().join("app")));
        app.wait_for("Replay a flight").unwrap();
        let others = ["v11_spark.txt", "v14_mini4pro.txt"].map(fixture);
        app.on_open_dialog([vec![undated], others.to_vec()].concat())
            .unwrap();
        app.press("label:Add flights").unwrap();
        app.press("label:Add files").unwrap();
        app.wait_for("1 of 3 files failed").unwrap();
        app.wait_for("text:No date").unwrap();

        // In the details, by hand
        let name = "Humacao, PR";
        open_row(&mut app, name);
        card(&mut app);
        app.press("label:Set the date").unwrap();
        app.type_text("id:date", "yesterday").unwrap();
        app.press("label:Save").unwrap();
        app.wait_for("text:Enter a past date, such as 2024-04-13 16:03 or 2024-04-13")
            .unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone("id:dating", WAIT).unwrap();
        app.press("label:Set the date").unwrap();
        app.type_text("id:date", "2019-06-05 16:03").unwrap();
        app.press("label:Save").unwrap();
        app.wait_for_gone("id:dating", WAIT).unwrap();
        app.wait_for("text:June 2019").unwrap();
        app.wait_for("id:info >> 2019-06-05 16:03").unwrap();

        // By the menu, with another day: the time stays
        app.right_click(&format!("id:list >> label:{name}"))
            .unwrap();
        app.press("label:Date").unwrap();
        app.press("label:Before").unwrap();
        app.press("label:2019-05-07").unwrap();
        app.press("label:Save").unwrap();
        app.wait_for("id:info >> 2019-05-07 16:03").unwrap();
        app.press("label:Set the date").unwrap();
        app.press("label:Remove").unwrap();
        app.wait_for("id:info >> Add date").unwrap();

        // The log of one tells it, and the other may once it has its key
        for name in ["v11_spark", "v14_mini4pro"] {
            insist(&mut app, "label:Note", |app| {
                app.right_click(&format!("id:list >> label:{name}"))
                    .unwrap();
            });
            app.wait_for_gone("label:Date", WAIT).unwrap();
            app.press_key("escape").unwrap();
            app.wait_for_gone("label:Note", WAIT).unwrap();
        }
    }

    #[test]
    fn a_note_goes_to_the_library_of_its_flight() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        app.wait_for("id:list >> label:v11_mavic2").unwrap();
        open_row(&mut app, "v11_spark");
        card(&mut app);
        app.press("label:Edit note").unwrap();
        app.type_text("id:note", "Windy").unwrap();
        // Before it is kept, the same flight is in another library
        new_library(&mut app, "Work");
        add(&mut app, &["v11_spark.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights").unwrap();
        app.wait_for("id:list >> label:v11_mavic2").unwrap();
        open_row(&mut app, "v11_spark");
        card(&mut app);
        std::thread::sleep(Duration::from_millis(1500));
        app.wait_for_gone("Windy", WAIT).unwrap();
        app.press("label:Library").unwrap();
        app.press("label:My flights").unwrap();
        app.wait_for("id:list >> label:v11_spark").unwrap();
        open_row(&mut app, "v11_spark");
        card(&mut app);
        app.wait_for("Windy").unwrap();
    }

    #[test]
    fn a_folder_is_opened_or_its_logs_are_added() {
        let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let logs = folder.path().join("Logs");
        std::fs::create_dir_all(logs.join("2019")).unwrap();
        std::fs::copy(fixture("v11_spark.txt"), logs.join("2019/a.txt")).unwrap();
        std::fs::write(logs.join("photo.jpg"), "").unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        app.on_open_dialog(vec![logs.clone()]).unwrap();
        app.press("label:Library").unwrap();
        app.press("label:Open library").unwrap();
        app.wait_for("No library found in Logs").unwrap();
        app.press("label:Add 1 log to My flights").unwrap();
        app.wait_for("Flight states").unwrap();
        // One is made there, then found again
        app.press("label:Library").unwrap();
        app.press("label:Open library").unwrap();
        app.wait_for("label:Create a library in this folder")
            .unwrap();
        app.press("label:Create a library in this folder").unwrap();
        app.type_text("id:new-library", "Club").unwrap();
        app.press("label:Create").unwrap();
        app.wait_for("Replay a flight").unwrap();
        library_page(&mut app, "Club");
        app.press("label:Unlink").unwrap();
        app.press("label:Unlink").unwrap();
        app.press("label:Close settings").unwrap();
        app.wait_for("Library unlinked").unwrap();
        app.wait_for("id:list >> label:a").unwrap();
        app.on_open_dialog(vec![logs.join("Club")]).unwrap();
        app.press("label:Library").unwrap();
        app.press("label:Open library").unwrap();
        app.wait_for("Replay a flight").unwrap();
        app.wait_for("text:Club").unwrap();
    }

    #[test]
    fn an_unlinked_library_comes_back_and_a_deleted_one_does_not() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        library_page(&mut app, "My flights");
        app.wait_for("You can't remove your only library").unwrap();
        app.press("label:Close settings").unwrap();
        new_library(&mut app, "Work");
        add(&mut app, &["v11_spark.txt"]);
        app.wait_for("Flight states").unwrap();
        library_page(&mut app, "Work");
        app.press("label:Unlink").unwrap();
        app.press("label:Unlink").unwrap();
        // Back to those left
        app.press("role:dialog >> label:My flights").unwrap();
        app.wait_for("You can't remove your only library").unwrap();
        app.press("label:Close settings").unwrap();
        // Its flight closed with it
        app.wait_for("Replay a flight").unwrap();
        app.press("label:Undo").unwrap();
        app.wait_for("id:list >> label:v11_spark").unwrap();
        open_row(&mut app, "v11_spark");
        app.wait_for("Flight states").unwrap();
        let folder = data.path().join("libraries/Work");
        assert!(folder.exists());
        library_page(&mut app, "Work");
        app.press("label:Delete").unwrap();
        app.wait_for(
            "1 flight and the original log will be permanently deleted. This can't be undone.",
        )
        .unwrap();
        app.press("label:Delete permanently").unwrap();
        app.wait_for("Library deleted").unwrap();
        assert!(!folder.exists());
        app.wait_for("Replay a flight").unwrap();
    }

    #[test]
    fn a_library_whose_disk_is_away_opens_when_it_is_back() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        new_library(&mut app, "Work");
        add(&mut app, &["v11_spark.txt"]);
        app.wait_for("Flight states").unwrap();
        drop(app);
        let folder = data.path().join("libraries/Work");
        let away = data.path().join("Away");
        std::fs::rename(&folder, &away).unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Couldn't find Work").unwrap();
        // Nothing is made in its place
        assert!(!folder.exists());
        std::fs::rename(&away, &folder).unwrap();
        app.wait_for("id:list >> label:v11_spark").unwrap();
        drop(app);
        // Moved for good
        std::fs::rename(&folder, &away).unwrap();
        let mut app = start(Some(data.path()));
        app.on_open_dialog(vec![away]).unwrap();
        app.wait_for("Couldn't find Work").unwrap();
        app.press("label:Locate folder").unwrap();
        app.wait_for("id:list >> label:v11_spark").unwrap();
    }

    #[test]
    fn a_library_is_checked_copied_and_moved() {
        let (data, disk) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt"]);
        app.wait_for("Flight states").unwrap();
        library_page(&mut app, "My flights");
        app.press("label:Check").unwrap();
        app.wait_for("No problems found.").unwrap();
        app.on_open_dialog(vec![disk.path().to_owned()]).unwrap();
        app.press("label:Save a copy").unwrap();
        let copy = disk.path().join("My flights");
        app.wait_for("Library copied").unwrap();
        assert!(copy.join("library.db").exists());

        app.press("label:Move").unwrap();
        // The name is taken by the copy
        let there = disk.path().join("My flights 2");
        app.wait_for("Library moved").unwrap();
        assert!(there.join("library.db").exists());
        assert!(!data.path().join("libraries/My flights").exists());
        app.wait_for("id:list >> label:v11_spark").unwrap();
        // Its tab is still that of the flight listed
        open_row(&mut app, "v11_spark");
        app.wait_for("Flight states").unwrap();
        app.wait_for_gone("text:v11_spark >> nth=3", WAIT).unwrap();
        drop(app);
        let mut app = start(Some(data.path()));
        app.wait_for("id:list >> label:v11_spark").unwrap();
    }

    #[test]
    fn a_copy_stopped_leaves_nothing() {
        let (data, disk) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        // Enough of them for the copy to be stopped before its end
        let logs = data.path().join("libraries/My flights/logs");
        std::fs::create_dir_all(&logs).unwrap();
        for number in 0..3000 {
            std::fs::write(logs.join(format!("{number}.txt")), "log").unwrap();
        }
        library_page(&mut app, "My flights");
        app.wait_for("label:Save a copy").unwrap();
        app.on_open_dialog(vec![disk.path().to_owned()]).unwrap();
        app.press("label:Save a copy").unwrap();
        app.wait_for("label:Stop").unwrap();
        app.press("label:Stop").unwrap();
        app.wait_for("The partial copy was deleted").unwrap();
        assert!(!disk.path().join("My flights").exists());
        app.wait_for("label:Save a copy").unwrap();
    }

    #[test]
    fn a_log_that_is_missing_is_told_and_comes_back() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        let logs = data.path().join("libraries/My flights/logs");
        let mut found = vec![logs.clone()];
        while let Some(path) = found.pop() {
            if path.is_dir() {
                found.extend(
                    std::fs::read_dir(path)
                        .unwrap()
                        .map(|at| at.unwrap().path()),
                );
            } else if path.to_string_lossy().contains("spark") {
                std::fs::remove_file(path).unwrap();
            }
        }
        std::fs::copy(fixture("v8.txt"), logs.join("found.txt")).unwrap();
        library_page(&mut app, "My flights");
        app.press("label:Check").unwrap();
        app.wait_for("1 file is missing").unwrap();
        app.wait_for("1 file in the folder isn't in the library.")
            .unwrap();
        app.press("label:Add").unwrap();
        app.wait_for("1 flight added").unwrap();
        app.press("label:Close settings").unwrap();
        add(&mut app, &["v11_spark.txt"]);
        library_page(&mut app, "My flights");
        app.press("label:Check").unwrap();
        app.wait_for("No problems found.").unwrap();
    }

    #[test]
    fn a_damaged_library_is_repaired_from_its_logs() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("Replay a flight").unwrap();
        add(&mut app, &["v11_spark.txt", "v11_mavic2.txt"]);
        app.wait_for("2 flights added").unwrap();
        drop(app);
        let folder = data.path().join("libraries/My flights");
        std::fs::write(folder.join("library.db"), "no database").unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("The database of My flights is damaged")
            .unwrap();
        app.press("label:Repair library").unwrap();
        app.wait_for("id:list >> label:v11_spark").unwrap();
        app.wait_for("id:list >> label:v11_mavic2").unwrap();
        let kept = std::fs::read_dir(&folder).unwrap();
        let mut names = kept.map(|at| at.unwrap().file_name().into_string().unwrap());
        assert!(names.any(|name| name.starts_with("library-damaged-")));
    }

    #[test]
    fn an_example_is_exported_too() {
        let out = tempfile::tempdir().unwrap();
        let mut app = open();
        app.right_click("id:tab").unwrap();
        app.press("label:Export").unwrap();
        let saved = out.path().join("example.refly");
        app.on_save_dialog(Some(saved.clone())).unwrap();
        app.press("label:Refly").unwrap();
        app.wait_for("id:notice >> text:example.refly").unwrap();
        dronerefly_format::read(&std::fs::read(saved).unwrap()).unwrap();
    }

    #[test]
    fn a_change_made_without_its_backup_is_told() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        add(&mut app, &["v11_spark.txt"]);
        card(&mut app);
        // In the way of the folder of the backups, which the next change makes
        let folder = data.path().join("libraries/My flights");
        std::fs::write(folder.join("backups"), "").unwrap();
        add(&mut app, &["v11_mavic2.txt"]);
        app.wait_for("Couldn't back up the library").unwrap();
    }

    #[test]
    fn a_library_is_renamed_in_its_settings() {
        let data = tempfile::tempdir().unwrap();
        let mut app = start(Some(data.path()));
        app.wait_for("My flights").unwrap();
        library_page(&mut app, "My flights");
        app.wait_for("id:library-name").unwrap();
        app.type_text("id:library-name", " too").unwrap();
        app.press("label:Back to libraries").unwrap();
        app.wait_for("role:dialog >> label:My flights too").unwrap();
        app.press("label:Close settings").unwrap();
        app.wait_for("text:My flights too").unwrap();
    }

    pub fn fixture(name: &str) -> PathBuf {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");
        Path::new(folder).join(name)
    }
}
