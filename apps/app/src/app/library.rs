//! The app and its libraries: what is opened from them, what goes to them, and which is on the
//! screen, the library or the flight.

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::sync::Arc;

use dronerefly_flight_log::{KeychainProvider, Keychains, NoKeychains, Source};
use dronerefly_flight_views::internal::widgets::Tone;
use dronerefly_library::{FlightRow, Form};

use super::{Done, ViewerApp};
use crate::dialogs::settings::Page;
use crate::library::export::What;
use crate::library::{self, Action, Asked, Takes};
use crate::platform::files::{self, Given};

/// The flight of a library that a log is
#[derive(Clone, Debug)]
pub struct Origin {
    /// Which opening of a library it is of
    pub serial: u64,
    pub id: String,
    /// The flight, as it was when it was opened
    pub row: FlightRow,
    /// What the library calls it
    pub name: Option<String>,
    /// The keychains the library kept, for an encrypted log
    pub keychains: Option<Keychains>,
}

/// What the player shows, as the libraries know it
#[derive(Default)]
pub struct Playing {
    /// The log open, to add it to a library
    log: Option<Arc<Source>>,
    origin: Option<Origin>,
    /// The library was on the screen when the load that goes on started: it is again if that one
    /// fails
    from_library: bool,
    /// The log given to this load, to be added to the library once it is open
    given: Option<(u64, Source)>,
}

impl ViewerApp {
    /// Whether there is a library to go to. On the web, not before it has a flight: until then the
    /// app is what opens one.
    pub fn has_library(&self) -> bool {
        self.libraries.any() && (self.content.viewer.flight().is_some() || !self.libraries.is_new())
    }

    /// Whether the library is on the screen, rather than the flight
    pub fn shows_library(&self) -> bool {
        self.has_library() && self.libraries.shown && !self.libraries.on_a_phone()
    }

    /// Goes to the library as it was left, or to the flight when there is one
    pub fn show_library(&mut self, library: bool) {
        if library {
            let open = self.origin().map(|origin| origin.id.clone());
            self.libraries.back_from(open.as_deref());
        } else if self.content.viewer.flight().is_some() || self.loading.is_some() {
            self.libraries.keep_typed();
            self.libraries.shown = false;
            self.libraries.go_to_open();
        }
    }

    /// The flight of the library that is open, or being opened
    pub fn beside(&self) -> Option<&Origin> {
        let loading = self.loading.as_ref();
        let loading = loading.and_then(|loading| loading.origin.as_ref());
        let loading = loading.filter(|origin| origin.serial == self.libraries.serial());
        loading.or_else(|| self.origin())
    }

    /// Which one it is
    pub fn beside_id(&self) -> Option<String> {
        self.beside().map(|origin| origin.id.clone())
    }

    /// Whether a flight is being opened from the library, that isn't there yet
    pub fn comes_from_library(&self) -> bool {
        self.loading.is_some() && self.playing.from_library
    }

    /// Whether the flight that was read waits for its place to be there: its first frames are long,
    /// they would stop what slides
    pub(super) fn waits_for_its_place(&self) -> bool {
        self.comes_from_library()
            && !self.shows_library()
            && !self.libraries.on_a_phone()
            && self.desktop.slide.is_coming()
    }

    /// The flight of the library that plays
    pub fn origin(&self) -> Option<&Origin> {
        let origin = self.playing.origin.as_ref();
        origin.filter(|origin| origin.serial == self.libraries.serial())
    }

    /// What the library calls the flight that plays, the same in its list and in the player
    pub fn given_name(&self) -> Option<String> {
        let origin = self.playing.origin.as_ref()?;
        let row = (self.origin()).and_then(|origin| self.libraries.shelf()?.row(&origin.id));
        match row {
            Some(row) => Some(row.title()),
            None => origin.name.clone(),
        }
    }

    /// Asks where to save the log of the flight that plays, as it was given or imported
    pub fn export_log(&mut self) {
        if let Some(row) = self.origin().map(|origin| origin.row.clone()) {
            return self.libraries.export_rows(vec![row], What::Log);
        }
        let Some(log) = self.playing.log.clone() else {
            return;
        };
        // A server may give a flight file to play in place of the log
        let row = self.playing.origin.as_ref().map(|origin| &origin.row);
        let first = row.and_then(|row| row.files.iter().find(|file| file.form == Form::Log));
        if first.is_some_and(|first| first.name.as_ref() != Some(&log.name)) {
            let said = "Go back to the library of this flight to export its log.";
            return self.content.toast(said.to_owned(), Tone::Warning);
        }
        let name = files::safe_name(&log.name, "flight");
        let save = files::save_any(name, log.bytes.clone());
        self.jobs.spawn(async move { Done::Exported(save.await) });
    }

    /// Exports the flights chosen in the library when it is on the screen, else the one that plays
    #[cfg(target_os = "macos")]
    pub(super) fn export_shown(&mut self, what: What) {
        match (self.shows_library(), what) {
            (true, _) => {
                let chosen = self.libraries.chosen();
                self.libraries.act(Action::Export(chosen, what));
            }
            (false, What::Log) => self.export_log(),
            (false, What::Format(format)) => self.export(format),
        }
    }

    /// The key of the encrypted logs, for those of the libraries, or none
    pub(super) fn give_key(&mut self, keychains: Option<Arc<dyn KeychainProvider>>) {
        let keychains = keychains.unwrap_or_else(|| Arc::new(NoKeychains));
        self.libraries.set_key(keychains);
    }

    /// A log is being opened: it shows in the player
    pub(super) fn leave_library(&mut self) {
        if std::mem::take(&mut self.libraries.shown) {
            self.libraries.keep_typed();
            self.libraries.go_to_open();
            self.playing.from_library = true;
        }
    }

    /// A log is open in the player
    pub(super) fn plays(&mut self, log: Source, origin: Option<Origin>) {
        self.playing.log = Some(Arc::new(log));
        self.playing.origin = origin;
        self.playing.from_library = false;
        self.libraries.forget_log();
    }

    /// Whether what is opened goes to a library. A phone only plays: on the web, no library is shown
    /// there.
    fn keeps(&self) -> bool {
        let page = cfg!(target_arch = "wasm32") || self.libraries.is_in_memory();
        self.libraries.any() && !(page && self.libraries.on_a_phone())
    }

    /// A log was given to be opened: it goes to the library first, and plays from there
    pub(super) fn given(&mut self, load: Option<u64>, source: Source) {
        if crate::workspaces::file::is_named(&source.name) || !self.keeps() {
            return self.open(source);
        }
        let step = "Adding to the library";
        let load = load.unwrap_or_else(|| self.start_loading(Some(source.name.clone()), step));
        self.at_step(step);
        self.playing.given = Some((load, source));
    }

    fn add_given(&mut self) {
        if self.libraries.asks_where() {
            return;
        }
        let Some((load, source)) = self.playing.given.take() else {
            return;
        };
        if !self.is_loading(load) {
            return;
        }
        match self.libraries.takes() {
            Takes::Now => self.libraries.add(load, source),
            Takes::Soon => self.playing.given = Some((load, source)),
            Takes::No(why) => self.libraries.look_then_ask(load, source, why),
        }
    }

    /// Between two frames
    pub(super) fn library_logic(&mut self) {
        self.libraries.exports = library::Exports {
            serials: !self.content.viewer.settings().hide_serials,
            images: self.content.export_images,
        };
        self.libraries.logic();
        self.add_given();
        if let (Some(log), None) = (&self.playing.log, self.origin()) {
            self.libraries.look_for(&log.clone());
        }
        if let Some((handle, row)) = self.libraries.first_to_play() {
            // Unless another was opened in the meantime
            if self.loading.is_none() && self.content.viewer.flight().is_none() {
                self.libraries.column = Some(true);
                self.open_flight(handle, row);
            }
        }
        for asked in std::mem::take(&mut self.libraries.asked) {
            self.library_asked(asked);
        }
        // A load that ended without a flight goes back to where it started, and there is nothing
        // to see in a player without one
        let loads = self.loading.is_some() || self.waiting.is_some();
        let nothing = self.content.viewer.flight().is_none();
        if self.libraries.any() && !loads && (self.playing.from_library || nothing) {
            self.playing.from_library = false;
            self.libraries.shown = true;
        }
    }

    pub fn library_actions(&mut self, actions: Vec<Action>) {
        for action in actions {
            self.libraries.act(action);
        }
    }

    fn library_asked(&mut self, asked: Asked) {
        match asked {
            Asked::Open(handle, row) => self.open_flight(handle, row),
            Asked::Added(load, ..) | Asked::Refused(load, _) | Asked::Waits(load, _)
                if !self.is_loading(load) => {}
            Asked::Added(load, serial, handle, row) => {
                // The one that is open was given again
                if self
                    .playing
                    .origin
                    .as_ref()
                    .is_some_and(|o| o.serial == serial && o.id == row.id)
                {
                    self.loading = None;
                    self.playing.from_library = false;
                    return self.show_library(false);
                }
                self.read_flight(load, serial, handle, *row);
            }
            Asked::Refused(_, why) => {
                self.loading = None;
                self.open_failed = Some(why);
            }
            Asked::Waits(load, log) => self.playing.given = Some((load, log)),
            Asked::Nowhere => {
                if self.playing.given.take().is_some() {
                    self.loading = None;
                }
            }
            Asked::Toast(message, tone) => self.content.toast(message, tone),
            Asked::Trashed(ids) => self.content.toast_trashed(ids),
            Asked::Known(row) => {
                self.playing.origin = Some(Origin {
                    serial: self.libraries.serial(),
                    name: Some(library::title(&row)),
                    id: row.id.clone(),
                    row,
                    keychains: None,
                });
            }
            Asked::KeyPage => {
                self.settings.page = Page::Key;
                self.open_settings();
            }
            Asked::LibrariesPage => {
                self.settings.page = Page::Libraries;
                self.open_settings();
            }
            Asked::ShowLibrary => self.show_library(true),
            Asked::Save => self.save_now = true,
        }
    }

    /// Opens one file in the player
    fn open_file(&mut self, file: Given) {
        #[cfg(target_arch = "wasm32")]
        if let Given::Linked(link) = file {
            return self.open_link(link);
        }
        let id = self.start_loading(Some(file.name()), "Reading the file");
        self.jobs
            .spawn(async move { Done::Read(id, file.read().await) });
    }

    /// The address of the page follows what was opened, by its own address when it has one. The
    /// session keeps those of all its flights; without it, there is only one.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn show_link(&mut self, link: Option<&str>, origin: Option<&Origin>) {
        let keeps = self.keeps();
        // Those of a server aren't in the address of the page
        if keeps && !self.libraries.is_in_memory() {
            return;
        }
        match link {
            Some(link) => {
                if let Some(origin) = origin {
                    self.libraries.link(link, &origin.id);
                }
                files::show_link(link, keeps);
            }
            None if !keeps => files::drop_links(|_| true),
            None => {}
        }
    }

    /// Opens the logs that the address of the page links to. The first plays, the others go
    /// to the list beside it.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn open_linked(&mut self) {
        // The page of a server plays what is in its libraries
        if self.libraries.served_by().is_some() {
            return;
        }
        let (links, wrong) = files::linked();
        if !wrong.is_empty() {
            let said = match &wrong[..] {
                [one] => format!("{one} isn't the web address of a log."),
                all => format!("These aren't web addresses of logs: {}.", all.join(", ")),
            };
            self.open_failed = Some(crate::flights::Failed::Other(said));
        }
        let links: Vec<_> = links.into_iter().map(Given::Linked).collect();
        if !links.is_empty() {
            self.libraries.go_to_session();
        }
        match links.len() {
            0 => {}
            2.. if self.keeps() => self.libraries.import_and_play(links),
            _ => self.open_files(links, false),
        }
    }

    /// Opens a flight of the library in the player
    fn open_flight(&mut self, handle: library::Handle, row: FlightRow) {
        // Already there
        if self.origin().is_some_and(|origin| origin.id == row.id) {
            self.show_library(false);
            return;
        }
        let id = self.start_loading(None, "");
        self.read_flight(id, self.libraries.serial(), handle, row);
    }

    /// The load goes on with a flight of the library, of this opening
    fn read_flight(&mut self, load: u64, serial: u64, handle: library::Handle, row: FlightRow) {
        let title = library::title(&row);
        if let Some(loading) = &mut self.loading {
            loading.origin = Some(Origin {
                serial,
                id: row.id.clone(),
                row: row.clone(),
                name: Some(title.clone()),
                keychains: None,
            });
            loading.name = Some(title);
            loading.step = "Reading the file";
        }
        self.jobs
            .spawn(async move { Done::FromLibrary(load, library::content(&handle, &row).await) });
    }

    /// Opens a file of this computer in the player
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_path(&mut self, path: PathBuf) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let id = self.start_loading(name, "Reading the file");
        let read = files::read(path);
        self.jobs.spawn(async move { Done::Read(id, read.await) });
    }

    /// The system asks to open these files: one plays, several are only added to the library
    #[cfg(target_os = "macos")]
    pub(super) fn open_given(&mut self, mut files: Vec<PathBuf>) {
        match files.len() {
            0 => {}
            2.. if self.libraries.any() => self.libraries.import(files),
            _ => self.open_path(files.remove(0)),
        }
    }

    /// Files dropped or chosen go to the library. A single one plays too, but when it is dropped on
    /// the library.
    pub(super) fn open_files(&mut self, mut files: Vec<Given>, dropped: bool) {
        let workspace = files
            .iter()
            .any(|file| crate::workspaces::file::is_named(&file.name()));
        if let Some(why) = self.libraries.refuses_logs().filter(|_| !workspace) {
            return self.content.toast(why.into(), Tone::Neutral);
        }
        let several = files.len() > 1;
        let alone = !several && files.iter().all(|file| !file.is_folder());
        let plays = alone && !(dropped && self.shows_library());
        if self.keeps() && !workspace && !plays {
            return self.libraries.import(files);
        }
        if files.is_empty() {
            return;
        }
        self.open_file(files.remove(0));
        if several {
            self.content.toast(
                "One flight at a time: the first file is opened.".into(),
                Tone::Neutral,
            );
        }
    }
}
