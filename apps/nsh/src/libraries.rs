//! The libraries of this computer: the list of them, the one shown, and those made, opened, taken
//! off the list or erased.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use dronerefly_library_local::{has_database, is_library};
use nsh_core::element::{blocking, input};
use nsh_core::prelude::*;
use nsh_core::storage::Storage;
use serde::{Deserialize, Serialize};

use crate::app::Tabs;
use crate::export::safe_name;
use crate::held::{delete, told};
use crate::icons::{self, icon};
use crate::list::count;
use crate::look::{self, Clicked, FONT, INK, RADIUS, small};
use crate::menu::{Row, button};
use crate::notices::{More, Says};
use crate::opening::{self, LogFile};
use crate::shelf::{Shelf, State, Wanted};
use crate::sounds::Tone;

const NAME: &str = "libraries";
/// The library made at the first start
const FIRST: &str = "My flights";
/// How often a library that isn't shown any more is looked at, to be closed
const UNUSED: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// As it was called when it was last open
    pub name: String,
    pub path: PathBuf,
    /// Where it was being moved when the app stopped: it is whole in one or the other
    #[serde(default)]
    moving_to: Option<PathBuf>,
}

impl Place {
    fn new(name: String, path: PathBuf) -> Place {
        Place {
            name,
            path,
            moving_to: None,
        }
    }

    /// Where it is, if the app stopped while it moved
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
    current: PathBuf,
}

#[derive(Clone, Copy)]
pub struct Libraries {
    pub places: Signal<Vec<Place>>,
    /// The folder of the one shown
    pub current: Signal<PathBuf>,
}

impl Libraries {
    pub fn new() -> Libraries {
        let read = |json: String| serde_json::from_str::<Kept>(&json).ok();
        let mut kept = Storage::get_item(NAME).and_then(read).unwrap_or_default();
        for place in &mut kept.places {
            let shown = kept.current == place.path;
            place.settle();
            if shown {
                kept.current.clone_from(&place.path);
            }
        }
        Libraries {
            places: signal(kept.places),
            current: signal(kept.current),
        }
    }

    pub fn place(&self, path: &Path) -> Option<Place> {
        let place = |places: &Vec<Place>| places.iter().find(|place| place.path == path).cloned();
        self.places.with_untracked(place)
    }

    /// Keeps where a library goes, until it is there
    pub fn set_moving(&self, path: &Path, to: Option<PathBuf>) {
        self.places.update(|places| {
            if let Some(place) = places.iter_mut().find(|place| place.path == path) {
                place.moving_to = to;
            }
        });
    }

    /// A library is in another folder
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

    pub fn has(&self, path: &Path) -> bool {
        self.place(path).is_some()
    }

    /// The last one stays: there is always one to add flights to
    pub fn can_remove(&self) -> bool {
        self.places.with(|places| places.len() > 1)
    }
}

/// The folder where the app keeps the libraries it makes
fn own_folder() -> Option<PathBuf> {
    Some(data_dir()?.join("libraries"))
}

/// Opens the library shown last. Without a folder for the app, flights last as long as it does.
pub fn start(tabs: &Rc<Tabs>) {
    let Some(own) = own_folder() else {
        return tabs.shelf.open_in_memory();
    };
    let Libraries { places, current } = tabs.libraries;
    if places.with_untracked(Vec::is_empty) {
        // None at the first start, or when the list was lost: those made here are still there
        places.set(found_in(&own));
    }
    if places.with_untracked(Vec::is_empty) {
        places.set(vec![Place::new(FIRST.to_owned(), own.join(FIRST))]);
    }
    if !tabs.libraries.has(&current.get_untracked()) {
        current.set(places.with_untracked(|places| places[0].path.clone()));
    }
    keep(tabs);
    let first = current.get_untracked();
    show(tabs, first == own.join(FIRST) && !first.exists(), false);
}

/// Keeps the list from now on, each library under the name it has now
fn keep(tabs: &Tabs) {
    let Libraries { places, current } = tabs.libraries;
    let (name, state) = (tabs.shelf.name, tabs.shelf.state);
    effect(move || {
        let mut kept = Kept {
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
}

fn rename_in(places: &mut [Place], path: &Path, name: String) {
    if let Some(place) = places.iter_mut().find(|place| place.path == path) {
        place.name = name;
    }
}

/// The libraries in a folder
fn found_in(folder: &Path) -> Vec<Place> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    paths.retain(|path| is_library(path));
    paths.sort();
    let place = |path: PathBuf| Place::new(name_of(&path), path);
    paths.into_iter().map(place).collect()
}

fn name_of(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Opens the current library
fn show(tabs: &Rc<Tabs>, create: bool, take: bool) {
    let path = tabs.libraries.current.get_untracked();
    let Some(Place { name, path, .. }) = tabs.libraries.place(&path) else {
        return;
    };
    // It opens at the end of what is done to it
    if tabs.upkeep.holds(&path) {
        tabs.shelf.leave();
        return tabs.shelf.name.set(name);
    }
    tabs.shelf.open(Wanted {
        root: path,
        name,
        create,
        take,
    });
}

/// Tries again to open the current library, `take` though another computer has it
pub fn again(tabs: &Rc<Tabs>, take: bool) {
    show(tabs, false, take);
}

/// Opens a library that was worked on, if it is still the current one
pub fn reopen(tabs: &Rc<Tabs>, path: &Path) {
    if tabs.libraries.current.get_untracked() == path {
        again(tabs, false);
    }
}

/// Shows another library. The flights open stay in their tabs.
pub fn switch(tabs: &Rc<Tabs>, path: &Path) {
    go_to(tabs, path, false);
}

fn go_to(tabs: &Rc<Tabs>, path: &Path, create: bool) {
    let Libraries { places, current } = tabs.libraries;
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
    close_unused(tabs);
}

/// Closes the libraries that neither the list nor a tab shows: another computer may want them, or
/// their disk be taken out
pub fn close_unused(tabs: &Rc<Tabs>) {
    let of = tabs.clone();
    tabs.shelf.spawn(async move {
        loop {
            // For what was typed to be kept first
            timer(UNUSED).await;
            let busy = of.exporting.is_busy() || of.opening.is_busy() || of.upkeep.is_busy();
            if of.shelf.is_quiet() && !busy {
                break;
            }
        }
        of.shelf.close_unused(|held| {
            let open = of.open.get_untracked();
            open.iter().any(|tab| tab.entry.home.as_ref() == Some(held))
        });
    });
}

fn add(tabs: &Rc<Tabs>, place: Place, create: bool) {
    let path = place.path.clone();
    tabs.libraries.places.update(|places| places.push(place));
    go_to(tabs, &path, create);
}

/// Asks for the name and the folder of a new library
pub fn ask_new(tabs: &Rc<Tabs>, inside: Option<PathBuf>) {
    let Some(inside) = inside.or_else(own_folder) else {
        return tabs
            .opening
            .fail("This computer has no folder for the app.");
    };
    let (tabs, dialogs) = (tabs.clone(), tabs.dialogs);
    dialogs.show("New library", 460.0, move || {
        let (typed, folder) = (signal(String::new()), signal(inside.clone()));
        let path = computed(move || folder.get().join(safe_name(&typed.get(), "Library")));
        let taken =
            computed(move || !typed.with(|name| name.trim().is_empty()) && path.get().exists());
        let of = tabs.clone();
        let make = Rc::new(move || {
            let name = typed.get_untracked().trim().to_owned();
            if name.is_empty() || taken.get_untracked() {
                return;
            }
            let path = path.get_untracked();
            dialogs.close();
            add(&of, Place::new(name, path), true);
        });
        let entered = make.clone();
        let field = input()
            .value(move || typed.get())
            .on_change(move |text: &str| typed.set(text.to_owned()))
            .on_submit(move |_: &str| entered())
            .auto_focus(true)
            .placeholder("Work flights")
            .test_id("new-library")
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(RADIUS))
            .bg(look::SUNKEN)
            .font_family(FONT)
            .text_size(px(13.0))
            .text_color(INK);
        let shown = move || match typed.with(|name| name.trim().is_empty()) {
            true => SharedString::from(folder.get().display().to_string()),
            false => SharedString::from(path.get().display().to_string()),
        };
        let change = move || {
            drop(spawn(async move {
                let dialog = file_dialog().title("Where to make the library");
                if let Ok(Some(chosen)) = dialog.button_label("Choose").open_folder().await {
                    folder.set(chosen);
                }
            }));
        };
        view()
            .px(px(20.0))
            .pb(px(18.0))
            .gap(px(12.0))
            .child(field)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(small(shown).flex_1().min_w(px(0.0)).number_of_lines(2u32))
                    .child(button("Change", false, change)),
            )
            .child(when(taken, || {
                small("There is already a folder of that name there.").text_color(look::ERROR)
            }))
            .child(
                view()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.0))
                    .child(button("Cancel", false, move || dialogs.close()))
                    .child(button("Create", true, move || make()).style_when(
                        move || taken.get() || typed.with(|name| name.trim().is_empty()),
                        |s| s.opacity(0.45),
                    )),
            )
    });
}

/// Asks for the folder of a library, and shows it
pub fn ask_folder(tabs: &Rc<Tabs>) {
    pick_folder(tabs, "Open the folder of a library", |tabs, folder| {
        if tabs.libraries.has(&folder) {
            return switch(tabs, &folder);
        }
        match is_library(&folder) {
            true => {
                add(tabs, Place::new(name_of(&folder), folder), false);
            }
            false => ask_what(tabs, folder),
        }
    });
}

/// Asks where the current library went, when its folder isn't there
pub fn locate(tabs: &Rc<Tabs>) {
    pick_folder(tabs, "Where the library is now", |tabs, folder| {
        if tabs.libraries.has(&folder) {
            return switch(tabs, &folder);
        }
        if !is_library(&folder) {
            let says = format!("There is no library in {}.", name_of(&folder));
            return tabs.opening.fail(says);
        }
        let before = tabs.libraries.current.get_untracked();
        tabs.libraries.moved(&before, &folder);
        again(tabs, false);
    });
}

pub fn pick_folder(tabs: &Rc<Tabs>, title: &'static str, then: fn(&Rc<Tabs>, PathBuf)) {
    let of = tabs.clone();
    tabs.shelf.spawn(async move {
        let dialog = file_dialog().title(title).button_label("Open");
        match dialog.open_folder().await {
            Ok(Some(folder)) => then(&of, folder),
            Ok(None) => {}
            Err(why) => of.opening.fail(why),
        }
    });
}

/// A folder without a library is no error: its logs can be added, or a library made there
fn ask_what(tabs: &Rc<Tabs>, folder: PathBuf) {
    let of = tabs.clone();
    tabs.shelf.spawn(async move {
        let inside = folder.clone();
        let logs = blocking(move || logs_in(inside)).await.unwrap_or_default();
        let (tabs, dialogs) = (of.clone(), of.dialogs);
        let title = format!("There is no library in {}", name_of(&folder));
        dialogs.show(title, 440.0, move || {
            let choice = |path: &'static str, name: String, act: Rc<dyn Fn()>| {
                view()
                    .flex_row()
                    .items_center()
                    .min_h(px(40.0))
                    .px(px(12.0))
                    .gap(px(10.0))
                    .rounded(px(RADIUS))
                    .hover(|s| s.bg(look::hover()))
                    .label(name.clone())
                    .on_click(move || {
                        dialogs.close();
                        act();
                    })
                    .child(icon(path).size(px(16.0)).text_color(look::ink_2()))
                    .child(text(name).flex_1().number_of_lines(1u32))
            };
            let mut choices = Vec::new();
            if !logs.is_empty() && tabs.shelf.state.get_untracked() == State::Open {
                let (into, logs) = (tabs.clone(), logs.clone());
                let name = tabs.shelf.name.get_untracked();
                let logs_said = match logs.len() {
                    1 => "its log".to_owned(),
                    many => format!("its {many} logs"),
                };
                choices.push(choice(
                    icons::PLUS,
                    format!("Add {logs_said} to {name}"),
                    Rc::new(move || {
                        let files = logs.iter().cloned().map(LogFile::Path);
                        opening::open(&into, files.collect());
                    }),
                ));
            }
            let (made, other, inside) = (tabs.clone(), tabs.clone(), folder.clone());
            choices.push(choice(
                icons::LIBRARY,
                "Make a library there".to_owned(),
                Rc::new(move || ask_new(&made, Some(inside.clone()))),
            ));
            choices.push(choice(
                icons::FOLDER,
                "Choose another folder".to_owned(),
                Rc::new(move || ask_folder(&other)),
            ));
            view()
                .px(px(8.0))
                .pb(px(10.0))
                .child(
                    small("What do you want to do with this folder?")
                        .px(px(12.0))
                        .pb(px(8.0)),
                )
                .children(choices)
        });
    });
}

/// The files of a folder and of those inside that may be logs, by their name: photos and videos
/// beside them aren't read. Hidden files and links are left out.
fn logs_in(folder: PathBuf) -> Vec<PathBuf> {
    let (mut logs, mut folders) = (Vec::new(), vec![folder]);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            match entry.file_type() {
                _ if name.starts_with('.') => {}
                Ok(kind) if kind.is_dir() => folders.push(entry.path()),
                Ok(kind) if kind.is_file() && may_be_a_log(&name) => logs.push(entry.path()),
                _ => {}
            }
        }
    }
    logs.sort();
    logs
}

/// `name` in lower case
fn may_be_a_log(name: &str) -> bool {
    const ENDS: [&str; 11] = [
        ".txt", ".csv", ".log", ".pud", ".json", ".bin", ".ulg", ".bbl", ".bfl", ".gutma", ".refly",
    ];
    name.starts_with("autel_") || ENDS.iter().any(|end| name.ends_with(end))
}

/// Adds the logs of a folder that is asked for
pub fn add_folder(tabs: &Rc<Tabs>) {
    let of = tabs.clone();
    tabs.shelf.spawn(async move {
        let dialog = file_dialog().title("Add a folder").button_label("Add");
        let folder = match dialog.open_folder().await {
            Ok(Some(folder)) => folder,
            Ok(None) => return,
            Err(why) => return of.opening.fail(why),
        };
        let name = name_of(&folder);
        let logs = blocking(move || logs_in(folder)).await.unwrap_or_default();
        match logs.is_empty() {
            true => of.opening.fail(("No log found", name)),
            false => opening::open(&of, logs.into_iter().map(LogFile::Path).collect()),
        }
    });
}

/// Takes a library off the list. Its folder stays as it is.
pub fn unlink(tabs: &Rc<Tabs>, path: &Path) {
    let Libraries { places, current } = tabs.libraries;
    let at = places.with_untracked(|places| places.iter().position(|place| place.path == path));
    let Some(at) = at.filter(|_| untracked(|| tabs.libraries.can_remove())) else {
        return;
    };
    let was_shown = current.get_untracked() == path;
    leave(tabs, path);
    let place = tabs.libraries.place(path).expect("it was found above");
    places.update(|places| drop(places.remove(at)));
    let (back, says) = (tabs.clone(), ("Library unlinked", place.name.clone()));
    let undo = Rc::new(move || {
        let places = back.libraries.places;
        if back.libraries.has(&place.path) {
            return;
        }
        places.update(|places| places.insert(at.min(places.len()), place.clone()));
        if was_shown {
            switch(&back, &place.path);
        }
    });
    let says = Says::from(says).tone(Tone::Gone);
    tabs.opening.say(says, More::Act("Undo", undo));
}

/// Closes the tabs of a library, and shows another one if it was the one shown
fn leave(tabs: &Rc<Tabs>, path: &Path) {
    let open = tabs.open.get_untracked();
    for tab in open {
        let home = tab.entry.home.as_ref().and_then(|home| home.root());
        if home.as_deref() == Some(path) {
            tabs.close(tab.entry.id);
        }
    }
    let Libraries { places, current } = tabs.libraries;
    if current.get_untracked() == path {
        let other = |places: &Vec<Place>| {
            let mut others = places.iter().filter(|place| place.path != path);
            others.next().map(|place| place.path.clone())
        };
        if let Some(other) = places.with_untracked(other) {
            switch(tabs, &other);
        }
    }
}

/// Erases a library and its logs for good. It is confirmed already.
pub fn erase(tabs: &Rc<Tabs>, path: &Path) {
    if !tabs.libraries.has(path) || !untracked(|| tabs.libraries.can_remove()) {
        return;
    }
    if tabs.exporting.is_busy() || tabs.opening.is_busy() || tabs.upkeep.is_busy() {
        let says = (
            "Something is under way",
            "Wait for its end, then delete the library.",
        );
        return tabs.opening.fail(says);
    }
    leave(tabs, path);
    let place = tabs.libraries.place(path).expect("it was found above");
    tabs.shelf.close(path);
    let of = tabs.clone();
    tabs.shelf.spawn(async move {
        match delete(place.path.clone()).await {
            Ok(()) => {
                let places = of.libraries.places;
                places.update(|places| places.retain(|other| other.path != place.path));
                let says = Says::from(("Library deleted", place.name)).tone(Tone::Gone);
                of.opening.say(says, More::Nothing);
            }
            Err(why) => {
                let says = (format!("{} isn't deleted", place.name), told(&why));
                of.opening.fail(says);
            }
        }
    });
}

/// The rows of the menu under the name of the library
pub fn rows(tabs: &Rc<Tabs>) -> Vec<Row> {
    let Libraries { places, current } = tabs.libraries;
    let (places, current) = (places.get(), current.get());
    let shelf = &tabs.shelf;
    let trouble = trouble(shelf);
    let mut rows = vec![Row::Heading("This computer".into())];
    for place in places {
        let on = place.path == current;
        let name = match on {
            true => shelf.name.get(),
            false => place.name.clone(),
        };
        let of = tabs.clone();
        let says = trouble.filter(|_| on).unwrap_or_default();
        rows.push(Row::Place {
            icon: icons::LIBRARY,
            name,
            says,
            on,
            pick: Rc::new(move || switch(&of, &place.path)),
        });
    }
    rows.push(Row::Line);
    if own_folder().is_some() {
        let (new, folder) = (tabs.clone(), tabs.clone());
        rows.extend([
            Row::act(icons::PLUS, "New library", "", move || ask_new(&new, None)),
            Row::act(icons::FOLDER, "Open a library", "", move || {
                ask_folder(&folder);
            }),
            Row::Line,
        ]);
    }
    rows
}

/// What is out of the ordinary with the library shown, in two or three words
pub fn trouble(shelf: &Shelf) -> Option<&'static str> {
    use dronerefly_library::LibraryError;

    match shelf.state.get() {
        State::Closed(error) => Some(match error {
            LibraryError::Unavailable(_) => "Not found",
            LibraryError::InUse(_) => "Open elsewhere",
            LibraryError::Newer => "Needs an update",
            LibraryError::Damaged(_) => "Damaged",
            _ => "Not open",
        }),
        _ => None,
    }
}

/// What goes with a library, those in the trash too, for the words that ask to confirm
pub fn holds(shelf: &Shelf) -> String {
    let stats = shelf.stats.get();
    match stats.total.flights as usize + shelf.trashed.get() {
        0 => "It holds no flight. Its folder is".to_owned(),
        1 => "Its flight and the log of it are".to_owned(),
        flights => format!("Its {} and their logs are", count(flights)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_beside_the_logs_are_left_out() {
        for name in ["djiflightrecord_1.txt", "autel_12", "00000031.bin"] {
            assert!(may_be_a_log(name), "{name}");
        }
        assert!(!may_be_a_log("dji_0001.jpg") && !may_be_a_log("dji_0001.mp4"));
    }
}
