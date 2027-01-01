//! Files made of flights: their log as it was imported, or a format a flight exports to. One goes
//! where the user says, several in a folder; the browser downloads them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dronerefly_flight_log::{Export, ExportFlight, Format};
use dronerefly_library::{FlightFile, FlightState, Form};
use dronerefly_model::Flight;
use dronerefly_session::Channels;
use nsh_core::element::Spawned;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::flight::Say;
use crate::flights::Entry;
use crate::held::{told, work};
use crate::icons;
use crate::list::count;
use crate::look::{self, Clicked, RADIUS, icon_button, small};
use crate::notices::{More, Says};
use crate::relief;
use crate::settings::settings;
use crate::sounds::Tone;
use crate::work::off_thread;

/// One made faster says nothing of it before its end
const SLOW: Duration = Duration::from_millis(250);

/// The kind of a table or of a curve
pub const CSV: Kind = ("CSV", "csv");

/// What a flight becomes
#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Log,
    Format(Format),
}

impl What {
    fn kind(self) -> Option<Kind> {
        match self {
            What::Log => None,
            What::Format(format) => Some((format.title(), format.id())),
        }
    }
}

pub struct Exporting {
    task: RefCell<Option<Spawned<()>>>,
    /// What is being made
    job: Signal<Option<String>>,
    slow: Signal<bool>,
    done: Cell<usize>,
}

impl Exporting {
    pub fn new() -> Exporting {
        Exporting {
            task: RefCell::default(),
            job: signal(None),
            slow: signal(false),
            done: Cell::new(0),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn is_busy(&self) -> bool {
        self.task.borrow().is_some()
    }

    fn end(&self) {
        self.task.take();
        self.job.set(None);
        self.slow.set(false);
    }
}

fn log(entry: &Entry) -> Option<&FlightFile> {
    entry.row.files.iter().find(|file| file.form == Form::Log)
}

/// Asks what these flights become
pub fn ask(tabs: &Rc<Tabs>, entries: Vec<Rc<Entry>>) {
    let title = match entries.as_slice() {
        [] => return,
        [entry] => format!("Export {}", entry.title),
        entries => format!("Export {}", count(entries.len())),
    };
    let logs = entries.iter().any(|entry| log(entry).is_some());
    // One that can't be read has only its log
    let ready = entries
        .iter()
        .any(|entry| entry.row.state == FlightState::Ready);
    let original = match entries.len() {
        1 => ("Original log", "As imported"),
        _ => ("Original logs", "As imported"),
    };
    let formats = Format::ALL.map(|format| (What::Format(format), format.title(), format.detail()));
    let choices: Vec<_> = (logs.then_some((What::Log, original.0, original.1)))
        .into_iter()
        .chain(formats.into_iter().filter(|_| ready))
        .collect();
    let (tabs, dialogs) = (tabs.clone(), tabs.dialogs);
    dialogs.show(title, 400.0, move || {
        let rows = choices.iter().map(|&(what, name, detail)| {
            let (tabs, entries) = (tabs.clone(), entries.clone());
            view()
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(RADIUS))
                .hover(|s| s.bg(look::hover()))
                .label(name)
                .on_click(move || {
                    dialogs.close();
                    start(&tabs, entries.clone(), what);
                })
                .child(text(name).font_weight(FontWeight::MEDIUM))
                .child(small(detail))
        });
        view()
            .px(px(8.0))
            .pb(px(10.0))
            .children(rows.collect::<Vec<_>>())
    });
}

fn start(tabs: &Rc<Tabs>, entries: Vec<Rc<Entry>>, what: What) {
    if tabs.exporting.task.borrow().is_some() {
        let says = (
            "An export is already in progress",
            "Wait for it to finish, or stop it.",
        );
        return tabs.opening.fail(says);
    }
    // Of the window, not of the dialog, which closes
    let task = tabs.owner.run(|| {
        let tabs = tabs.clone();
        spawn(async move {
            let said = match entries.as_slice() {
                [entry] => one(&tabs, entry, what).await,
                entries => several(&tabs, entries, what).await,
            }
            .unwrap_or_else(|why| Some((Says::from(why).tone(Tone::Failed), More::Nothing)));
            tabs.exporting.end();
            // Nothing when no place was chosen
            if let Some((says, more)) = said {
                tabs.opening.say(says, more);
            }
        })
    });
    *tabs.exporting.task.borrow_mut() = Some(task);
}

type Said = Result<Option<(Says, More)>, String>;

/// A kind of file, for the dialog that asks where it goes: its name, then its extension
pub type Kind = (&'static str, &'static str);

/// Writes a file where the user says, then tells it is `done`, or why it isn't
pub async fn save(
    say: &Say,
    done: &str,
    kind: Kind,
    name: &str,
    make: impl Future<Output = Result<Vec<u8>, String>>,
) {
    let saved: Said = async {
        let Some(place) = place::of_file(name, Some(kind)).await? else {
            return Ok(None);
        };
        let written = place::write(&place, name, make.await?).await?;
        let says = (done.to_owned(), written.name.clone());
        Ok(written.told(says.into()))
    }
    .await;
    match saved {
        Ok(Some((says, more))) => say(says, more),
        // No place was chosen
        Ok(None) => {}
        Err(why) => say(Says::from(why).tone(Tone::Failed), More::Nothing),
    }
}

/// Writes the rows and the columns of the table of a flight, in the units of its log
pub async fn table(say: &Say, entry: &Entry, flight: Arc<Flight>, export: Export) {
    let name = file_name(entry, What::Format(Format::Csv));
    let name = name.replace(".csv", " frames.csv");
    let made = async {
        let made = off_thread(move || flight.export(export).map_err(|error| error.message));
        let made = made
            .await
            .unwrap_or_else(|| Err("the export failed".to_owned()));
        made.map_err(|why| format!("Couldn't export the table: {why}."))
    };
    save(say, "Table exported", CSV, &name, made).await;
}

async fn one(tabs: &Rc<Tabs>, entry: &Rc<Entry>, what: What) -> Said {
    let name = file_name(entry, what);
    let Some(place) = place::of_file(&name, what.kind()).await? else {
        return Ok(None);
    };
    let late = working(tabs);
    tabs.exporting
        .job
        .set(Some(format!("Exporting {}", entry.title)));
    let made = make(tabs, entry, what).await;
    late.cancel();
    let written = place::write(&place, &name, made?).await?;
    let says = ("Flight exported", written.name.clone());
    Ok(written.told(says.into()))
}

async fn several(tabs: &Rc<Tabs>, entries: &[Rc<Entry>], what: What) -> Said {
    let Some(folder) = place::folder().await? else {
        return Ok(None);
    };
    let exporting = &tabs.exporting;
    exporting.done.set(0);
    let late = working(tabs);
    let (mut failed, mut last) = (Vec::new(), None);
    for (at, entry) in entries.iter().enumerate() {
        let says = format!("Exporting {} of {}", at + 1, entries.len());
        exporting.job.set(Some(says));
        let written = match make(tabs, entry, what).await {
            Ok(bytes) => place::write_new(&folder, &file_name(entry, what), bytes).await,
            Err(why) => Err(why),
        };
        match written {
            Ok(written) => {
                exporting.done.set(exporting.done.get() + 1);
                last = Some(written);
            }
            Err(why) => failed.push(why),
        }
    }
    late.cancel();
    let says = format!("{} exported", count(exporting.done.get()));
    if failed.is_empty() {
        return Ok(last.and_then(|last| last.told(says.into())));
    }
    let not = format!("{} failed", failed.len());
    let why = More::Reasons("Failed exports", failed);
    Ok(Some(((says, not).into(), why)))
}

/// Tells what is made once it takes a while
fn working(tabs: &Tabs) -> Spawned<()> {
    let slow = tabs.exporting.slow;
    set_timeout(SLOW, move || slow.set(true))
}

fn stop(tabs: &Tabs) {
    if let Some(task) = tabs.exporting.task.take() {
        task.cancel();
        tabs.exporting.end();
        let done: Says = match tabs.exporting.done.take() {
            0 => "Export stopped".into(),
            done => ("Export stopped", format!("{} exported", count(done))).into(),
        };
        tabs.owner
            .run(|| tabs.opening.say(done.tone(Tone::Gone), More::Nothing));
    }
}

/// Named after the log, else after the flight
fn file_name(entry: &Entry, what: What) -> String {
    let log = log(entry).and_then(|file| file.name.clone());
    let name = log.unwrap_or_else(|| format!("{}.log", entry.title));
    let name = match what {
        What::Log => name,
        What::Format(format) => format.file_name(&name),
    };
    safe_name(&name, "flight")
}

/// A name a file can have on every system
pub fn safe_name(name: &str, without: &str) -> String {
    let safe = |c: char| match c {
        '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
        c if c.is_control() => '-',
        c => c,
    };
    let name: String = name.chars().map(safe).collect();
    match name.trim().trim_matches('.') {
        "" => without.to_owned(),
        name => name.to_owned(),
    }
}

fn options(entry: &Entry, format: Format) -> Export {
    let settings = settings();
    Export {
        name: entry.row.name.clone(),
        serials: !settings.hide_serials.get_untracked(),
        images: !settings.no_images.get_untracked(),
        ..Export::new(format)
    }
}

/// Bytes of our own file of a flight, as it would be exported now
pub async fn refly_size(entry: &Entry, flight: Arc<Flight>) -> Option<u64> {
    let export = options(entry, Format::Refly);
    let made = off_thread(move || flight.export(export).map(|file| file.len() as u64));
    made.await?.ok()
}

/// What the file of a flight holds
async fn make(tabs: &Rc<Tabs>, entry: &Rc<Entry>, what: What) -> Result<Vec<u8>, String> {
    let title = &entry.title;
    let format = match what {
        What::Format(format) => format,
        What::Log => {
            let held = entry.home.as_ref().filter(|_| log(entry).is_some());
            let held =
                held.ok_or_else(|| format!("The original log of {title} isn't available."))?;
            let library = held
                .library()
                .map_err(|error| format!("{title}: {}", told(&error)))?;
            let id = entry.row.id.clone();
            let file = work(async move { library.content(&id, Form::Log).await }).await;
            let file = file.map_err(|error| format!("{title}: {}", told(&error)))?;
            return Ok(file.bytes);
        }
    };
    let flight = match entry.row.state {
        FlightState::Ready => flight(tabs, entry).await?,
        FlightState::Waiting => return Err(format!("{title} is encrypted.")),
        FlightState::Failed => return Err(format!("Couldn't read {title}.")),
    };
    let export = options(entry, format);
    // The heights over the ground, in the format that has every channel
    let ground = match format {
        Format::Csv => ground(tabs, entry, &flight).await,
        _ => None,
    };
    let make = move || {
        let channels = Channels {
            flight: &flight,
            ground: ground.as_deref(),
        };
        match channels.ground {
            Some(_) => channels.merged().export(export),
            None => flight.export(export),
        }
        .map_err(|error| error.message)
    };
    // The rows of a long flight take a while
    let made = off_thread(make).await;
    let made = made.unwrap_or_else(|| Err("the export failed.".to_owned()));
    made.map_err(|why| format!("{title}: {why}"))
}

async fn ground(tabs: &Tabs, entry: &Rc<Entry>, flight: &Arc<Flight>) -> Option<Arc<Flight>> {
    let known = tabs.open.with_untracked(|open| {
        let tab = open.iter().find(|tab| tab.entry.id == entry.id)?;
        tab.player.ground().cloned()
    });
    match known {
        Some(ground) => Some(ground),
        None => relief::under(flight).await,
    }
}

/// The flight of its tab if it is open, else read again
async fn flight(tabs: &Tabs, entry: &Rc<Entry>) -> Result<Arc<Flight>, String> {
    let open = tabs.open.with_untracked(|open| {
        let tab = open.iter().find(|tab| tab.entry.id == entry.id)?;
        Some(tab.player.flight.clone())
    });
    match (open, &entry.home) {
        (Some(flight), _) => Ok(flight),
        (None, Some(held)) => held.flight(&entry.row).await,
        (None, None) => Err(format!("{} is no longer available.", entry.title)),
    }
}

/// In the bar of the window: what is being made, and the way to stop it
pub fn progress(tabs: &Rc<Tabs>) -> AnyElement {
    let (job, slow) = (tabs.exporting.job, tabs.exporting.slow);
    let tabs = tabs.clone();
    let shown = computed(move || job.with(Option::is_some) && slow.get());
    when(shown, move || {
        let tabs = tabs.clone();
        view()
            .flex_row()
            .items_center()
            .flex_none()
            .gap(px(4.0))
            .px(px(10.0))
            .window_drag(false)
            .child(
                small(move || SharedString::from(job.get().unwrap_or_default())).max_w(px(260.0)),
            )
            .child(icon_button(icons::CLOSE, "Stop export", move || {
                stop(&tabs)
            }))
    })
    .into_element()
}

/// Where files go on a computer
#[cfg(not(target_arch = "wasm32"))]
mod place {
    use std::fs::{File, OpenOptions, remove_file};
    use std::io::{ErrorKind, Write};
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    use nsh_core::element::{blocking, reveal_path};
    use nsh_core::file_dialog::FileFilter;
    use nsh_core::prelude::*;

    use super::{Kind, More, Says};

    const SHOW: &str = if cfg!(target_os = "macos") {
        "Show in Finder"
    } else {
        "Show in folder"
    };

    pub struct Written {
        pub name: String,
        path: PathBuf,
    }

    impl Written {
        fn at(path: PathBuf) -> Written {
            let name = path.file_name().unwrap_or(path.as_os_str());
            let name = name.to_string_lossy().into_owned();
            Written { name, path }
        }

        /// What is said of it once written, with the way to it
        pub fn told(self, says: Says) -> Option<(Says, More)> {
            let path = self.path;
            let show = Rc::new(move || drop(reveal_path(path.clone())));
            Some((says, More::Act(SHOW, show)))
        }
    }

    pub async fn of_file(name: &str, kind: Option<Kind>) -> Result<Option<PathBuf>, String> {
        let dialog = file_dialog()
            .title("Export")
            .button_label("Export")
            .file_name(name);
        let dialog = match kind {
            None => dialog,
            Some((title, extension)) => dialog.filter(FileFilter::new(title, [extension])),
        };
        dialog.save_file().await
    }

    pub async fn folder() -> Result<Option<PathBuf>, String> {
        let dialog = file_dialog().title("Export to").button_label("Export");
        dialog.open_folder().await
    }

    /// Writes a file where the user said, over the one they agreed to replace
    pub async fn write(path: &Path, _: &str, bytes: Vec<u8>) -> Result<Written, String> {
        let path = path.to_owned();
        away(move || {
            let file = File::create(&path).map_err(|error| failed(&path, &error))?;
            fill(file, path, &bytes)
        })
        .await
    }

    /// Writes a file in a folder where nothing is replaced: a number follows a name already taken
    pub async fn write_new(folder: &Path, name: &str, bytes: Vec<u8>) -> Result<Written, String> {
        let (folder, name) = (folder.to_owned(), name.to_owned());
        away(move || {
            let (stem, extension) = match name.rsplit_once('.') {
                Some((stem, extension)) => (stem, format!(".{extension}")),
                None => (name.as_str(), String::new()),
            };
            let mut path = folder.join(&name);
            let mut number = 2;
            loop {
                let file = OpenOptions::new().write(true).create_new(true).open(&path);
                match file {
                    Ok(file) => return fill(file, path, &bytes),
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                        path = folder.join(format!("{stem} {number}{extension}"));
                        number += 1;
                    }
                    Err(error) => return Err(failed(&path, &error)),
                }
            }
        })
        .await
    }

    async fn away(
        write: impl FnOnce() -> Result<Written, String> + Send + 'static,
    ) -> Result<Written, String> {
        let written = blocking(write).await;
        written.unwrap_or_else(|_| Err("Couldn't save the file.".to_owned()))
    }

    fn fill(mut file: File, path: PathBuf, bytes: &[u8]) -> Result<Written, String> {
        if let Err(error) = file.write_all(bytes) {
            // Not half a file that looks whole
            let _ = remove_file(&path);
            return Err(failed(&path, &error));
        }
        Ok(Written::at(path))
    }

    fn failed(path: &Path, error: &std::io::Error) -> String {
        let name = path.file_name().unwrap_or(path.as_os_str());
        format!("Couldn't save {}: {error}.", name.to_string_lossy())
    }
}

/// The browser puts what it downloads where it is set to
#[cfg(target_arch = "wasm32")]
mod place {
    use std::time::Duration;

    use js_sys::{Array, Uint8Array};
    use nsh_core::prelude::*;
    use wasm_bindgen::{JsCast, JsValue};
    use web_sys::{Blob, HtmlAnchorElement, Url};

    use super::{Kind, More, Says};

    pub struct Written {
        pub name: String,
    }

    impl Written {
        /// Nothing: the browser may still ask where it goes, and shows its downloads itself
        pub fn told(self, _: Says) -> Option<(Says, More)> {
            None
        }
    }

    pub async fn of_file(_: &str, _: Option<Kind>) -> Result<Option<()>, String> {
        Ok(Some(()))
    }

    pub async fn folder() -> Result<Option<()>, String> {
        Ok(Some(()))
    }

    pub async fn write(_: &(), name: &str, bytes: Vec<u8>) -> Result<Written, String> {
        let url = give(name, &bytes).map_err(|_| format!("Couldn't download {name}."))?;
        // The browser lets go of those that come all at once, and reads each after the click
        timer(Duration::from_millis(200)).await;
        let _ = Url::revoke_object_url(&url);
        let name = name.to_owned();
        Ok(Written { name })
    }

    pub async fn write_new(folder: &(), name: &str, bytes: Vec<u8>) -> Result<Written, String> {
        write(folder, name, bytes).await
    }

    fn give(name: &str, bytes: &[u8]) -> Result<String, JsValue> {
        let blob = Blob::new_with_u8_array_sequence(&Array::of1(&Uint8Array::from(bytes).into()))?;
        let url = Url::create_object_url_with_blob(&blob)?;
        let document = web_sys::window().and_then(|window| window.document());
        let link = document.ok_or(JsValue::NULL)?.create_element("a")?;
        let link: HtmlAnchorElement = link.unchecked_into();
        link.set_href(&url);
        link.set_download(name);
        link.click();
        Ok(url)
    }
}

#[cfg(test)]
mod tests {
    use dronerefly_library::FlightRow;

    use super::*;

    #[test]
    fn a_file_is_named_after_the_log_else_after_the_flight() {
        let gpx = What::Format(Format::Gpx);
        let mut row = FlightRow {
            name: Some("Bay: 1/2".to_owned()),
            ..FlightRow::default()
        };
        assert_eq!(file_name(&Entry::new(1, row.clone()), gpx), "Bay- 1-2.gpx");
        row.files = vec![FlightFile {
            form: Form::Log,
            name: Some("DJI_1.txt".to_owned()),
            size: None,
            url: None,
        }];
        let entry = Entry::new(1, row);
        assert_eq!(file_name(&entry, gpx), "DJI_1.gpx");
        assert_eq!(file_name(&entry, What::Log), "DJI_1.txt");
        assert_eq!(safe_name(" .. ", "flight"), "flight");
    }
}
