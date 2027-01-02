//! Logs opened in the app: picked, dropped on the window or sent by the system, read one after the
//! other, with what came of them said over the window.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use dronerefly_library::{Added, FlightState, NewFlight};
use nsh_core::element::FileDropEvent;
use nsh_core::element::Spawned;
use nsh_core::picker::{PickedFile, PickedStatus};
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::app::why_waiting;
use crate::flights::Example;
use crate::held::Held;
use crate::icons;
#[cfg(target_arch = "wasm32")]
use crate::links::{self, Link, Links};
use crate::list::count;
use crate::look::{ACCENT, icon_button, small};
use crate::menu::floating;
use crate::notices::{More, Notices, Says};
use crate::phone::{is_lying, is_phone};
use crate::shelf::State;
use crate::sounds::Tone;
use crate::timebar::height_on_phone;

/// A log read faster says nothing of it
const SLOW: Duration = Duration::from_millis(250);
/// A file to open
pub enum LogFile {
    #[cfg(not(target_arch = "wasm32"))]
    Path(std::path::PathBuf),
    Picked(PickedFile),
    /// One that comes with the app
    Example(&'static Example),
    /// One to download
    #[cfg(target_arch = "wasm32")]
    Link(Link),
}

impl LogFile {
    pub fn name(&self) -> String {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            LogFile::Path(path) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                name.to_string_lossy().into_owned()
            }
            LogFile::Picked(file) => file.name.clone(),
            LogFile::Example(example) => format!("{}.refly", example.title),
            #[cfg(target_arch = "wasm32")]
            LogFile::Link(link) => link.name.clone(),
        }
    }

    async fn flight(self) -> Result<NewFlight, String> {
        let name = self.name();
        let called = match &self {
            LogFile::Example(example) => Some(example.title.to_owned()),
            _ => None,
        };
        let bytes = self.bytes(&name).await?;
        Ok(NewFlight {
            name: called,
            ..NewFlight::new(name, bytes)
        })
    }

    pub async fn bytes(self, name: &str) -> Result<Vec<u8>, String> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            LogFile::Path(path) => {
                let read = nsh_core::element::blocking(move || std::fs::read(path)).await;
                match read {
                    Ok(Ok(bytes)) => Ok(bytes),
                    Ok(Err(error)) => Err(format!("Couldn't open {name}: {error}.")),
                    Err(_) => Err(format!("Couldn't open {name}.")),
                }
            }
            LogFile::Picked(file) if file.status == PickedStatus::TooLarge => {
                Err(format!("{name} is too large to open."))
            }
            LogFile::Picked(file) => Ok(file.data.bytes().to_vec()),
            LogFile::Example(example) => Ok(example.bytes.to_vec()),
            #[cfg(target_arch = "wasm32")]
            LogFile::Link(link) => link.download().await,
        }
    }
}

/// The files being read
#[derive(Clone, PartialEq)]
struct Job {
    name: String,
    at: usize,
    of: usize,
}

/// What a batch gave so far
#[derive(Default)]
struct Tally {
    done: usize,
    of: usize,
    added: usize,
    known: usize,
    failed: Vec<String>,
}

pub struct Opening {
    /// With the library each goes to; none when it wasn't open yet
    waiting: RefCell<VecDeque<(Option<Held>, LogFile)>>,
    tally: RefCell<Tally>,
    task: RefCell<Option<Spawned<()>>>,
    job: Signal<Option<Job>>,
    slow: Signal<bool>,
    /// The notice of a batch, by its number
    told: Cell<Option<usize>>,
    /// Files are dragged over the window
    over: Signal<bool>,
    notices: Notices,
    #[cfg(target_arch = "wasm32")]
    pub links: Links,
}

impl Opening {
    pub fn new() -> Self {
        Opening {
            waiting: RefCell::default(),
            tally: RefCell::default(),
            task: RefCell::default(),
            job: signal(None),
            slow: signal(false),
            told: Cell::default(),
            over: signal(false),
            notices: Notices::new(),
            #[cfg(target_arch = "wasm32")]
            links: Links::default(),
        }
    }

    pub fn say(&self, says: impl Into<Says>, more: More) {
        self.notices.say(says.into(), more);
    }

    /// Tells what went wrong, or is refused
    pub fn fail(&self, says: impl Into<Says>) {
        let says = says.into().tone(Tone::Failed);
        self.notices.say(says, More::Nothing);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn is_busy(&self) -> bool {
        self.task.borrow().is_some()
    }

    /// Tells how far a batch is; one log alone has its name in the bar of the window
    fn goes_on(&self, tabs: &Rc<Tabs>) {
        let job = self.job.get_untracked().filter(|job| job.of > 1);
        let Some(job) = job.filter(|_| self.slow.get_untracked()) else {
            return;
        };
        let part = (job.at - 1) as f32 / job.of as f32;
        let says = Says::from((
            format!("Adding {} files", job.of),
            format!("{} of {}, {}", job.at, job.of, job.name),
        ));
        match self.told.get() {
            Some(told) => self.notices.goes_on(told, says, part),
            None => {
                let of = Rc::downgrade(tabs);
                let stops = Rc::new(move || of.upgrade().iter().for_each(|tabs| stop(tabs)));
                self.told.set(Some(self.notices.work(says, part, stops)));
            }
        }
    }

    /// Says what the batch gave, when its flights don't
    fn end(&self, stopped: bool) {
        self.task.take();
        self.job.set(None);
        self.slow.set(false);
        self.waiting.take();
        let mut tally = self.tally.take();
        let (says, more) = if tally.failed.len() == 1 && tally.of == 1 {
            let says = Says::from(tally.failed.remove(0)).tone(Tone::Failed);
            (Some(says), More::Nothing)
        } else {
            let more = match tally.failed.is_empty() {
                true => More::Nothing,
                false => More::Reasons("Failed files", tally.failed.clone()),
            };
            (summary(&tally, stopped), more)
        };
        match (self.told.take(), says) {
            (Some(told), Some(says)) => self.notices.ends(told, says, more),
            (Some(told), None) => self.notices.dismiss(told),
            (None, Some(says)) => self.notices.say(says, more),
            (None, None) => {}
        }
    }
}

fn summary(tally: &Tally, stopped: bool) -> Option<Says> {
    let mut parts = Vec::new();
    if tally.added > 0 || stopped {
        parts.push(format!("{} added", count(tally.added)));
    }
    if tally.known > 0 {
        parts.push(format!("{} already in the library", tally.known));
    }
    if !tally.failed.is_empty() {
        let failed = tally.failed.len();
        parts.push(format!("{failed} of {} files failed", tally.of));
    }
    if stopped {
        let says = Says::from(("Stopped", parts.join(", ")));
        return Some(says.tone(Tone::Gone));
    }
    // One log just shows its flight
    if tally.of < 2 {
        return None;
    }
    let title = parts.remove(0);
    Some(match parts.is_empty() {
        true => title.into(),
        false => (title, parts.join(", ")).into(),
    })
}

/// Opens files: one shows its flight, several join the list
pub fn open(tabs: &Rc<Tabs>, files: Vec<LogFile>) {
    if files.is_empty() {
        return;
    }
    if tabs.libraries.served && tabs.libraries.is_empty() {
        return tabs.opening.fail("No libraries shared with you yet.");
    }
    if tabs.shelf.state.get_untracked() == State::Open && !untracked(|| tabs.shelf.can.get().add) {
        return crate::libraries::ask_where(tabs, files);
    }
    let opening = &tabs.opening;
    opening.tally.borrow_mut().of += files.len();
    // Another library may be shown before they are read
    let home = tabs.shelf.held();
    let files = files.into_iter().map(|file| (home.clone(), file));
    opening.waiting.borrow_mut().extend(files);
    let of = opening.tally.borrow().of;
    opening.job.update(|job| {
        if let Some(job) = job {
            job.of = of;
        }
    });
    opening.goes_on(tabs);
    if opening.task.borrow().is_some() {
        return;
    }
    // Of the window, not of the button pressed
    let task = tabs.owner.run(|| {
        let tabs = tabs.clone();
        spawn(async move {
            let of = tabs.clone();
            let late = set_timeout(SLOW, move || {
                of.opening.slow.set(true);
                of.opening.goes_on(&of);
            });
            read_all(&tabs).await;
            late.cancel();
            tabs.opening.end(false);
        })
    });
    *opening.task.borrow_mut() = Some(task);
}

async fn read_all(tabs: &Rc<Tabs>) {
    let opening = &tabs.opening;
    loop {
        // Not kept borrowed while the file is read
        let next = opening.waiting.borrow_mut().pop_front();
        let Some((home, file)) = next else {
            return;
        };
        let name = file.name();
        let example = matches!(file, LogFile::Example(_));
        let (at, of) = {
            let mut tally = opening.tally.borrow_mut();
            tally.done += 1;
            (tally.done, tally.of)
        };
        let job = Job {
            name: name.clone(),
            at,
            of,
        };
        opening.job.set(Some(job));
        opening.goes_on(tabs);
        let Some(held) = home_of(tabs, home).await else {
            let name = tabs.shelf.name.get_untracked();
            let why = format!("{name} isn't open. Open it to add flights.");
            opening.waiting.take();
            opening.tally.replace(Tally {
                of: 1,
                failed: vec![why],
                ..Tally::default()
            });
            return;
        };
        #[cfg(target_arch = "wasm32")]
        let link = match &file {
            LogFile::Link(link) => Some(link.url.clone()),
            _ => None,
        };
        let added = match file.flight().await {
            Ok(flight) => held.add(flight).await,
            Err(why) => Err(why),
        };
        tabs.shelf.refresh();
        let mut tally = opening.tally.borrow_mut();
        let (added, flight) = match added {
            Ok(added) => added,
            Err(why) => {
                tally.failed.push(why);
                continue;
            }
        };
        #[cfg(target_arch = "wasm32")]
        if let Some(link) = link {
            links::keep(tabs, &held, &link, &added.row().id);
        }
        if added.row().state == FlightState::Ready {
            match &added {
                Added::New(_) | Added::Restored(_) => tally.added += 1,
                Added::AlreadyThere(_) => tally.known += 1,
            }
        }
        let entry = tabs.shelf.entry(Some(&held), added.row().clone());
        match added.row().state {
            FlightState::Ready if tally.of == 1 => {
                drop(tally);
                if example && matches!(added, Added::New(_)) && !tabs.is_showcase() {
                    let library = tabs.shelf.name.get_untracked();
                    opening.say(("Example added", library), More::Nothing);
                }
                match flight {
                    Some(flight) => tabs.show_flight(&entry, &flight, true),
                    None => tabs.open(&entry, true),
                }
            }
            FlightState::Ready => {}
            // In the list all the same, to be read later
            FlightState::Waiting if tally.of == 1 => {
                drop(tally);
                tabs.tell_waiting(&entry);
            }
            FlightState::Waiting => tally.failed.push(why_waiting(&entry, &name).whole()),
            FlightState::Failed => {
                let why = added.row().error.clone();
                tally
                    .failed
                    .push(why.unwrap_or(format!("Couldn't read {name}.")));
            }
        }
    }
}

/// The library logs go to, once it is open: the system may give logs as the app starts
async fn home_of(tabs: &Tabs, home: Option<Held>) -> Option<Held> {
    if home.is_some() {
        return home;
    }
    while tabs.shelf.state.get_untracked() == State::Opening && tabs.shelf.held().is_none() {
        timer(Duration::from_millis(50)).await;
    }
    tabs.shelf.held()
}

fn stop(tabs: &Tabs) {
    // What is being read is dropped: in the browser, its worker ends
    if let Some(task) = tabs.opening.task.take() {
        task.cancel();
        tabs.owner.run(|| tabs.opening.end(true));
    }
}

/// Asks for files. A log has any extension, or none: the dialog hides nothing
#[cfg(not(target_arch = "wasm32"))]
pub async fn ask_files(title: &'static str) -> Result<Vec<LogFile>, String> {
    let picked = file_dialog().title(title).open_files().await;
    Ok(picked?.into_iter().map(LogFile::Path).collect())
}

/// The browser's dialog has its own title
#[cfg(target_arch = "wasm32")]
pub async fn ask_files(_: &'static str) -> Result<Vec<LogFile>, String> {
    let request = nsh_core::picker::FilePickRequest::new(true, 0);
    let picked = nsh_core::element::pick_files(request).await;
    Ok(picked.into_iter().map(LogFile::Picked).collect())
}

pub fn pick(tabs: &Rc<Tabs>) {
    let opened = tabs.clone();
    let task = async move {
        match ask_files("Add logs").await {
            Ok(files) => open(&opened, files),
            Err(why) => opened.opening.fail(why),
        }
    };
    tabs.owner.run(|| spawn(task));
}

/// Files on their way to the window, and those the system opens with the app
pub fn receive(window: View, tabs: &Rc<Tabs>) -> View {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let tabs = tabs.clone();
        spawn(async move {
            loop {
                let paths = nsh_core::element::next_open_files().await;
                if paths.is_empty() {
                    return;
                }
                open(&tabs, paths.into_iter().map(LogFile::Path).collect());
            }
        });
    }
    let (over, dropped) = (tabs.opening.over, tabs.clone());
    window
        .on_file_drag_enter(move || over.set(true))
        .on_file_drag_leave(move || over.set(false))
        .on_file_drop(move |event: &FileDropEvent| {
            over.set(false);
            let files = event.files.iter().cloned().map(LogFile::Picked);
            open(&dropped, local(event).into_iter().chain(files).collect());
        })
}

#[cfg(not(target_arch = "wasm32"))]
fn local(event: &FileDropEvent) -> Vec<LogFile> {
    let path = |uri: &String| url::Url::parse(uri).ok()?.to_file_path().ok();
    let paths = event.uris.iter().filter_map(path);
    paths.map(LogFile::Path).collect()
}

/// The browser gives the files themselves
#[cfg(target_arch = "wasm32")]
fn local(_: &FileDropEvent) -> Vec<LogFile> {
    Vec::new()
}

/// In the bar of the window: the log being read, and the way to stop it. Several have a notice
pub fn progress(tabs: &Rc<Tabs>) -> AnyElement {
    let (job, slow) = (tabs.opening.job, tabs.opening.slow);
    let tabs = tabs.clone();
    let is_one = move || job.with(|job| job.as_ref().is_some_and(|job| job.of == 1));
    let shown = computed(move || is_one() && slow.get());
    when(shown, move || {
        let says = move || {
            job.with(|job| job.as_ref().map(|job| format!("Reading {}", job.name)))
                .unwrap_or_default()
        };
        let tabs = tabs.clone();
        view()
            .flex_row()
            .items_center()
            .flex_none()
            .gap(px(4.0))
            .px(px(10.0))
            .window_drag(false)
            .child(small(move || SharedString::from(says())).max_w(px(260.0)))
            .child(icon_button(icons::CLOSE, "Stop", move || stop(&tabs)))
    })
    .into_element()
}

/// Over the window: where files are dropped, and what came of them
pub fn layer(tabs: &Rc<Tabs>) -> View {
    let (over, dialogs, of) = (tabs.opening.over, tabs.dialogs, tabs.clone());
    view()
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::BoxNone)
        .child(when(over, || {
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .pointer_events(PointerEvents::None)
                .border_2()
                .border_color(ACCENT)
                .bg(ACCENT.opacity(0.10))
                .child(
                    floating(view())
                        .px(px(22.0))
                        .py(px(14.0))
                        .child(text("Drop to open").font_weight(FontWeight::SEMIBOLD)),
                )
        }))
        // A dialog, which is over all of this, has them in it
        .child(when(move || !dialogs.shows(), move || notices(&of)))
}

/// What is told, at the bottom right
pub fn notices(tabs: &Rc<Tabs>) -> View {
    let shown = tabs.shown;
    // On a phone, over the buttons that play the flight
    let under = move || match is_phone() && shown.get().is_some() {
        true => height_on_phone(is_lying()) + safe_area().bottom.0,
        false => 0.0,
    };
    view()
        .absolute()
        .bottom(move || px(under() + 12.0))
        .right(px(12.0))
        .child(tabs.opening.notices.stack(tabs.dialogs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tally(of: usize, added: usize, known: usize, failed: usize) -> Tally {
        Tally {
            done: of,
            of,
            added,
            known,
            failed: vec!["why".to_owned(); failed],
        }
    }

    #[test]
    fn a_batch_says_what_it_gave() {
        let said = |tally: &Tally| summary(tally, false);
        assert_eq!(said(&tally(1, 1, 0, 0)), None);
        assert_eq!(said(&tally(3, 3, 0, 0)).unwrap(), "3 flights added".into());
        let mixed = (
            "1 flight added",
            "1 already in the library, 2 of 4 files failed",
        );
        assert_eq!(said(&tally(4, 1, 1, 2)).unwrap(), mixed.into());
        let stopped = summary(&tally(9, 2, 0, 0), true).unwrap();
        let said = Says::from(("Stopped", "2 flights added"));
        assert_eq!(stopped, said.tone(Tone::Gone));
    }
}
