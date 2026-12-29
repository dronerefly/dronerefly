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

use crate::app::why_waiting;
use crate::app::{BAR, Tabs};
use crate::held::Held;
use crate::icons::{self, icon};
use crate::list::count;
use crate::look::{self, ACCENT, Clicked, FONT, INK, PANEL, icon_button, line, small};
use crate::shelf::State;

/// A log read faster says nothing of it
const SLOW: Duration = Duration::from_millis(250);
/// How long a notice stays
const STAYS: Duration = Duration::from_secs(8);

/// A file to open
pub enum LogFile {
    #[cfg(not(target_arch = "wasm32"))]
    Path(std::path::PathBuf),
    Picked(PickedFile),
    /// A flight that comes with the app, and its name
    Example(&'static str, &'static [u8]),
}

impl LogFile {
    fn name(&self) -> String {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            LogFile::Path(path) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                name.to_string_lossy().into_owned()
            }
            LogFile::Picked(file) => file.name.clone(),
            LogFile::Example(name, _) => format!("{name}.refly"),
        }
    }

    async fn flight(self) -> Result<NewFlight, String> {
        let name = self.name();
        let called = match &self {
            LogFile::Example(name, _) => Some((*name).to_owned()),
            _ => None,
        };
        let bytes = self.bytes(&name).await?;
        Ok(NewFlight {
            name: called,
            ..NewFlight::new(name, bytes)
        })
    }

    async fn bytes(self, name: &str) -> Result<Vec<u8>, String> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            LogFile::Path(path) => {
                let read = nsh_core::element::blocking(move || std::fs::read(path)).await;
                match read {
                    Ok(Ok(bytes)) => Ok(bytes),
                    Ok(Err(error)) => Err(format!("{name} can't be opened: {error}.")),
                    Err(_) => Err(format!("{name} can't be opened.")),
                }
            }
            LogFile::Picked(file) if file.status == PickedStatus::TooLarge => {
                Err(format!("{name} is too large to be opened here."))
            }
            LogFile::Picked(file) => Ok(file.data.bytes().to_vec()),
            LogFile::Example(_, bytes) => Ok(bytes.to_vec()),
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

#[derive(Clone)]
struct Notice {
    id: usize,
    says: String,
    more: More,
}

impl PartialEq for Notice {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// What a notice offers
#[derive(Clone)]
pub enum More {
    Nothing,
    /// Shows what failed and why, under a title
    Reasons(&'static str, Vec<String>),
    Act(&'static str, Rc<dyn Fn()>),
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
    /// Files are dragged over the window
    over: Signal<bool>,
    notices: Signal<Vec<Notice>>,
    told: Cell<usize>,
}

impl Opening {
    /// Its progress shows at the end of the tabs
    fn is_shown(&self) -> bool {
        self.job.with(Option::is_some) && self.slow.get()
    }

    pub fn new() -> Self {
        Opening {
            waiting: RefCell::default(),
            tally: RefCell::default(),
            task: RefCell::default(),
            job: signal(None),
            slow: signal(false),
            over: signal(false),
            notices: signal(Vec::new()),
            told: Cell::new(0),
        }
    }

    pub fn say(&self, says: impl Into<String>, more: More) {
        let says = says.into();
        let id = self.told.replace(self.told.get() + 1);
        let notices = self.notices;
        notices.update(|notices| notices.push(Notice { id, says, more }));
        spawn(async move {
            timer(STAYS).await;
            notices.update(|notices| notices.retain(|notice| notice.id != id));
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn is_busy(&self) -> bool {
        self.task.borrow().is_some()
    }

    /// Says what the batch gave, when its flights don't
    fn end(&self, stopped: bool) {
        self.task.take();
        self.job.set(None);
        self.slow.set(false);
        self.waiting.take();
        let mut tally = self.tally.take();
        if tally.failed.len() == 1 && tally.of == 1 {
            return self.say(tally.failed.remove(0), More::Nothing);
        }
        if let Some(says) = summary(&tally, stopped) {
            let more = match tally.failed.is_empty() {
                true => More::Nothing,
                false => More::Reasons("Not opened", tally.failed),
            };
            self.say(says, more);
        }
    }
}

fn summary(tally: &Tally, stopped: bool) -> Option<String> {
    let mut parts = Vec::new();
    if tally.added > 0 || stopped {
        parts.push(format!("{} added", count(tally.added)));
    }
    if tally.known > 0 {
        parts.push(format!("{} already here", tally.known));
    }
    if !tally.failed.is_empty() {
        let failed = tally.failed.len();
        parts.push(format!("{failed} of {} files not opened", tally.of));
    }
    let said = parts.join(", ");
    match stopped {
        true => Some(format!("Stopped: {said}")),
        // One log just shows its flight
        false => (tally.of > 1).then_some(said),
    }
}

/// Opens files: one shows its flight, several join the list
pub fn open(tabs: &Rc<Tabs>, files: Vec<LogFile>) {
    if files.is_empty() {
        return;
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
    if opening.task.borrow().is_some() {
        return;
    }
    // Of the window, not of the button pressed
    let task = tabs.owner.run(|| {
        let tabs = tabs.clone();
        let slow = opening.slow;
        spawn(async move {
            let late = spawn(async move {
                timer(SLOW).await;
                slow.set(true);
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
        let example = matches!(file, LogFile::Example(..));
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
        let Some(held) = home_of(tabs, home).await else {
            let name = tabs.shelf.name.get_untracked();
            let why = format!("{name} isn't open: nothing can be added to it.");
            opening.waiting.take();
            opening.tally.replace(Tally {
                of: 1,
                failed: vec![why],
                ..Tally::default()
            });
            return;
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
        if added.row().state == FlightState::Ready {
            match &added {
                Added::New(_) | Added::Restored(_) => tally.added += 1,
                Added::AlreadyThere(_) => tally.known += 1,
            }
        }
        match added.row().state {
            FlightState::Ready if tally.of == 1 => {
                drop(tally);
                if example && matches!(added, Added::New(_)) {
                    let library = tabs.shelf.name.get_untracked();
                    opening.say(format!("Example added to {library}"), More::Nothing);
                }
                let entry = tabs.shelf.entry(Some(&held), added.row().clone());
                match flight {
                    Some(flight) => tabs.show_flight(&entry, &flight, true),
                    None => tabs.open(&entry, true),
                }
            }
            FlightState::Ready => {}
            // In the list all the same, to be read later
            FlightState::Waiting if tally.of == 1 => {
                drop(tally);
                tabs.tell_waiting(added.row(), &name);
            }
            FlightState::Waiting => tally.failed.push(why_waiting(added.row(), &name)),
            FlightState::Failed => {
                let why = added.row().error.clone();
                tally
                    .failed
                    .push(why.unwrap_or(format!("{name} can't be read.")));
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
pub fn pick(tabs: &Rc<Tabs>) {
    let opened = tabs.clone();
    #[cfg(not(target_arch = "wasm32"))]
    let task = async move {
        let picked = file_dialog().title("Add logs").open_files().await;
        match picked {
            Ok(paths) => open(&opened, paths.into_iter().map(LogFile::Path).collect()),
            Err(why) => opened.opening.say(why, More::Nothing),
        }
    };
    #[cfg(target_arch = "wasm32")]
    let task = async move {
        let request = nsh_core::picker::FilePickRequest::new(true, 0);
        let picked = nsh_core::element::pick_files(request).await;
        open(&opened, picked.into_iter().map(LogFile::Picked).collect());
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

/// In the bar of the window: what is being read, and the way to stop it
pub fn progress(tabs: &Rc<Tabs>) -> AnyElement {
    let (job, slow) = (tabs.opening.job, tabs.opening.slow);
    let tabs = tabs.clone();
    let shown = computed(move || job.with(Option::is_some) && slow.get());
    when(shown, move || {
        let says = move || {
            job.get().map_or(String::new(), |job| match job.of {
                1 => format!("Reading {}", job.name),
                of => format!("Reading {} of {of}", job.at),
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
            .child(small(move || SharedString::from(says())).max_w(px(260.0)))
            .child(icon_button(icons::CLOSE, "Stop", move || stop(&tabs)))
    })
    .into_element()
}

/// Over the window: where files are dropped, and what came of them
pub fn layer(tabs: &Rc<Tabs>) -> View {
    let (over, notices) = (tabs.opening.over, tabs.opening.notices);
    let dialogs = tabs.dialogs;
    let of = tabs.clone();
    let works = computed(move || {
        let works = of.opening.is_shown() || of.exporting.is_shown();
        #[cfg(not(target_arch = "wasm32"))]
        let works = works || of.upkeep.is_shown();
        works
    });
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
                    card()
                        .px(px(22.0))
                        .py(px(14.0))
                        .child(text("Drop to open").font_weight(FontWeight::SEMIBOLD)),
                )
        }))
        .child(
            view()
                .absolute()
                // Under the bar of the window, or under the progress of a work, which can be stopped
                .top(move || match works.get() {
                    true => px(BAR + 48.0),
                    false => px(BAR + 8.0),
                })
                .right(px(12.0))
                .items_end()
                .gap(px(6.0))
                .pointer_events(PointerEvents::BoxNone)
                .child(each(
                    move || notices.get(),
                    |notice| notice.id,
                    move |notice, _| {
                        let Notice { id, says, more } = notice.get_untracked();
                        let gone = move || notices.update(|notices| notices.retain(|n| n.id != id));
                        let offer = match more {
                            More::Nothing => None,
                            More::Reasons(title, reasons) => {
                                let show: Rc<dyn Fn()> = Rc::new(move || {
                                    let files = reasons.clone();
                                    dialogs.show(title, 460.0, move || why(&files));
                                });
                                Some(("Show", "Show why", show))
                            }
                            More::Act(name, act) => Some((name, name, act)),
                        };
                        card()
                            .flex_row()
                            .items_center()
                            .max_w(px(520.0))
                            .pl(px(14.0))
                            .pr(px(6.0))
                            .py(px(5.0))
                            .gap(px(10.0))
                            .test_id("notice")
                            .child(text(says).flex_shrink_1())
                            .children(offer.map(|(name, label, press)| {
                                view()
                                    .flex_none()
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(look::RADIUS))
                                    .hover(|s| s.bg(look::hover()))
                                    .label(label)
                                    .on_click(move || {
                                        gone();
                                        press();
                                    })
                                    .child(text(name).text_color(ACCENT))
                            }))
                            .child(icon_button(icons::CLOSE, "Dismiss", gone))
                    },
                )),
        )
}

fn card() -> View {
    view()
        .rounded(px(8.0))
        .bg(PANEL)
        .border_1()
        .border_color(line())
        .shadow_lg()
        .font_family(FONT)
        .text_size(px(13.0))
        .line_height(px(18.0))
        .text_color(INK)
}

fn why(files: &[String]) -> View {
    let rows = files.iter().map(|why| {
        view()
            .flex_row()
            .gap(px(10.0))
            .py(px(7.0))
            .child(
                icon(icons::WARNING)
                    .size(px(16.0))
                    .text_color(look::WARNING),
            )
            .child(text(why.clone()).flex_1())
    });
    view().px(px(20.0)).pb(px(16.0)).child(
        scroll()
            .max_h(px(420.0))
            .child(view().children(rows.collect::<Vec<_>>())),
    )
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
        assert_eq!(said(&tally(3, 3, 0, 0)).unwrap(), "3 flights added");
        let mixed = "1 flight added, 1 already here, 2 of 4 files not opened";
        assert_eq!(said(&tally(4, 1, 1, 2)).unwrap(), mixed);
        let stopped = summary(&tally(9, 2, 0, 0), true).unwrap();
        assert_eq!(stopped, "Stopped: 2 flights added");
    }
}
