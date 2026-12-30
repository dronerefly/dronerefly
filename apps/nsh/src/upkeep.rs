//! What takes long on a whole library: checking its files, copying it, moving it, repairing it. One
//! at a time, away from what is drawn, with the way to stop it.

use std::cell::RefCell;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use dronerefly_library::LibraryError;
use dronerefly_library_local::{
    Check, LocalLibrary, has_database, move_library, recover, save_copy,
};
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::export::safe_name;
use crate::held::{opening, told, when_free, work};
use crate::icons;
use crate::libraries::{self, pick_folder};
use crate::list::count;
use crate::look::{self, ACCENT, icon_button, small};
use crate::menu::button;
use crate::notices::{More, Says};
use crate::preferences::{self, Page};
use crate::sounds::Tone;

/// How often what is done is told
const TOLD: Duration = Duration::from_millis(100);
/// For what was typed, and the place it goes to, to be kept before a library moves
const KEPT: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Check,
    Adopt,
    Copy,
    Move,
    Repair,
}

impl Kind {
    /// Nobody else can have the library open meanwhile
    fn holds(self) -> bool {
        matches!(self, Kind::Move | Kind::Repair)
    }

    fn says(self, name: &str) -> String {
        match self {
            Kind::Check => format!("Checking {name}"),
            Kind::Adopt => format!("Adding to {name}"),
            Kind::Copy => format!("Copying {name}"),
            Kind::Move => format!("Moving {name}"),
            Kind::Repair => format!("Repairing {name}"),
        }
    }

    fn stopped(self) -> Says {
        match self {
            Kind::Check => "Check stopped".into(),
            Kind::Adopt => ("Stopped", "The flights already added stay").into(),
            Kind::Copy => ("Copy stopped", "Nothing is kept of it").into(),
            Kind::Move => ("Move stopped", "The library is where it was").into(),
            Kind::Repair => ("Repair stopped", "The library is as it was").into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    kind: Kind,
    /// The folder of the library
    path: PathBuf,
    says: String,
}

/// Shared with the thread that works
#[derive(Default)]
struct Told {
    done: AtomicUsize,
    of: AtomicUsize,
    stop: AtomicBool,
}

impl Told {
    /// False once it is to stop
    fn tell(&self, done: usize, of: usize) -> bool {
        self.done.store(done, Ordering::Relaxed);
        self.of.store(of, Ordering::Relaxed);
        !self.stop.load(Ordering::Relaxed)
    }
}

pub struct Upkeep {
    job: Signal<Option<Job>>,
    /// Files done, of how many: of none before they are counted
    done: Signal<(usize, usize)>,
    told: RefCell<Arc<Told>>,
    /// What the last check found, of the library of this folder
    checked: Signal<Option<(PathBuf, Rc<Check>)>>,
}

impl Upkeep {
    pub fn new() -> Upkeep {
        Upkeep {
            job: signal(None),
            done: signal((0, 0)),
            told: RefCell::default(),
            checked: signal(None),
        }
    }

    pub fn is_busy(&self) -> bool {
        self.job.with_untracked(Option::is_some)
    }

    /// Whether the library of this folder can't be opened for now
    pub fn holds(&self, path: &Path) -> bool {
        let holds = |job: &Option<Job>| {
            let job = job.as_ref();
            job.is_some_and(|job| job.kind.holds() && job.path == path)
        };
        self.job.with_untracked(holds)
    }
}

fn stop(tabs: &Tabs) {
    let told = tabs.upkeep.told.borrow();
    told.stop.store(true, Ordering::Relaxed);
}

/// Whether nothing else is under way, else it is said
fn is_free(tabs: &Rc<Tabs>, kind: Kind) -> bool {
    let job = tabs.upkeep.job.get_untracked();
    let says = match job {
        Some(job) => (job.says, "Wait for its end, or stop it."),
        None if kind.holds() && (tabs.exporting.is_busy() || tabs.opening.is_busy()) => (
            "Flights are being read or exported".to_owned(),
            "Wait for the end, then try again.",
        ),
        None => return true,
    };
    tabs.opening.fail(says);
    false
}

/// Does a work, then `end` with what it gave
fn run<T: Send + 'static, W>(
    tabs: &Rc<Tabs>,
    kind: Kind,
    path: PathBuf,
    name: &str,
    working: impl FnOnce(Arc<Told>) -> W + 'static,
    end: impl FnOnce(&Rc<Tabs>, Result<T, LibraryError>) + 'static,
) where
    W: Future<Output = Result<T, LibraryError>> + Send + 'static,
{
    let upkeep = &tabs.upkeep;
    let told_here = Arc::new(Told::default());
    upkeep.told.replace(told_here.clone());
    upkeep.done.set((0, 0));
    let says = kind.says(name);
    upkeep.job.set(Some(Job { kind, path, says }));
    let tabs = tabs.clone();
    tabs.shelf.clone().spawn(async move {
        let (seen, done) = (told_here.clone(), tabs.upkeep.done);
        let telling = spawn(async move {
            loop {
                timer(TOLD).await;
                let now = (
                    seen.done.load(Ordering::Relaxed),
                    seen.of.load(Ordering::Relaxed),
                );
                if done.get_untracked() != now {
                    done.set(now);
                }
            }
        });
        if kind.holds() {
            timer(KEPT).await;
            while !tabs.shelf.is_quiet() {
                timer(TOLD).await;
            }
            let path = tabs.upkeep.job.with_untracked(|job| {
                let job = job.as_ref();
                job.map(|job| job.path.clone())
            });
            tabs.shelf.close(&path.unwrap_or_default());
        }
        let worked = work(working(told_here)).await;
        telling.cancel();
        tabs.upkeep.job.set(None);
        if let Err(LibraryError::Stopped) = &worked {
            tabs.opening
                .say(kind.stopped().tone(Tone::Gone), More::Nothing);
        }
        end(&tabs, worked);
    });
}

fn failed(tabs: &Tabs, error: &LibraryError) {
    // That it was stopped is said already
    if *error != LibraryError::Stopped {
        tabs.opening.fail(told(error));
    }
}

/// The library shown, open, with its folder and its name
fn shown(tabs: &Tabs) -> Option<(Arc<LocalLibrary>, PathBuf, String)> {
    let library = tabs.shelf.held()?.on_disk()?;
    let path = tabs.libraries.current.get_untracked();
    Some((library, path, tabs.shelf.name.get_untracked()))
}

/// Reads every file of the library shown, and tells which are missing or damaged
pub fn check(tabs: &Rc<Tabs>) {
    let Some((library, path, name)) = shown(tabs).filter(|_| is_free(tabs, Kind::Check)) else {
        return;
    };
    tabs.upkeep.checked.set(None);
    let of = path.clone();
    let working = |told: Arc<Told>| async move {
        library
            .library()
            .check(&|done, of| told.tell(done, of))
            .await
    };
    run(
        tabs,
        Kind::Check,
        path,
        &name.clone(),
        working,
        move |tabs, check| {
            let check = match check {
                Ok(check) => check,
                Err(error) => return failed(tabs, &error),
            };
            let wrong = check.missing.len() + check.damaged.len();
            let tone = if wrong == 0 {
                Tone::Done
            } else {
                Tone::Warning
            };
            let says = match wrong {
                0 => (name, "All its files are whole".to_owned()),
                1 => (name, "1 file is missing or damaged".to_owned()),
                files => (name, format!("{files} files are missing or damaged")),
            };
            tabs.upkeep.checked.set(Some((of.clone(), Rc::new(check))));
            // Else it is seen there
            if !tabs.dialogs.is_open() {
                let tabs_of = tabs.clone();
                let see = Rc::new(move || preferences::open(&tabs_of, Page::Library(of.clone())));
                tabs.opening
                    .say(Says::from(says).tone(tone), More::Act("See", see));
            }
        },
    );
}

/// Adds the flights of the files found in the folder of the library, which had none
fn adopt(tabs: &Rc<Tabs>, files: Vec<String>) {
    let Some((library, path, name)) = shown(tabs).filter(|_| is_free(tabs, Kind::Adopt)) else {
        return;
    };
    tabs.upkeep.checked.set(None);
    let working = |told: Arc<Told>| async move {
        let tell = |done, of| told.tell(done, of);
        library.library().adopt_all(&files, &tell).await
    };
    run(tabs, Kind::Adopt, path, &name, working, |tabs, added| {
        tabs.shelf.refresh();
        match added {
            Ok(files) => {
                let added = files.iter().filter(|(_, added)| added.is_ok()).count();
                tabs.opening
                    .say(format!("{} added", count(added)), not_added(files));
            }
            Err(error) => failed(tabs, &error),
        }
    });
}

fn not_added<T>(files: Vec<(String, Result<T, LibraryError>)>) -> More {
    let why = |(path, added): (String, Result<T, LibraryError>)| {
        Some(format!("{path}: {}", told(&added.err()?)))
    };
    let reasons: Vec<_> = files.into_iter().filter_map(why).collect();
    match reasons.is_empty() {
        true => More::Nothing,
        false => More::Reasons("Not added", reasons),
    }
}

/// A folder named after the library that isn't there yet
fn free_in(folder: &Path, name: &str) -> PathBuf {
    let name = safe_name(name, "Library");
    let mut path = folder.join(&name);
    let mut number = 2;
    while path.exists() {
        path = folder.join(format!("{name} {number}"));
        number += 1;
    }
    path
}

/// Erases what a work that didn't end left of a folder it made
fn clear(to: &Path) {
    if !has_database(to) {
        let _ = std::fs::remove_dir_all(to);
    }
}

fn show(path: PathBuf) -> More {
    More::Act("Show", Rc::new(move || drop(reveal_path(path.clone()))))
}

/// Asks where to copy the library shown, whole, and does it
pub fn ask_copy(tabs: &Rc<Tabs>) {
    if !is_free(tabs, Kind::Copy) {
        return;
    }
    pick_folder(tabs, "Where to save the copy", |tabs, folder| {
        let Some((library, path, name)) = shown(tabs).filter(|_| is_free(tabs, Kind::Copy)) else {
            return;
        };
        if folder.starts_with(&path) {
            let says = "A library can't be copied inside itself.";
            return tabs.opening.fail(says);
        }
        let to = free_in(&folder, &name);
        let copy = to.clone();
        let working = |told: Arc<Told>| async move {
            let tell = |done, of| told.tell(done, of);
            let copied = save_copy(&library, &copy, &tell).await;
            if copied.is_err() {
                clear(&copy);
            }
            copied
        };
        run(
            tabs,
            Kind::Copy,
            path,
            &name,
            working,
            move |tabs, copied| {
                let missing = match copied {
                    Ok(copied) => copied.missing,
                    Err(error) => return failed(tabs, &error),
                };
                let lacks = match missing.len() {
                    0 => {
                        let says = ("Library copied", to.display().to_string());
                        return tabs.opening.say(says, show(to));
                    }
                    1 => "1 file is missing from the library".to_owned(),
                    files => format!("{files} files are missing from the library"),
                };
                let more = More::Reasons("Missing from the library", missing);
                tabs.opening.say(("Library copied", lacks), more);
            },
        );
    });
}

/// Asks where to move the library shown, and does it. Its flights stay in their tabs.
pub fn ask_move(tabs: &Rc<Tabs>) {
    if !is_free(tabs, Kind::Move) {
        return;
    }
    pick_folder(tabs, "Where to move the library", |tabs, folder| {
        let Some((library, path, name)) = shown(tabs).filter(|_| is_free(tabs, Kind::Move)) else {
            return;
        };
        drop(library);
        let refused = match () {
            _ if folder.starts_with(&path) => Some("A library can't be moved inside itself."),
            _ if path.parent() == Some(&folder) => Some("The library is already in this folder."),
            _ => None,
        };
        if let Some(says) = refused {
            return tabs.opening.fail(says);
        }
        let to = free_in(&folder, &name);
        // Its flights go from the screen, where what is done shows
        tabs.dialogs.close();
        tabs.show(None);
        tabs.picked.clear();
        tabs.libraries.set_moving(&path, Some(to.clone()));
        let (from, target) = (path.clone(), to.clone());
        let working = |told: Arc<Told>| {
            let opening = opening(false);
            async move {
                let (opening, tell) = (opening(), |done, of| told.tell(done, of));
                let moved =
                    when_free(&opening, || move_library(&from, &target, &opening, &tell)).await;
                if moved.is_err() {
                    clear(&target);
                }
                moved
            }
        };
        let was = path.clone();
        run(
            tabs,
            Kind::Move,
            path,
            &name,
            working,
            move |tabs, moved| {
                tabs.libraries.set_moving(&was, None);
                match moved {
                    Ok(library) => {
                        tabs.shelf.moved(&was, &to, library);
                        tabs.libraries.moved(&was, &to);
                        let says = ("Library moved", to.display().to_string());
                        tabs.opening.say(says, show(to.clone()));
                        libraries::reopen(tabs, &to);
                    }
                    Err(error) => {
                        failed(tabs, &error);
                        // It went, but doesn't open there
                        let gone = !has_database(&was) && has_database(&to);
                        if gone {
                            tabs.libraries.moved(&was, &to);
                        }
                        libraries::reopen(tabs, if gone { &to } else { &was });
                    }
                }
            },
        );
        tabs.shelf.leave();
    });
}

/// Makes the database of the current library again, from its last backup and its logs
pub fn repair(tabs: &Rc<Tabs>) {
    if !is_free(tabs, Kind::Repair) {
        return;
    }
    let path = tabs.libraries.current.get_untracked();
    let name = tabs.shelf.name.get_untracked();
    let (root, called) = (path.clone(), name.clone());
    let working = |told: Arc<Told>| {
        let opening = opening(false);
        async move {
            let tell = |done, of| told.tell(done, of);
            recover(&root, &called, &opening(), &tell).await
        }
    };
    let of = path.clone();
    run(
        tabs,
        Kind::Repair,
        path,
        &name,
        working,
        move |tabs, repaired| {
            match repaired {
                Ok(repaired) => {
                    tabs.shelf.moved(&of, &of, repaired.library);
                    let says: Says = match repaired.added {
                        0 => "Library repaired".into(),
                        1 => {
                            let back = "1 flight came back from its log, without a name, tags nor \
                                        notes";
                            ("Library repaired", back).into()
                        }
                        added => {
                            let back = "came back from their logs, without names, tags nor notes";
                            let back = format!("{} {back}", count(added));
                            ("Library repaired", back).into()
                        }
                    };
                    let left = repaired.left.into_iter();
                    let left = left.map(|(path, error)| (path, Err::<(), _>(error)));
                    tabs.opening.say(says, not_added(left.collect()));
                }
                Err(error) => failed(tabs, &error),
            }
            libraries::reopen(tabs, &of);
        },
    );
    tabs.shelf.leave();
}

/// `34 of 120 files`, once they are counted
fn done_said((done, of): (usize, usize)) -> String {
    match of {
        0 => String::new(),
        of => format!("{done} of {of} files"),
    }
}

/// In the bar of the window: what is done, and the way to stop it
pub fn progress(tabs: &Rc<Tabs>) -> AnyElement {
    let (job, done) = (tabs.upkeep.job, tabs.upkeep.done);
    let tabs = tabs.clone();
    when(
        move || job.with(Option::is_some),
        move || {
            let says = move || {
                let says = job.with(|job| job.as_ref().map(|job| job.says.clone()));
                let says = says.unwrap_or_default();
                SharedString::from(match done.get() {
                    (_, 0) => says,
                    (done, of) => format!("{says}, {}%", done * 100 / of),
                })
            };
            let tabs = tabs.clone();
            view()
                .flex_row()
                .items_center()
                .flex_none()
                .gap(px(4.0))
                .px(px(10.0))
                .window_drag(false)
                .child(small(says).max_w(px(260.0)).number_of_lines(1u32))
                .child(icon_button(icons::CLOSE, "Stop the work", move || {
                    stop(&tabs)
                }))
        },
    )
    .into_element()
}

/// The work on the library of a folder, if it is one of these
pub fn on(tabs: &Tabs, path: &Path, kinds: &'static [Kind]) -> impl Fn() -> bool + Clone + use<> {
    let (job, path) = (tabs.upkeep.job, path.to_owned());
    move || {
        job.with(|job| {
            let job = job.as_ref();
            job.is_some_and(|job| job.path == path && kinds.contains(&job.kind))
        })
    }
}

/// The work under way, how far it is, and the way to stop it
pub fn bar(tabs: &Rc<Tabs>) -> View {
    let (job, done, tabs) = (tabs.upkeep.job, tabs.upkeep.done, tabs.clone());
    let says = move || {
        let says = job.with(|job| job.as_ref().map(|job| job.says.clone()));
        SharedString::from(says.unwrap_or_default())
    };
    let part = move || match done.get() {
        (_, 0) => 0.0,
        (done, of) => done as f32 / of as f32,
    };
    view()
        .px(px(14.0))
        .py(px(10.0))
        .gap(px(8.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(text(says).flex_1().font_weight(FontWeight::MEDIUM))
                .child(small(move || SharedString::from(done_said(done.get()))))
                .child(button("Stop", false, move || stop(&tabs))),
        )
        .child(
            view()
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(look::CONTROL)
                .overflow_hidden()
                .child(
                    view()
                        .h_full()
                        .rounded(px(2.0))
                        .bg(ACCENT)
                        .w(move || percentage(part())),
                ),
        )
}

/// What the last check of the library of this folder found
pub fn found(tabs: &Rc<Tabs>, path: &Path) -> impl IntoElement + use<> {
    let (checked, path, tabs) = (tabs.upkeep.checked, path.to_owned(), tabs.clone());
    dynamic(move || {
        let (of, check) = checked.get()?;
        if of != path {
            return None;
        }
        let mut lines = view().px(px(14.0)).pb(px(12.0)).gap(px(6.0));
        if check.missing.is_empty() && check.damaged.is_empty() {
            lines =
                lines.child(text("All the files are there, and whole.").text_color(look::SUCCESS));
        }
        for (files, one, many) in [
            (&check.missing, "1 file is missing", "files are missing"),
            (&check.damaged, "1 file is damaged", "files are damaged"),
        ] {
            let says = match files.len() {
                0 => continue,
                1 => one.to_owned(),
                files => format!("{files} {many}"),
            };
            const SHOWN: usize = 8;
            let paths = files
                .iter()
                .take(SHOWN)
                .map(|file| small(file.path.clone()));
            lines = lines
                .child(text(says).text_color(look::WARNING))
                .children(paths.collect::<Vec<_>>())
                .children(
                    (files.len() > SHOWN)
                        .then(|| small(format!("And {} more", files.len() - SHOWN))),
                )
                .child(small(
                    "Add the same logs again to repair them. The rest is whole.",
                ));
        }
        if !check.unknown.is_empty() {
            let says = match check.unknown.len() {
                1 => "1 file of its folder is no flight of the library.".to_owned(),
                files => format!("{files} files of its folder are no flights of the library."),
            };
            let (of, check) = (tabs.clone(), check.clone());
            lines = lines.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(small(says).flex_1())
                    .child(button("Add them", false, move || {
                        adopt(&of, check.unknown.clone());
                    })),
            );
        }
        Some(lines.into_element())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_is_there_is_never_taken() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(free_in(folder.path(), "A/B"), folder.path().join("A-B"));
        std::fs::create_dir(folder.path().join("A-B")).unwrap();
        assert_eq!(free_in(folder.path(), "A/B"), folder.path().join("A-B 2"));
    }

    #[test]
    fn what_a_stopped_copy_left_goes_but_never_a_library() {
        let folder = tempfile::tempdir().unwrap();
        let to = folder.path().join("Copy");
        std::fs::create_dir_all(to.join("logs")).unwrap();
        clear(&to);
        assert!(!to.exists());
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("library.db"), "").unwrap();
        clear(&to);
        assert!(to.exists());
    }

    #[test]
    fn a_work_is_told_to_stop() {
        let told = Told::default();
        assert!(told.tell(1, 3));
        told.stop.store(true, Ordering::Relaxed);
        assert!(!told.tell(2, 3));
    }
}
