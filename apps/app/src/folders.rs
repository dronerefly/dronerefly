//! The libraries in the folders of this computer: those made, opened, added to, taken off the list or
//! erased.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use dronerefly_library_local::is_library;
use nsh_core::element::{blocking, input};
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::button;
use crate::export::safe_name;
use crate::held::{delete, told};
use crate::icons;
use crate::libraries::{Libraries, Place, again, choice, go_to, keep, leave_all, show, switch};
use crate::list::count;
use crate::look::{self, FONT, INK, RADIUS, small};
use crate::notices::{More, Says};
use crate::opening::{self, LogFile};
use crate::servers;
use crate::shelf::{Shelf, State};
use crate::sounds::Tone;

/// The library made at the first start
const FIRST: &str = "My flights";
/// How often a library that isn't shown any more is looked at, to be closed
const UNUSED: Duration = Duration::from_secs(1);

/// The folder where the app keeps the libraries it makes
pub fn own_folder() -> Option<PathBuf> {
    Some(data_dir()?.join("libraries"))
}

/// Opens the library shown last. Without a folder for the app, flights last as long as it does.
pub fn start(tabs: &Rc<Tabs>) {
    let Some(own) = own_folder() else {
        return tabs.shelf.open_in_memory();
    };
    let Libraries {
        places, current, ..
    } = tabs.libraries;
    let none = || places.with_untracked(|places| places.iter().all(|place| place.on.is_some()));
    if none() {
        // None at the first start, or when the list was lost: those made here are still there
        let found = found_in(&own);
        places.update(|places| drop(places.splice(..0, found)));
    }
    if none() {
        let first = Place::new(FIRST.to_owned(), own.join(FIRST));
        places.update(|places| places.insert(0, first));
    }
    if !tabs.libraries.has(&current.get_untracked()) {
        current.set(places.with_untracked(|places| places[0].path.clone()));
    }
    keep(tabs);
    let first = current.get_untracked();
    show(tabs, first == own.join(FIRST) && !first.exists(), false);
    servers::start(tabs);
    tell_backups(tabs);
}

/// A change is made though it couldn't be backed up first, which is told
fn tell_backups(tabs: &Rc<Tabs>) {
    let (tabs, failed) = (tabs.clone(), tabs.shelf.not_backed_up);
    effect(move || {
        if let Some(why) = failed.get() {
            let says = Says::from(("Couldn't back up the library", why));
            tabs.opening.say(says.tone(Tone::Warning), More::Nothing);
        }
    });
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

/// Opens a library that was worked on, if it is still the current one
pub fn reopen(tabs: &Rc<Tabs>, path: &Path) {
    if tabs.libraries.current.get_untracked() == path {
        again(tabs, false);
    }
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
            .fail("Couldn't find the app data folder on this computer.");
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
                let dialog = file_dialog().title("Choose a location for the library");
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
                small("A folder with this name already exists.").text_color(look::ERROR)
            }))
            .child(
                view()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.0))
                    .child(button("Cancel", false, move || dialogs.close()))
                    .child(button("Create", true, move || make()).disabled(move || {
                        taken.get() || typed.with(|name| name.trim().is_empty())
                    })),
            )
    });
}

/// Asks for the folder of a library, and shows it
pub fn ask_folder(tabs: &Rc<Tabs>) {
    pick_folder(tabs, "Open library", |tabs, folder| {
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
    pick_folder(tabs, "Locate library", |tabs, folder| {
        if tabs.libraries.has(&folder) {
            return switch(tabs, &folder);
        }
        if !is_library(&folder) {
            let says = format!("No library found in {}.", name_of(&folder));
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
        let title = format!("No library found in {}", name_of(&folder));
        dialogs.show(title, 440.0, move || {
            let choice = |path: &'static str, name: String, act: Rc<dyn Fn()>| {
                choice(path, name, move || {
                    dialogs.close();
                    act();
                })
            };
            let mut choices = Vec::new();
            if !logs.is_empty() && tabs.shelf.state.get_untracked() == State::Open {
                let (into, logs) = (tabs.clone(), logs.clone());
                let name = tabs.shelf.name.get_untracked();
                let logs_said = match logs.len() {
                    1 => "1 log".to_owned(),
                    many => format!("{many} logs"),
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
                "Create a library in this folder".to_owned(),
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
        let dialog = file_dialog().title("Add folder").button_label("Add");
        let folder = match dialog.open_folder().await {
            Ok(Some(folder)) => folder,
            Ok(None) => return,
            Err(why) => return of.opening.fail(why),
        };
        let name = name_of(&folder);
        let logs = blocking(move || logs_in(folder)).await.unwrap_or_default();
        match logs.is_empty() {
            true => of.opening.fail(("No logs found", name)),
            false => opening::open(&of, logs.into_iter().map(LogFile::Path).collect()),
        }
    });
}

/// Closes the tabs of a library, and shows another one if it was the one shown
fn leave(tabs: &Rc<Tabs>, path: &Path) {
    leave_all(tabs, &[path.to_owned()]);
}

/// Takes a library off the list. Its folder stays as it is.
pub fn unlink(tabs: &Rc<Tabs>, path: &Path) {
    let Libraries {
        places, current, ..
    } = tabs.libraries;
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

/// Erases a library and its logs for good. It is confirmed already.
pub fn erase(tabs: &Rc<Tabs>, path: &Path) {
    if !tabs.libraries.has(path) || !untracked(|| tabs.libraries.can_remove()) {
        return;
    }
    if tabs.exporting.is_busy() || tabs.opening.is_busy() || tabs.upkeep.is_busy() {
        let says = (
            "Another task is in progress",
            "Wait for it to finish, then delete the library.",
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
                let says = (format!("Couldn't delete {}", place.name), told(&why));
                of.opening.fail(says);
            }
        }
    });
}

/// What goes with a library, those in the trash too, for the words that ask to confirm
pub fn holds(shelf: &Shelf) -> String {
    let stats = shelf.stats.get();
    match stats.total.flights as usize + shelf.trashed.get() {
        0 => "The empty library folder will be".to_owned(),
        1 => "1 flight and the original log will be".to_owned(),
        flights => format!("{} and the original logs will be", count(flights)),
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
