//! The app around the viewer: the DJI key, the files, its jobs and what happens
//! between frames. Drawing is in `shell.rs`.

#[cfg(not(target_arch = "wasm32"))]
mod launch;
#[cfg(not(target_arch = "wasm32"))]
mod library;
#[cfg(not(target_arch = "wasm32"))]
mod screenshot;

use std::sync::Arc;

use dronerefly_flight_log::{DjiApi, Export, Format, KeychainProvider, NoKeychains, Source};
use dronerefly_flight_views::internal::{
    jobs::{Ended, Jobs},
    widgets::Tone,
};
use dronerefly_flight_views::Event;

use crate::content::{Content, State};
use crate::dialogs::settings::{Action, KeyState, Settings};
use crate::flights::Failed;
use crate::platform::files;
use crate::platform::key::{self, Key};
use crate::workspaces::Action as WorkspaceAction;
use crate::{flights, shell};

#[cfg(not(target_arch = "wasm32"))]
pub use screenshot::screenshot_window;

/// What a job brings back
pub enum Done {
    /// The file picker closed, with a file or not
    Picked(Option<Source>),
    /// A dropped file, or one given at launch or by the page's address, was read, for the load of this id
    Read(u64, Result<Source, String>),
    /// A log was imported, or not, for the load of this id
    Opened(u64, Source, Result<flights::Opened, Failed>),
    /// The log of a flight of the library was read, with its keychains, for the load of this id
    #[cfg(not(target_arch = "wasm32"))]
    FromLibrary(
        u64,
        Result<(Source, Option<dronerefly_flight_log::Keychains>), String>,
    ),
    KeyLoaded(Result<Option<Key>, String>),
    /// What DJI said of a key typed, before it is kept
    KeyChecked(String, key::Check),
    /// The key kept, with why it couldn't be checked, or why it wasn't kept
    KeySaved(Result<Key, String>, Option<String>),
    KeyRemoved(Result<(), String>),
    /// An export was made, to save under this name
    Made(Format, String, Result<Vec<u8>, String>),
    /// An export was saved, under this name, or its dialog closed
    Exported(Result<Option<String>, String>),
    /// Files of curves were picked for the spectrum analyser, none if its dialog closed
    Curves(Vec<(String, String)>),
    /// The file of a workspace was picked, none if its dialog closed
    Workspace(Option<Vec<u8>>),
    /// A tile came with a Mapbox token, or why not
    TokenChecked(String, Result<(), String>),
}

/// A log being opened: its file, once known, and the step it is at
#[derive(Clone, Debug)]
pub struct Loading {
    pub id: u64,
    pub name: Option<String>,
    pub step: &'static str,
    /// Its web address, for a log opened by it
    #[cfg(target_arch = "wasm32")]
    pub link: Option<String>,
    /// The flight of the library it is of
    #[cfg(not(target_arch = "wasm32"))]
    pub origin: Option<library::Origin>,
}

/// Where the viewer's state is saved
const STATE_KEY: &str = "viewer";
/// The Mapbox token set in the settings, whose imagery the map shows in place of the viewer's own
const MAPBOX_KEY: &str = "mapbox_token";
/// What the token is used for
const LAYERS_KEY: &str = "mapbox_layers";
/// Where the libraries of flights are
#[cfg(not(target_arch = "wasm32"))]
const LIBRARIES_KEY: &str = "libraries";

/// The shortcuts, with ⌘ on macOS and Ctrl elsewhere; tooltips name them with
/// [`shortcut_tip`], in the system's way
pub const OPEN: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::O);
/// Opens a log by its web address
#[cfg(target_arch = "wasm32")]
pub const OPEN_URL: egui::KeyboardShortcut = egui::KeyboardShortcut::new(
    egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
    egui::Key::L,
);
/// Adds logs to the library
#[cfg(not(target_arch = "wasm32"))]
pub const IMPORT: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::I);
/// From the flight to the library, and back
#[cfg(not(target_arch = "wasm32"))]
pub const LIBRARY: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::L);
/// Searches the flights of the library
#[cfg(not(target_arch = "wasm32"))]
pub const FIND: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::F);
/// The usual shortcut of an app's settings
pub const SETTINGS: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Comma);

pub struct ViewerApp {
    /// The open flight's viewer and the workspaces its views are in
    pub content: Content,
    /// What goes on in each of the two ways it is laid out
    pub desktop: crate::desktop::Desktop,
    pub phone: crate::phone::Phone,
    /// The libraries of flights, and the one open
    #[cfg(not(target_arch = "wasm32"))]
    pub libraries: crate::library::Libraries,
    /// The log that plays, as they know it
    #[cfg(not(target_arch = "wasm32"))]
    pub playing: library::Playing,
    /// The top bar as the window's title bar
    pub title_bar: crate::platform::window::TitleBar,
    /// What runs now, shown in the top bar: an export
    pub activity: Option<String>,
    /// The log being opened, shown over the empty state or in the top bar
    pub loading: Option<Loading>,
    /// The id of the last load: a load cancelled or replaced is let finish, and its end ignored
    loads: u64,
    pub key: KeyState,
    pub settings: Settings,
    pub about: crate::dialogs::about::About,
    /// What draws the app, for the about window
    pub renderer: String,
    /// Where the keys of the encrypted logs come from
    keychains: Arc<dyn KeychainProvider>,
    /// A log opened without its keys: it opens again once a key is set
    waiting: Option<Source>,
    /// Whether the log being opened was asked for before a key was set
    opening_without_key: bool,
    /// The dialog of the log that waits: why, or none when no key is set
    pub key_needed: Option<Option<String>>,
    /// The dialog that asks for the web address of a log
    #[cfg(target_arch = "wasm32")]
    pub open_url: crate::dialogs::open_url::OpenUrl,
    /// The flights to try the app with, while none is open
    #[cfg(target_arch = "wasm32")]
    pub examples: crate::examples::Examples,
    /// Why the last log didn't open, in a dialog until read
    pub open_failed: Option<Failed>,
    jobs: Jobs<Done>,
    /// Where to put the playhead once the flight is open
    open_at: Option<f64>,
    /// The image to show large once a flight is open, by its place in the snapshots
    open_snapshot: Option<usize>,
    /// The file name of the open flight's log
    flight_name: Option<String>,
    /// The window's title, set when it changes
    window_title: String,
    /// A setting was chosen: saved at the end of this frame rather than at the next autosave,
    /// which a quit without the app's own (a kill, Ctrl-C) would never reach
    save_now: bool,
    #[cfg(not(target_arch = "wasm32"))]
    screenshot: Option<screenshot::Screenshot>,
    /// The app's menu in the menu bar, which has the shortcuts
    #[cfg(target_os = "macos")]
    menu: Option<crate::platform::menu::NativeMenu>,
}

/// What the app kept under `key` between launches
fn stored<T: serde::de::DeserializeOwned>(
    cc: &eframe::CreationContext<'_>,
    key: &str,
) -> Option<T> {
    cc.storage
        .and_then(|storage| eframe::get_value(storage, key))
}

impl ViewerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // What was chosen and kept between launches
        let state = stored::<State>(cc, STATE_KEY).unwrap_or_default();
        #[cfg(not(target_arch = "wasm32"))]
        let state = launch::state(state);
        let mapbox = stored::<Option<String>>(cc, MAPBOX_KEY).flatten();
        let layers = stored(cc, LAYERS_KEY).unwrap_or_default();
        #[cfg(not(target_arch = "wasm32"))]
        let layers = launch::layers(layers);
        // The token kept, shown in its field: it is public
        let settings = Settings {
            token_draft: mapbox.clone().unwrap_or_default(),
            mapbox,
            layers,
            ..Settings::default()
        };
        let map = settings.map_sources();
        #[cfg(not(target_arch = "wasm32"))]
        let map = launch::map(map, settings.layers);
        // The 3D scene draws with wgpu, which eframe always uses here
        dronerefly_flight_views::install_map_renderer(cc.wgpu_render_state.as_ref());
        #[cfg(not(target_arch = "wasm32"))]
        let sources = map.clone();
        let mut app = ViewerApp {
            content: Content::new(&cc.egui_ctx, state, map),
            desktop: crate::desktop::Desktop::default(),
            phone: crate::phone::Phone::default(),
            #[cfg(not(target_arch = "wasm32"))]
            libraries: launch::libraries(&cc.egui_ctx, || {
                stored(cc, LIBRARIES_KEY).unwrap_or_default()
            }),
            #[cfg(not(target_arch = "wasm32"))]
            playing: library::Playing::default(),
            activity: None,
            loading: None,
            loads: 0,
            key: KeyState::Loading,
            settings,
            about: Default::default(),
            renderer: crate::dialogs::about::renderer(cc.wgpu_render_state.as_ref()),
            keychains: key::first_keychains(),
            waiting: None,
            opening_without_key: false,
            title_bar: crate::platform::window::TitleBar::default(),
            key_needed: None,
            #[cfg(target_arch = "wasm32")]
            open_url: Default::default(),
            #[cfg(target_arch = "wasm32")]
            examples: crate::examples::Examples::new(&cc.egui_ctx),
            open_failed: None,
            jobs: Jobs::new(&cc.egui_ctx),
            open_at: None,
            open_snapshot: None,
            flight_name: None,
            window_title: String::new(),
            save_now: false,
            #[cfg(not(target_arch = "wasm32"))]
            screenshot: None,
            #[cfg(target_os = "macos")]
            menu: crate::platform::menu::NativeMenu::install(&cc.egui_ctx),
        };
        #[cfg(not(target_arch = "wasm32"))]
        app.libraries.atlas.set_sources(sources);
        #[cfg(not(target_arch = "wasm32"))]
        app.launch_options();
        #[cfg(not(target_arch = "wasm32"))]
        if app.screenshot.is_some() {
            app.jobs
                .spawn(async { Done::KeyLoaded(key::load_from_environment().await) });
            return app;
        }
        #[cfg(target_arch = "wasm32")]
        app.open_linked();
        if key::OWN {
            app.jobs.spawn(async { Done::KeyLoaded(key::load().await) });
        }
        app
    }

    /// Gives up the log that waited for its keys
    pub fn cancel_waiting(&mut self) {
        self.key_needed = None;
        self.waiting = None;
    }

    /// Opens the settings
    pub fn open_settings(&mut self) {
        self.settings.open = true;
    }

    /// What the settings window asked for
    pub fn settings_action(&mut self, action: Action) {
        match action {
            Action::Save(value) => {
                self.settings.key_checking = true;
                self.settings.key_problem = None;
                self.jobs.spawn(async move {
                    let checked = key::check(&value).await;
                    Done::KeyChecked(value, checked)
                });
            }
            Action::Remove => self
                .jobs
                .spawn(async { Done::KeyRemoved(key::remove().await) }),
            Action::ResetWorkspaces => {
                self.content.reset_workspaces();
                self.save_now = true;
            }
            Action::CheckToken(token) => {
                self.settings.checking = true;
                self.settings.problem = None;
                self.jobs.spawn(async move {
                    let checked = crate::dialogs::settings::check(&token).await;
                    Done::TokenChecked(token, checked)
                });
            }
            Action::RemoveToken => {
                self.settings.token_draft.clear();
                self.set_mapbox(None);
            }
            Action::ChooseLayers => self.show_sources(),
            #[cfg(not(target_arch = "wasm32"))]
            Action::Libraries(actions) => self.library_actions(actions),
        }
    }

    /// The Mapbox token kept, or none: the map is Mapbox's, or the viewer's own
    fn set_mapbox(&mut self, token: Option<String>) {
        self.settings.mapbox = token;
        self.show_sources();
    }

    /// The map from the tiles the settings tell
    fn show_sources(&mut self) {
        let sources = self.settings.map_sources();
        #[cfg(not(target_arch = "wasm32"))]
        self.libraries.atlas.set_sources(sources.clone());
        self.content.viewer.set_map_imagery(sources.imagery);
        self.content.viewer.set_map_vector(sources.vector);
        self.content.viewer.set_map_tree_tiles(sources.trees);
        self.save_now = true;
    }

    /// No key was found: the log that waited for it asks for one
    fn no_key(&mut self, key: KeyState) {
        self.key = key;
        #[cfg(not(target_arch = "wasm32"))]
        self.give_key(None);
        if self.waiting.is_some() {
            self.loading = None;
            self.key_needed = Some(None);
        }
    }

    /// Reads the encrypted logs with the key, then opens again the log that waited for it
    fn use_key(&mut self, key: Key) {
        self.key = KeyState::Set(key.stored);
        let api = DjiApi::new(key.value).with_endpoint(key::ENDPOINT);
        self.keychains = Arc::new(api);
        #[cfg(not(target_arch = "wasm32"))]
        self.give_key(Some(self.keychains.clone()));
        self.key_needed = None;
        if let Some(source) = self.waiting.take() {
            self.open(source);
            self.at_step("Fetching the keys of the log");
        }
    }

    /// Opens the log of the page's `?url=`, if any
    #[cfg(target_arch = "wasm32")]
    fn open_linked(&mut self) {
        match files::linked() {
            Some(Ok(link)) => self.open_link(link),
            Some(Err(error)) => self.open_failed = Some(Failed::Other(error)),
            None => {}
        }
    }

    /// Downloads a log by its web address, then opens it
    #[cfg(target_arch = "wasm32")]
    pub fn open_link(&mut self, link: files::Link) {
        let id = self.start_loading(Some(link.name.clone()), "Downloading the file");
        if let Some(loading) = &mut self.loading {
            loading.link = Some(link.url.clone());
        }
        self.jobs
            .spawn(async move { Done::Read(id, files::download(link).await) });
    }

    /// Names the window after the open flight, else after the app
    fn name_window(&mut self, ctx: &egui::Context) {
        let title = match self.content.viewer.flight() {
            Some(flight) => {
                let name = self.title(flight);
                match flight.summary.start {
                    Some(start) => {
                        let start = flight.meta.local_time(start);
                        format!("{name} — {}", start.strftime("%Y-%m-%d %H:%M"))
                    }
                    None => name,
                }
            }
            None => crate::NAME.to_owned(),
        };
        if title != self.window_title {
            crate::platform::window::set_title(ctx, &title);
            self.window_title = title;
        }
    }

    /// What the open flight is called: the name it was given in the library, else its aircraft
    pub fn title(&self, flight: &dronerefly_model::Flight) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(name) = self.given_name() {
            return name;
        }
        crate::content::title(flight)
    }

    /// Exports the open flight, then asks where to save it
    pub fn export(&mut self, format: Format) {
        self.make(Export::new(format));
    }

    /// Makes an export off the UI thread: the serial numbers are left out when they are hidden
    fn make(&mut self, mut export: Export) {
        let viewer = &self.content.viewer;
        let Some(flight) = viewer.flight().cloned() else {
            return;
        };
        let ground = viewer.ground().cloned();
        export.serials = !viewer.settings().hide_serials;
        export.images = self.content.export_images;
        let format = export.format;
        let name = format.file_name(self.flight_name.as_deref().unwrap_or_default());
        self.activity = Some(format!("Exporting {}", format.title()));
        self.jobs.spawn(async move {
            let made = flights::export(&export, &flight, ground.as_deref());
            Done::Made(format, name, made)
        });
    }

    /// Does what the menu of the workspaces asks for
    pub fn workspace_action(&mut self, action: WorkspaceAction) {
        match action {
            WorkspaceAction::Export => {
                let file = self.content.workspaces.export();
                match file.write() {
                    Ok(bytes) => {
                        let save = files::save(file.file_name(), "Workspace", "json", bytes);
                        self.jobs.spawn(async move { Done::Exported(save.await) });
                    }
                    Err(error) => self.content.toast(error, Tone::Error),
                }
            }
            WorkspaceAction::Import => {
                let pick = files::pick_workspace();
                self.jobs.spawn(async move { Done::Workspace(pick.await) });
            }
            action => self.content.workspace_action(action),
        }
    }

    /// Asks the user for a log, then opens it
    pub fn pick(&mut self) {
        let pick = files::pick();
        self.jobs.spawn(async move { Done::Picked(pick.await) });
    }

    pub fn is_busy(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.libraries.is_busy() || self.libraries.is_loading_map() {
            return true;
        }
        self.jobs.is_busy() || self.content.viewer.is_busy()
    }

    /// Starts a load, in place of the one going on if any: its id
    fn start_loading(&mut self, name: Option<String>, step: &'static str) -> u64 {
        self.loads += 1;
        #[cfg(not(target_arch = "wasm32"))]
        self.leave_library();
        self.loading = Some(Loading {
            id: self.loads,
            name,
            step,
            #[cfg(target_arch = "wasm32")]
            link: None,
            #[cfg(not(target_arch = "wasm32"))]
            origin: None,
        });
        self.loads
    }

    /// The load going on is at `step`
    fn at_step(&mut self, step: &'static str) {
        if let Some(loading) = &mut self.loading {
            loading.step = step;
        }
    }

    /// Whether `id` is the load going on, not one cancelled or replaced since
    fn is_loading(&self, id: u64) -> bool {
        self.loading
            .as_ref()
            .is_some_and(|loading| loading.id == id)
    }

    /// Gives up the log being opened: the flight open before stays, the load ends unseen
    pub fn cancel_loading(&mut self) {
        self.loading = None;
        self.waiting = None;
    }

    fn open(&mut self, source: Source) {
        // A workspace dropped or opened as a log would be
        if crate::workspaces::file::is_named(&source.name) {
            self.loading = None;
            self.content.import_workspace(&source.bytes);
            self.save_now = true;
            return;
        }
        // Of the log read before, which this load goes on from
        #[cfg(not(target_arch = "wasm32"))]
        let origin = self.loading.take().and_then(|loading| loading.origin);
        #[cfg(not(target_arch = "wasm32"))]
        let kept = origin.as_ref().and_then(|origin| origin.keychains.clone());
        #[cfg(target_arch = "wasm32")]
        let kept = None;
        let id = self.start_loading(Some(source.name.clone()), "Reading the flight");
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(loading) = &mut self.loading {
            loading.origin = origin;
        }
        self.opening_without_key = !matches!(self.key, KeyState::Set(_));
        let keychains = Arc::clone(&self.keychains);
        self.jobs.spawn(async move {
            let opened = flights::open(&source, kept, &*keychains).await;
            Done::Opened(id, source, opened)
        });
    }

    fn opened(&mut self, source: Source, opened: Result<flights::Opened, Failed>) {
        #[cfg(target_arch = "wasm32")]
        let link = self.loading.take().and_then(|loading| loading.link);
        #[cfg(not(target_arch = "wasm32"))]
        let origin = self.loading.take().and_then(|loading| loading.origin);
        self.loading = None;
        match opened {
            Ok(flights::Opened::Flight(flight)) => {
                #[cfg(target_arch = "wasm32")]
                files::show_link(link.as_deref());
                self.content.viewer.open(flight);
                self.flight_name = Some(source.name.clone());
                #[cfg(not(target_arch = "wasm32"))]
                self.plays(source, origin);
                if let Some(place) = self.open_snapshot.take() {
                    self.content.viewer.enlarge_snapshot(place);
                }
                if let Some(t) = self.open_at.take() {
                    self.content.viewer.seek(t);
                }
            }
            // Nothing the user can set: the server has the key
            Ok(flights::Opened::Waiting(_)) if !key::OWN => {
                self.open_failed = Some(Failed::Other(
                    "This log is encrypted, and its keys couldn't be fetched from DJI. Try again \
                     later."
                        .to_owned(),
                ));
            }
            // A log waiting for its keys: a dialog says why, and leads to the key
            Ok(flights::Opened::Waiting(why)) => match self.key {
                // The key is still being read, the system may be asking the user for it: the
                // log opens, or asks for a key, once that ends
                KeyState::Loading => {
                    self.start_loading(Some(source.name.clone()), "Reading the App Key");
                    self.waiting = Some(source);
                }
                // The key came while the log was opening without it
                KeyState::Set(_) if self.opening_without_key => self.open(source),
                _ => {
                    // Kept: it opens again once a key is set, or a better one
                    self.waiting = Some(source);
                    self.key_needed = Some(why);
                }
            },
            Err(error) => self.open_failed = Some(error),
        }
    }

    fn ended(&mut self, ended: Ended<Done>) {
        match ended {
            #[cfg(not(target_arch = "wasm32"))]
            Ok(Done::Picked(Some(source))) => self.given(None, source),
            #[cfg(target_arch = "wasm32")]
            Ok(Done::Picked(Some(source))) => self.open(source),
            Ok(Done::Picked(None)) => {}
            #[cfg(not(target_arch = "wasm32"))]
            Ok(Done::FromLibrary(id, _)) if !self.is_loading(id) => {}
            // The end of a load cancelled or replaced since: let go
            Ok(Done::Read(id, _) | Done::Opened(id, ..)) if !self.is_loading(id) => {}
            #[cfg(not(target_arch = "wasm32"))]
            Ok(Done::Read(id, Ok(source))) => self.given(Some(id), source),
            #[cfg(target_arch = "wasm32")]
            Ok(Done::Read(_, Ok(source))) => {
                let link = self.loading.take().and_then(|loading| loading.link);
                self.open(source);
                if let Some(loading) = &mut self.loading {
                    loading.link = link;
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            Ok(Done::FromLibrary(_, Ok((source, keychains)))) => {
                let origin = self.loading.as_mut().and_then(|l| l.origin.as_mut());
                if let Some(origin) = origin {
                    origin.keychains = keychains;
                }
                self.open(source);
            }
            #[cfg(not(target_arch = "wasm32"))]
            Ok(Done::FromLibrary(_, Err(error))) => {
                self.loading = None;
                self.open_failed = Some(Failed::Other(error));
            }
            Ok(Done::Read(_, Err(error))) => {
                self.loading = None;
                self.open_failed = Some(Failed::Other(error));
            }
            Err(error) => {
                self.loading = None;
                self.activity = None;
                self.content.toast(error, Tone::Error);
            }
            Ok(Done::Opened(_, source, opened)) => self.opened(source, opened),
            Ok(Done::KeyLoaded(loaded)) => match loaded {
                Ok(Some(key)) => self.use_key(key),
                Ok(None) => self.no_key(KeyState::Missing),
                Err(error) => self.no_key(KeyState::Failed(error)),
            },
            Ok(Done::KeyChecked(value, checked)) => {
                self.settings.key_checking = false;
                let unchecked = match checked {
                    key::Check::Accepted => None,
                    key::Check::Refused => {
                        self.settings.key_problem = Some("Invalid App Key".to_owned());
                        return;
                    }
                    // Kept all the same: offline, the key can't be checked, but may be right
                    key::Check::Unknown(why) => Some(why),
                };
                self.jobs
                    .spawn(async move { Done::KeySaved(key::save(value).await, unchecked) });
            }
            Ok(Done::KeySaved(saved, unchecked)) => match saved {
                Ok(key) => {
                    match unchecked {
                        Some(why) => self.content.toast(
                            format!(
                                "The key is kept in {}, but couldn't be checked: {why}.",
                                key.stored
                            ),
                            Tone::Warning,
                        ),
                        None => self
                            .content
                            .toast(format!("The key is kept in {}.", key.stored), Tone::Neutral),
                    }
                    self.settings.draft.clear();
                    // Out of the way of the log that waited for the key, else left open
                    if self.waiting.is_some() {
                        self.settings.open = false;
                    }
                    self.use_key(key);
                }
                Err(error) => self.content.toast(error, Tone::Error),
            },
            Ok(Done::KeyRemoved(removed)) => match removed {
                Ok(()) => {
                    self.keychains = Arc::new(NoKeychains);
                    #[cfg(not(target_arch = "wasm32"))]
                    self.give_key(None);
                    self.key = KeyState::Missing;
                }
                Err(error) => self.content.toast(error, Tone::Error),
            },
            Ok(Done::Made(format, name, made)) => {
                self.activity = None;
                match made {
                    Ok(content) => {
                        let save = files::save(name, format.title(), format.id(), content);
                        self.jobs.spawn(async move { Done::Exported(save.await) });
                    }
                    Err(error) => self.content.toast(error, Tone::Error),
                }
            }
            Ok(Done::Exported(Ok(Some(name)))) => {
                self.content
                    .toast(format!("Exported to {name}."), Tone::Neutral);
            }
            Ok(Done::Exported(Ok(None))) => {}
            Ok(Done::Curves(files)) => {
                for error in self.content.viewer.import_curves(files) {
                    self.content.toast(error, Tone::Error);
                }
            }
            Ok(Done::Workspace(Some(bytes))) => {
                self.content.import_workspace(&bytes);
                self.save_now = true;
            }
            Ok(Done::Workspace(None)) => {}
            Ok(Done::Exported(Err(error))) => self.content.toast(error, Tone::Error),
            Ok(Done::TokenChecked(token, checked)) => {
                self.settings.checking = false;
                match checked {
                    Ok(()) => {
                        // The token as kept, cleaned of what came with it
                        self.settings.token_draft.clone_from(&token);
                        self.set_mapbox(Some(token));
                    }
                    Err(problem) => self.settings.problem = Some(problem),
                }
            }
        }
    }

    /// Files dropped on the window: one flight at a time
    fn dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        #[cfg(not(target_arch = "wasm32"))]
        if !dropped.is_empty() {
            let paths = dropped.iter().map(|file| file.path().to_owned()).collect();
            if self.drop_in_library(paths) {
                return;
            }
        }
        let mut dropped = dropped.into_iter();
        if let Some(file) = dropped.next() {
            let name = file
                .path()
                .file_name()
                .map(|n| n.to_string_lossy().into_owned());
            let id = self.start_loading(name, "Reading the file");
            let read = files::dropped(file);
            self.jobs.spawn(async move { Done::Read(id, read.await) });
        }
        if dropped.next().is_some() {
            self.content.toast(
                "One flight at a time: the first file is opened.".into(),
                Tone::Neutral,
            );
        }
    }

    /// The shortcuts, and on macOS the menu bar, which has them
    fn shortcuts(&mut self, ctx: &egui::Context) {
        // The search is in the library
        #[cfg(not(target_arch = "wasm32"))]
        if self.libraries.any()
            && !self.libraries.shown
            && ctx.memory(|m| m.top_modal_layer().is_none())
            && ctx.input_mut(|i| i.consume_shortcut(&FIND))
        {
            self.show_library(true);
            self.libraries.search();
        }
        #[cfg(target_os = "macos")]
        if let Some(mut menu) = self.menu.take() {
            for command in menu.commands() {
                self.menu_command(ctx, command);
            }
            menu.show(self.menu_state());
            self.menu = Some(menu);
            return;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&OPEN)) {
            self.pick();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.libraries.can_add() && ctx.input_mut(|i| i.consume_shortcut(&IMPORT)) {
                self.libraries.act(crate::library::Action::PickLogs);
            }
            if self.libraries.any() && ctx.input_mut(|i| i.consume_shortcut(&LIBRARY)) {
                self.show_library(!self.libraries.shown);
            }
        }
        #[cfg(target_arch = "wasm32")]
        if ctx.input_mut(|i| i.consume_shortcut(&OPEN_URL)) {
            self.open_url.show();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&SETTINGS)) {
            self.open_settings();
        }
    }

    /// What the menu bar shows: the flight's workspaces and tabs, its map and its playback
    #[cfg(target_os = "macos")]
    fn menu_state(&mut self) -> crate::platform::menu::MenuState {
        // Under the library, what is of the flight can't be chosen
        let library = self.shows_library();
        let flight = self.content.viewer.flight().is_some() && !library;
        let workspaces = &self.content.workspaces;
        let current = workspaces.current();
        let settings = self.content.viewer.settings();
        let mut map = self.content.map_overlays();
        crate::platform::menu::MenuState {
            flight,
            exporting: flight || (library && !self.libraries.chosen().is_empty()),
            library: self.libraries.any(),
            library_shown: library,
            importing: self.libraries.can_add(),
            workspaces: (workspaces.list().iter())
                .map(|workspace| workspace.name().to_owned())
                .collect(),
            workspace: (workspaces.list().iter())
                .position(|workspace| workspace.id() == current.id())
                .unwrap_or(0),
            tabs: current.tabs.iter().map(|tab| tab.name.clone()).collect(),
            tab: current.active,
            three_d: map.three_d,
            camera: settings.map.camera,
            overlays: crate::platform::menu::OVERLAYS.map(|(_, shown)| *shown(&mut map)),
            units: settings.units,
            playing: self.content.viewer.is_playing(),
            speed: self.content.viewer.speed(),
        }
    }

    /// Does what an item of the menu bar asks for
    #[cfg(target_os = "macos")]
    fn menu_command(&mut self, ctx: &egui::Context, command: crate::platform::menu::Command) {
        use dronerefly_flight_views::{Direction, Stop, SPEEDS};

        use crate::platform::menu::{Command, OVERLAYS};

        /// Seconds the menu skips, as the arrows do
        const SKIP: f64 = 10.0;
        let viewer = &mut self.content.viewer;
        let direction = |sign: i8| {
            if sign < 0 {
                Direction::Previous
            } else {
                Direction::Next
            }
        };
        match command {
            Command::About => {
                self.about.open = true;
            }
            Command::Settings => self.open_settings(),
            Command::Open => self.pick(),
            Command::Import => self.libraries.act(crate::library::Action::PickLogs),
            Command::Library => self.show_library(!self.libraries.shown),
            Command::Export(format) => {
                self.export_shown(crate::library::export::What::Format(format));
            }
            Command::ExportLog => self.export_shown(crate::library::export::What::Log),
            Command::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Command::Units(units) => self.content.viewer.set_units(units),
            Command::Tab(index) => self.content.workspaces.open_tab(index),
            Command::Workspace(index) => {
                let id = self.content.workspaces.list().get(index).map(|w| w.id());
                if let Some(id) = id {
                    self.content.workspaces.open(id);
                }
            }
            Command::NewWorkspace => self.workspace_action(WorkspaceAction::New),
            Command::ExportWorkspace => self.workspace_action(WorkspaceAction::Export),
            Command::ImportWorkspace => self.workspace_action(WorkspaceAction::Import),
            Command::ThreeD => {
                let three_d = !self.content.map_overlays().three_d;
                let tab = self.content.workspaces.tab_mut();
                tab.change_maps(|map| map.three_d = three_d)
            }
            Command::Camera(camera) => self.content.viewer.set_map_camera(camera),
            Command::Overlay(index) => {
                let (_, shown) = OVERLAYS[index];
                let on = !*shown(&mut self.content.map_overlays());
                let tab = self.content.workspaces.tab_mut();
                tab.change_maps(|map| *shown(map) = on)
            }
            Command::PlayPause if viewer.is_playing() => viewer.pause(),
            Command::PlayPause => viewer.play(),
            Command::Skip(sign) => viewer.seek(viewer.time() + f64::from(sign) * SKIP),
            Command::Event(sign) => viewer.step(direction(sign), Stop::Event),
            Command::FlightMode(sign) => viewer.step(direction(sign), Stop::FlightMode),
            Command::Speed(index) => viewer.set_speed(SPEEDS[index].0),
            Command::Start => viewer.seek(0.0),
            Command::End => viewer.seek(f64::INFINITY),
        }
    }
}

impl eframe::App for ViewerApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.content.viewer.begin_frame(ctx);
        for ended in self.jobs.poll() {
            self.ended(ended);
        }
        self.dropped_files(ctx);
        #[cfg(target_os = "macos")]
        self.open_given(crate::platform::opened::take(ctx));
        self.shortcuts(ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.library_logic();
        #[cfg(not(target_arch = "wasm32"))]
        let hidden = self.shows_library();
        #[cfg(target_arch = "wasm32")]
        let hidden = false;
        for event in self.content.logic(ctx, hidden) {
            // `VIEWER_EVENTS=1`: what a host would be told, on the standard error
            #[cfg(not(target_arch = "wasm32"))]
            if std::env::var_os("VIEWER_EVENTS").is_some() {
                eprintln!("{event:?}");
            }
            match event {
                Event::ExportRequested { channels, rows } => self.make(Export {
                    channels: Some(channels),
                    rows,
                    ..Export::new(Format::Csv)
                }),
                Event::CurveExportRequested { name, csv } => {
                    let save = files::save(name, "Curve", "csv", csv.into_bytes());
                    self.jobs.spawn(async move { Done::Exported(save.await) });
                }
                Event::ImageExportRequested {
                    name,
                    extension,
                    bytes,
                } => {
                    let save = files::save(name, "Image", extension, bytes.to_vec());
                    self.jobs.spawn(async move { Done::Exported(save.await) });
                }
                Event::CurveImportRequested => {
                    let pick = files::pick_curves();
                    self.jobs.spawn(async move { Done::Curves(pick.await) });
                }
                _ => {}
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.take_screenshot(ctx);
    }

    #[profiling::function]
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Why this frame was drawn: what asked for it in the last one
        #[cfg(feature = "profile")]
        {
            let causes = ui.ctx().repaint_causes();
            let causes: Vec<String> = causes.iter().map(ToString::to_string).collect();
            profiling::scope!("repaint causes", &causes.join(" | "));
        }
        #[cfg(target_os = "macos")]
        {
            let height = crate::desktop::BAR_HEIGHT;
            self.title_bar.place_buttons(_frame, ui.ctx(), height);
        }
        self.name_window(ui.ctx());
        shell::ui(self, ui);
        #[cfg(target_os = "macos")]
        crate::platform::window::set_movable(_frame, !self.title_bar.over_control);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.save_now = false;
        #[cfg(not(target_arch = "wasm32"))]
        if self.screenshot.is_some() {
            return;
        }
        eframe::set_value(storage, STATE_KEY, &self.content.state());
        eframe::set_value(storage, MAPBOX_KEY, &self.settings.mapbox);
        eframe::set_value(storage, LAYERS_KEY, &self.settings.layers);
        #[cfg(not(target_arch = "wasm32"))]
        eframe::set_value(storage, LIBRARIES_KEY, &self.libraries.kept);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_exit(&mut self) {
        self.libraries.end();
    }

    /// At once when a setting was chosen, else as eframe does
    fn auto_save_interval(&self) -> std::time::Duration {
        if self.save_now {
            std::time::Duration::ZERO
        } else {
            std::time::Duration::from_secs(30)
        }
    }

    /// Only what the app saves itself: egui's memory holds the zoom of charts of past flights
    fn persist_egui_memory(&self) -> bool {
        false
    }
}

// `launch`, whose tabs it goes through, is off the web only
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::launch::every_tab;
    use super::*;
    use crate::workspaces::Workspaces;

    #[derive(Default)]
    struct Kept(BTreeMap<String, String>);

    impl eframe::Storage for Kept {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_owned(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }

    #[test]
    fn the_workspaces_come_back_from_the_apps_storage_with_their_options() {
        let mut workspaces = Workspaces::default();
        let hidden = BTreeSet::from(["height/height_above_ground".to_owned()]);
        for tab in every_tab(&mut workspaces) {
            let map = tab.map;
            for view in tab.views_mut() {
                view.settle(map, &hidden, &Default::default());
            }
        }
        let state = State {
            workspaces: Some(workspaces),
            ..State::default()
        };
        let mut kept = Kept::default();
        eframe::set_value(&mut kept, STATE_KEY, &state);
        let back: State = eframe::get_value(&kept, STATE_KEY).expect("the state read back");
        let json = |state: &State| serde_json::to_value(state).unwrap();
        assert_eq!(json(&back), json(&state));
    }
}
