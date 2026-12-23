//! The app around the viewer: the DJI key, the files, its jobs and what happens
//! between frames. Drawing is in `shell.rs`.

use std::sync::Arc;

use dronerefly_convert::{DjiApi, Export, Format, KeychainProvider, NoKeychains, Source};
use dronerefly_session::{Call, Session};
use dronerefly_viewer::jobs::{Ended, Jobs};
#[cfg(not(target_arch = "wasm32"))]
use dronerefly_viewer::panels::map::{MapSources, TileServer};
use dronerefly_viewer::ui::widgets::Tone;
use dronerefly_viewer::Event;
use serde_json::json;

use crate::content::{Content, State};
use crate::key::{self, Key};
use crate::settings::{Action, KeyState, Settings};
#[cfg(any(test, not(target_arch = "wasm32")))]
use crate::workspaces::{Tab, Workspaces};
use crate::{files, flights, shell};

/// What a job brings back
pub enum Done {
    /// The file picker closed, with a file or not
    Picked(Option<Source>),
    /// A dropped file, or one given at launch or by the page's address, was read, for the load of this id
    Read(u64, Result<Source, String>),
    /// A log was imported, or not, for the load of this id
    Opened(u64, Source, Result<flights::Opened, String>),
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
}

/// Where the viewer's state is saved
const STATE_KEY: &str = "viewer";
/// The Mapbox token set in the settings, whose imagery the map shows in place of the viewer's own
const MAPBOX_KEY: &str = "mapbox_token";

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
/// The usual shortcut of an app's settings
pub const SETTINGS: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Comma);

pub struct ViewerApp {
    /// The open flight's viewer and the workspaces its views are in
    pub content: Content,
    /// What goes on in each of the two ways it is laid out
    pub desktop: crate::desktop::Desktop,
    pub phone: crate::phone::Phone,
    /// The top bar as the window's title bar
    pub title_bar: crate::window::TitleBar,
    /// What runs now, shown in the top bar: an export
    pub activity: Option<String>,
    /// The log being opened, shown over the empty state or in the top bar
    pub loading: Option<Loading>,
    /// The id of the last load: a load cancelled or replaced is let finish, and its end ignored
    loads: u64,
    pub key: KeyState,
    pub settings: Settings,
    pub about: crate::about::About,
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
    pub open_url: crate::open_url::OpenUrl,
    /// The flights to try the app with, while none is open
    #[cfg(target_arch = "wasm32")]
    pub examples: crate::examples::Examples,
    /// Why the last log didn't open, in a dialog until read
    pub open_failed: Option<String>,
    jobs: Jobs<Done>,
    /// Where to put the playhead once the flight is open
    open_at: Option<f64>,
    /// The file name of the open flight's log
    flight_name: Option<String>,
    /// The window's title, set when it changes
    window_title: String,
    /// A setting was chosen: saved at the end of this frame rather than at the next autosave,
    /// which a quit without the app's own (a kill, Ctrl-C) would never reach
    save_now: bool,
    #[cfg(not(target_arch = "wasm32"))]
    screenshot: Option<Screenshot>,
    /// The app's menu in the menu bar, which has the shortcuts
    #[cfg(target_os = "macos")]
    menu: Option<crate::menu::NativeMenu>,
}

/// What the app kept under `key` between launches
fn stored<T: serde::de::DeserializeOwned>(
    cc: &eframe::CreationContext<'_>,
    key: &str,
) -> Option<T> {
    cc.storage
        .and_then(|storage| eframe::get_value(storage, key))
}

/// The map's tiles the environment asks for at launch: `VIEWER_MAP=none` for none, as a host
/// that makes no outside request, and `VIEWER_IMAGERY` for an imagery server's URL
#[cfg(not(target_arch = "wasm32"))]
fn launch_map(mut map: MapSources) -> MapSources {
    if std::env::var("VIEWER_MAP").as_deref() == Ok("none") {
        return MapSources::none();
    }
    // A Mapbox token, as one set in the settings
    if let Ok(token) = std::env::var("VIEWER_MAPBOX") {
        map = crate::settings::mapbox_sources(&token);
    }
    if let Ok(url) = std::env::var("VIEWER_IMAGERY") {
        map.imagery = Some(TileServer::new(url.clone(), crate::settings::host_of(&url)));
    }
    map
}

/// The tabs of every workspace: the one a capture shows depends on its flight
#[cfg(any(test, not(target_arch = "wasm32")))]
fn every_tab(workspaces: &mut Workspaces) -> impl Iterator<Item = &mut Tab> {
    (workspaces.list_mut().iter_mut()).flat_map(|workspace| &mut workspace.tabs)
}

/// What the environment asks for at launch, to look at the viewer in a given state
#[cfg(not(target_arch = "wasm32"))]
fn launch_state(mut state: State) -> State {
    use std::env::var_os;

    if let Some(units) =
        var_os("VIEWER_UNITS").and_then(|u| dronerefly_viewer::units::Units::from_name(u.to_str()?))
    {
        state.units = units;
    }
    // The serial numbers hidden, as by the setting
    if var_os("VIEWER_HIDE_SERIALS").is_some() {
        state.hide_serials = true;
    }
    // The axes of each stick: mode1 to mode4
    if let Some(mode) = var_os("VIEWER_STICK_MODE").and_then(|m| m.into_string().ok()) {
        use dronerefly_viewer::StickMode;
        state.stick_mode = StickMode::ALL
            .into_iter()
            .find(|m| format!("{m:?}").eq_ignore_ascii_case(&mode))
            .unwrap_or_default();
    }
    // The world far out flat, in Mercator, or on the globe
    if let Some(projection) = var_os("VIEWER_PROJECTION") {
        state.map_projection = if projection == "mercator" {
            dronerefly_viewer::panels::map::Projection::Mercator
        } else {
            dronerefly_viewer::panels::map::Projection::Globe
        };
    }
    // The land as a map, or as aerial imagery
    if let Some(basemap) = var_os("VIEWER_BASEMAP") {
        state.map_basemap = if basemap == "map" {
            dronerefly_viewer::panels::map::Basemap::Map
        } else {
            dronerefly_viewer::panels::map::Basemap::Satellite
        };
    }
    // The light of the scene: auto, dawn, day, dusk or night
    if let Some(lighting) = var_os("VIEWER_LIGHTING").and_then(|l| l.into_string().ok()) {
        use dronerefly_viewer::panels::map::Lighting;
        state.map_lighting = Lighting::ALL
            .into_iter()
            .find(|l| format!("{l:?}").eq_ignore_ascii_case(&lighting))
            .unwrap_or_default();
    }
    // The telemetry under the map, in its order, by the values' ids: `height,agl,wind`
    if let Some(values) = var_os("VIEWER_TELEMETRY").and_then(|v| v.into_string().ok()) {
        state.map_telemetry = values
            .split(',')
            .filter_map(dronerefly_viewer::panels::map::MapValue::from_id)
            .collect();
    }
    // The 3D camera: free, follow, fpv or pilot
    if let Some(camera) = var_os("VIEWER_CAMERA").and_then(|c| c.into_string().ok()) {
        state.map_camera = match camera.as_str() {
            "follow" => dronerefly_viewer::panels::map::MapCamera::Follow,
            "fpv" => dronerefly_viewer::panels::map::MapCamera::Fpv,
            "pilot" => dronerefly_viewer::panels::map::MapCamera::Pilot,
            _ => dronerefly_viewer::panels::map::MapCamera::Free,
        };
    }
    // A workspace of the app's tabs, by their names, `empty` for an empty one, the last one open
    if let Some(names) = var_os("VIEWER_TABS").and_then(|n| n.into_string().ok()) {
        use crate::default_tabs::DefaultTab;
        let tabs: Vec<_> = names
            .split(',')
            .map(|name| {
                DefaultTab::ALL
                    .into_iter()
                    .find(|tab| tab.title().eq_ignore_ascii_case(name))
            })
            .collect();
        state.workspaces = Some(Workspaces::of(&tabs));
    }
    // The app's workspaces, the tab of this name open in the flight's
    if let Some(tab) = var_os("VIEWER_TAB").and_then(|t| t.into_string().ok()) {
        let mut workspaces = Workspaces::default();
        workspaces.opening = Some(tab);
        state.workspaces = Some(workspaces);
    }
    // What the track's colors show, in every tab: speed, height, agl, distance, battery,
    // signal, satellites or time
    if let Some(colors) = var_os("VIEWER_COLORS").and_then(|c| c.into_string().ok()) {
        if let Ok(colors) = serde_json::from_value(serde_json::Value::String(colors)) {
            for tab in every_tab(state.workspaces.get_or_insert_default()) {
                tab.change_maps(|map| map.colors = colors);
            }
        }
    }
    // The group of a panel shown alone, in every tab that has it
    if let Some(pane) = var_os("VIEWER_MAXIMIZE").and_then(|p| p.into_string().ok()) {
        let pane = dronerefly_viewer::panels::Pane::from(pane);
        for tab in every_tab(state.workspaces.get_or_insert_default()) {
            // Each panel in its group, as once drawn
            crate::panel_tree::simplify(&mut tab.tree);
            tab.maximized = crate::panel_tree::find(&tab.tree, pane)
                .and_then(|tile| tab.tree.tiles.parent_of(tile));
        }
    }
    if let Some(choice) = var_os("VIEWER_THEME")
        .and_then(|t| dronerefly_viewer::theme::Choice::from_name(t.to_str()?))
    {
        state.theme = choice;
    }
    state
}

impl ViewerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // What was chosen and kept between launches
        let state = stored::<State>(cc, STATE_KEY).unwrap_or_default();
        #[cfg(not(target_arch = "wasm32"))]
        let state = launch_state(state);
        let mapbox = stored::<Option<String>>(cc, MAPBOX_KEY).flatten();
        // The token kept, shown in its field: it is public
        let settings = Settings {
            token_draft: mapbox.clone().unwrap_or_default(),
            mapbox,
            ..Settings::default()
        };
        let map = settings.map_sources();
        #[cfg(not(target_arch = "wasm32"))]
        let map = launch_map(map);
        // The 3D scene draws with wgpu, which eframe always uses here
        dronerefly_viewer::install_map_renderer(cc.wgpu_render_state.as_ref());
        let mut app = ViewerApp {
            content: Content::new(&cc.egui_ctx, Session::new(), state, map),
            desktop: crate::desktop::Desktop::default(),
            phone: crate::phone::Phone::default(),
            activity: None,
            loading: None,
            loads: 0,
            key: KeyState::Loading,
            settings,
            about: Default::default(),
            renderer: crate::about::renderer(cc.wgpu_render_state.as_ref()),
            keychains: key::first_keychains(),
            waiting: None,
            opening_without_key: false,
            title_bar: crate::window::TitleBar::default(),
            key_needed: None,
            #[cfg(target_arch = "wasm32")]
            open_url: Default::default(),
            #[cfg(target_arch = "wasm32")]
            examples: crate::examples::Examples::new(&cc.egui_ctx),
            open_failed: None,
            jobs: Jobs::new(&cc.egui_ctx),
            open_at: None,
            flight_name: None,
            window_title: String::new(),
            save_now: false,
            #[cfg(not(target_arch = "wasm32"))]
            screenshot: None,
            #[cfg(target_os = "macos")]
            menu: crate::menu::NativeMenu::install(&cc.egui_ctx),
        };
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
                    let checked = crate::settings::check(&token).await;
                    Done::TokenChecked(token, checked)
                });
            }
            Action::RemoveToken => {
                self.settings.token_draft.clear();
                self.set_mapbox(None);
            }
        }
    }

    /// The Mapbox token kept, or none: the map is Mapbox's, or the viewer's own
    fn set_mapbox(&mut self, token: Option<String>) {
        self.settings.mapbox = token;
        let sources = self.settings.map_sources();
        self.content.viewer.set_map_imagery(sources.imagery);
        self.content.viewer.set_map_vector(sources.vector);
        self.save_now = true;
    }

    /// No key was found: the log that waited for it asks for one
    fn no_key(&mut self, key: KeyState) {
        self.key = key;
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
            Some(Err(error)) => self.open_failed = Some(error),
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

    /// `VIEWER_OPEN` (a log), `VIEWER_AT` (seconds), `VIEWER_ZOOM` (the map nearer or farther
    /// by a factor), `VIEWER_PLAY` (seconds of playback before the shot), `VIEWER_SETTINGS`
    /// (the settings open on `general`, `map` or `key`) and `VIEWER_SCREENSHOT` (a PNG, then
    /// quit): visual checks without a person
    #[cfg(not(target_arch = "wasm32"))]
    fn launch_options(&mut self) {
        use std::env::var_os;

        if let Some(path) = var_os("VIEWER_OPEN") {
            let path = std::path::PathBuf::from(path);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            let id = self.start_loading(name, "Reading the file");
            let read = files::read(path);
            self.jobs.spawn(async move { Done::Read(id, read.await) });
        }
        self.open_at = var_os("VIEWER_AT").and_then(|t| t.to_str()?.parse().ok());
        if let Some(page) = var_os("VIEWER_SETTINGS") {
            self.settings.page = match page.to_str() {
                Some("map") => crate::settings::Page::Map,
                Some("key") => crate::settings::Page::Key,
                _ => crate::settings::Page::General,
            };
            self.settings.open = true;
        }
        // The maps in 3D, or in 2D with 0
        if let Some(three_d) = var_os("VIEWER_3D") {
            let three_d = three_d != "0";
            for tab in every_tab(&mut self.content.workspaces) {
                tab.change_maps(|map| map.three_d = three_d);
            }
        }
        let window = screenshot_window();
        self.screenshot = var_os("VIEWER_SCREENSHOT").map(|path| Screenshot {
            path: path.into(),
            window,
            settled_since: None,
            zoom: var_os("VIEWER_ZOOM").and_then(|s| s.to_str()?.parse().ok()),
            play: var_os("VIEWER_PLAY").and_then(|s| s.to_str()?.parse().ok()),
            playing_since: None,
            taken: false,
        });
    }

    /// Runs a command of the playback, its error told to the user
    fn dispatch(&mut self, call: Call) {
        if let Some(Err(error)) = self.content.viewer.execute(call) {
            self.content.toast(error.for_people(), Tone::Error);
        }
    }

    /// Names the window after the open flight, else after the app
    fn name_window(&mut self, ctx: &egui::Context) {
        let title = match self.content.viewer.session.flight() {
            Some(flight) => {
                let name = crate::content::title(flight);
                match flight.summary.start {
                    Some(start) => {
                        let start = flight.meta.local_time(start);
                        format!("{name} — {}", start.format("%Y-%m-%d %H:%M"))
                    }
                    None => name,
                }
            }
            None => crate::TITLE.to_owned(),
        };
        if title != self.window_title {
            crate::window::set_title(ctx, &title);
            self.window_title = title;
        }
    }

    /// Exports the open flight, then asks where to save it
    pub fn export(&mut self, format: Format) {
        self.make(Export::new(format));
    }

    /// Makes an export off the UI thread: the serial numbers are left out when they are hidden
    fn make(&mut self, mut export: Export) {
        let viewer = &self.content.viewer;
        let Some(flight) = viewer.session.flight().cloned() else {
            return;
        };
        let ground = viewer.session.ground().cloned();
        export.serials = !viewer.settings().hide_serials;
        let format = export.format;
        let name = format.file_name(self.flight_name.as_deref().unwrap_or_default());
        self.activity = Some(format!("Exporting {}", format.title()));
        self.jobs.spawn(async move {
            let made = flights::export(&export, &flight, ground.as_deref());
            Done::Made(format, name, made)
        });
    }

    /// Does what the menu of the workspaces asks for
    pub fn workspace_action(&mut self, action: crate::workspace_menu::Action) {
        use crate::workspace_menu::Action;
        match action {
            Action::Export => {
                let file = self.content.workspaces.export();
                match file.write() {
                    Ok(bytes) => {
                        let save = files::save(file.file_name(), "Workspace", "json", bytes);
                        self.jobs.spawn(async move { Done::Exported(save.await) });
                    }
                    Err(error) => self.content.toast(error, Tone::Error),
                }
            }
            Action::Import => {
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
        self.jobs.is_busy() || self.content.viewer.is_busy()
    }

    /// Starts a load, in place of the one going on if any: its id
    fn start_loading(&mut self, name: Option<String>, step: &'static str) -> u64 {
        self.loads += 1;
        self.loading = Some(Loading {
            id: self.loads,
            name,
            step,
            #[cfg(target_arch = "wasm32")]
            link: None,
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
        if crate::workspace_file::is_named(&source.name) {
            self.loading = None;
            self.content.import_workspace(&source.bytes);
            self.save_now = true;
            return;
        }
        let id = self.start_loading(Some(source.name.clone()), "Reading the flight");
        self.opening_without_key = !matches!(self.key, KeyState::Set(_));
        let keychains = Arc::clone(&self.keychains);
        self.jobs.spawn(async move {
            let opened = flights::open(&source, &*keychains).await;
            Done::Opened(id, source, opened)
        });
    }

    fn opened(&mut self, source: Source, opened: Result<flights::Opened, String>) {
        #[cfg(target_arch = "wasm32")]
        let link = self.loading.take().and_then(|loading| loading.link);
        self.loading = None;
        match opened {
            Ok(flights::Opened::Flight(flight)) => {
                #[cfg(target_arch = "wasm32")]
                files::show_link(link.as_deref());
                self.content.viewer.session.set_flight(flight);
                self.flight_name = Some(source.name);
                if let Some(t) = self.open_at.take() {
                    self.dispatch(Call::new("playback_seek", json!({ "t": t })));
                }
            }
            // Nothing the user can set: the server has the key
            Ok(flights::Opened::Waiting(_)) if !key::OWN => {
                self.open_failed = Some(
                    "This log is encrypted, and its keys couldn't be fetched from DJI. Try again \
                     later."
                        .to_owned(),
                );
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
            Ok(Done::Picked(Some(source))) => self.open(source),
            Ok(Done::Picked(None)) => {}
            // The end of a load cancelled or replaced since: let go
            Ok(Done::Read(id, _) | Done::Opened(id, ..)) if !self.is_loading(id) => {}
            Ok(Done::Read(_, Ok(source))) => {
                #[cfg(target_arch = "wasm32")]
                let link = self.loading.take().and_then(|loading| loading.link);
                self.open(source);
                #[cfg(target_arch = "wasm32")]
                if let Some(loading) = &mut self.loading {
                    loading.link = link;
                }
            }
            Ok(Done::Read(_, Err(error))) => {
                self.loading = None;
                self.open_failed = Some(error);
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
    fn menu_state(&mut self) -> crate::menu::MenuState {
        let flight = self.content.viewer.session.flight().is_some();
        let workspaces = &self.content.workspaces;
        let current = workspaces.current();
        let settings = self.content.viewer.settings();
        let mut map = self.content.map_overlays();
        crate::menu::MenuState {
            flight,
            exporting: flight,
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
            overlays: crate::menu::OVERLAYS.map(|(_, shown)| *shown(&mut map)),
            units: settings.units,
            playing: self.content.viewer.session.is_playing(),
            speed: self.content.viewer.session.speed(),
        }
    }

    /// Does what an item of the menu bar asks for
    #[cfg(target_os = "macos")]
    fn menu_command(&mut self, ctx: &egui::Context, command: crate::menu::Command) {
        use crate::menu::{Command, OVERLAYS};
        /// Seconds the menu skips, as the arrows do
        const SKIP: f64 = 10.0;
        let direction =
            |sign: i8| json!({ "direction": if sign < 0 { "previous" } else { "next" } });
        let session = &self.content.viewer.session;
        let call = match command {
            Command::About => {
                self.about.open = true;
                return;
            }
            Command::Settings => return self.open_settings(),
            Command::Open => return self.pick(),
            Command::Export(format) => return self.export(format),
            Command::Quit => return ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Command::Units(units) => return self.content.viewer.set_units(units),
            Command::Tab(index) => return self.content.workspaces.open_tab(index),
            Command::Workspace(index) => {
                let id = self.content.workspaces.list().get(index).map(|w| w.id());
                if let Some(id) = id {
                    self.content.workspaces.open(id);
                }
                return;
            }
            Command::NewWorkspace => {
                return self.workspace_action(crate::workspace_menu::Action::New);
            }
            Command::ExportWorkspace => {
                return self.workspace_action(crate::workspace_menu::Action::Export);
            }
            Command::ImportWorkspace => {
                return self.workspace_action(crate::workspace_menu::Action::Import);
            }
            Command::ThreeD => {
                let three_d = !self.content.map_overlays().three_d;
                let tab = self.content.workspaces.tab_mut();
                return tab.change_maps(|map| map.three_d = three_d);
            }
            Command::Camera(camera) => return self.content.viewer.set_map_camera(camera),
            Command::Overlay(index) => {
                let (_, shown) = OVERLAYS[index];
                let on = !*shown(&mut self.content.map_overlays());
                let tab = self.content.workspaces.tab_mut();
                return tab.change_maps(|map| *shown(map) = on);
            }
            Command::PlayPause if session.is_playing() => Call::new("playback_pause", json!({})),
            Command::PlayPause => Call::new("playback_play", json!({})),
            Command::Skip(sign) => {
                let t = session.playhead() + f64::from(sign) * SKIP;
                Call::new("playback_seek", json!({ "t": t }))
            }
            Command::Event(sign) => Call::new("playback_step_event", direction(sign)),
            Command::FlightMode(sign) => Call::new("playback_step_flight_mode", direction(sign)),
            Command::Speed(index) => {
                let (speed, _) = dronerefly_viewer::SPEEDS[index];
                Call::new("playback_set_speed", json!({ "speed": speed }))
            }
            Command::Start => Call::new("playback_seek", json!({ "t": session.start() })),
            Command::End => Call::new("playback_seek", json!({ "t": session.end() })),
        };
        self.dispatch(call);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let Some(screenshot) = &mut self.screenshot else {
            return;
        };
        if screenshot.taken {
            // Until it comes and closes the window: it is read some frames after it was asked
            // for, and nothing else may ask for them
            ctx.request_repaint();
            return;
        }
        // Waits until the jobs end and the map's tiles are drawn, then for the panels and the
        // animations to settle
        let now = ctx.input(|i| i.time);
        if let Some(size) = screenshot.window {
            let have = ctx.content_rect().size();
            if (have - size).length() > 1.0 {
                // Asked again for a while, not against a window manager that keeps its own
                if now < RESIZE_FOR {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                    screenshot.settled_since = None;
                    ctx.request_repaint();
                    return;
                }
                eprintln!(
                    "The window is {}x{}, not {}x{}: the screenshot is taken at its size",
                    have.x, have.y, size.x, size.y
                );
                screenshot.window = None;
            }
        }
        if self.jobs.is_busy() || self.content.viewer.is_busy() {
            screenshot.settled_since = None;
            return;
        }
        let since = *screenshot.settled_since.get_or_insert(now);
        if now - since < 0.6 {
            ctx.request_repaint();
            return;
        }
        if let Some(factor) = screenshot.zoom.take() {
            screenshot.settled_since = None;
            self.content.viewer.zoom_maps(factor);
            ctx.request_repaint();
            return;
        }
        if let Some(seconds) = screenshot.play {
            match screenshot.playing_since {
                None => {
                    screenshot.playing_since = Some(now);
                    self.dispatch(Call::new("playback_play", json!({})));
                    return;
                }
                Some(started) if now - started < seconds => return,
                Some(_) => self.dispatch(Call::new("playback_pause", json!({}))),
            }
        }
        let Some(screenshot) = &mut self.screenshot else {
            return;
        };
        screenshot.taken = true;
        let path = screenshot.path.clone();
        let ctx_ = ctx.clone();
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
            egui::ScreenshotCallback::new(move |image| {
                if let Err(error) = files::write_png(&path, &image) {
                    eprintln!("{error}");
                }
                ctx_.send_viewport_cmd(egui::ViewportCommand::Close);
            }),
        ));
        ctx.request_repaint();
    }
}

/// `VIEWER_WINDOW=900x640`: the window's size in points, for a screenshot at one of the map's
/// breakpoints
#[cfg(not(target_arch = "wasm32"))]
pub fn screenshot_window() -> Option<egui::Vec2> {
    let size = std::env::var("VIEWER_WINDOW").ok()?;
    let (width, height) = size.split_once('x')?;
    Some(egui::vec2(width.parse().ok()?, height.parse().ok()?))
}

/// Seconds from the start that a screenshot's window is asked for its size
#[cfg(not(target_arch = "wasm32"))]
const RESIZE_FOR: f64 = 2.0;

#[cfg(not(target_arch = "wasm32"))]
struct Screenshot {
    path: std::path::PathBuf,
    /// The window's size asked for, asked again until it has it, for `RESIZE_FOR` seconds at
    /// most: a window manager may set its own once the window shows
    window: Option<egui::Vec2>,
    /// When the jobs ended: animations (a modal fading in) take a moment after
    settled_since: Option<f64>,
    /// `VIEWER_ZOOM`: the map nearer or farther by that factor once settled, as its zoom
    /// buttons go, before the shot
    zoom: Option<f32>,
    /// `VIEWER_PLAY`: seconds of playback once settled, before the shot, and when it started;
    /// the same frames at each run, to measure what they cost
    play: Option<f64>,
    playing_since: Option<f64>,
    taken: bool,
}

impl eframe::App for ViewerApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.content.viewer.begin_frame(ctx);
        for ended in self.jobs.poll() {
            self.ended(ended);
        }
        self.dropped_files(ctx);
        self.shortcuts(ctx);
        for event in self.content.logic(ctx) {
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
        crate::window::set_movable(_frame, !self.title_bar.over_control);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.save_now = false;
        #[cfg(not(target_arch = "wasm32"))]
        if self.screenshot.is_some() {
            return;
        }
        eframe::set_value(storage, STATE_KEY, &self.content.state());
        eframe::set_value(storage, MAPBOX_KEY, &self.settings.mapbox);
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

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;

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
