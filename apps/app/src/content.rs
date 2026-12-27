//! The flight's content in the app, however it is laid out: the viewer, the workspaces its views
//! are in, and the toasts over them.

use std::collections::BTreeMap;
use std::sync::Arc;

use dronerefly_flight_views::internal::widgets::Tone;
#[cfg(any(test, target_os = "macos"))]
use dronerefly_flight_views::MapOverlays;
use dronerefly_flight_views::{
    Basemap, Event, FramesOptions, Lighting, MapCamera, MapChoices, MapSources, MapValue, Pane,
    Projection, Settings, StickMode, Theme, Units, Viewer, ViewerOptions,
};
use dronerefly_model::table::Rows;
use dronerefly_model::Flight;
use egui::Ui;
use serde::{Deserialize, Serialize};

use crate::dialogs::name_workspace::{Named, Naming};
use crate::toasts::{self, Toast, Undo};
use crate::workspaces::file::WorkspaceFile;
use crate::workspaces::{Action, Workspaces};

/// Adds an empty tab
pub const NEW_TAB: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::T);
/// Undoes the last change to the workspaces
const UNDO: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z);

/// What a user changes and finds again next time, as saved
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub theme: Theme,
    pub units: Units,
    /// The workspaces as they were left: the app's when none, or saved by another version
    pub workspaces: Option<Workspaces>,
    /// How the 3D map's camera moves with the aircraft
    pub map_camera: MapCamera,
    /// The buildings on the 3D map
    pub map_buildings: bool,
    /// What the map's land is painted with: aerial imagery, or a map of roads and land
    pub map_basemap: Basemap,
    /// How the map draws the world far out: on the globe, or flat at every zoom
    pub map_projection: Projection,
    /// The light of the map's scene: of the flight's hour, of the theme, or of an hour chosen
    pub map_lighting: Lighting,
    /// The windows on the buildings of the map
    pub map_windows: bool,
    /// The shadows the buildings cast on the map
    pub map_shadows: bool,
    /// The trees on the map, with a Mapbox token
    pub map_trees: bool,
    /// The values of the telemetry under the map, in their order
    pub map_telemetry: Vec<MapValue>,
    /// The parts over the map named as the pointer goes over them
    pub hints: bool,
    /// The serial numbers shown only by their ends, and left out of the exports
    pub hide_serials: bool,
    /// The images of the log in the flight files exported
    pub export_images: bool,
    /// Which axes each stick of the remote moves
    pub stick_mode: StickMode,
    /// The lines the user last hid in each chart, as `chart/channel`: where one added starts from
    pub hidden_lines: Vec<String>,
    /// The columns last chosen for a table of the frames, by channel id: the default ones when none
    pub frame_columns: Option<Vec<String>>,
    /// The widths last given to the columns of a table of the frames, by channel id
    pub frame_widths: BTreeMap<String, f32>,
    /// The rows last chosen for a table: every channel at a rate, or one stream as recorded
    pub frame_rows: Rows,
}

impl Default for State {
    fn default() -> Self {
        State {
            theme: Theme::default(),
            units: Units::default(),
            workspaces: None,
            map_camera: MapCamera::default(),
            map_buildings: true,
            map_basemap: Basemap::default(),
            map_projection: Projection::default(),
            map_lighting: Lighting::default(),
            map_windows: true,
            map_shadows: true,
            map_trees: true,
            map_telemetry: MapValue::defaults(),
            hints: true,
            hide_serials: false,
            export_images: true,
            stick_mode: StickMode::default(),
            hidden_lines: Vec::new(),
            frame_columns: None,
            frame_widths: Default::default(),
            frame_rows: Rows::default(),
        }
    }
}

impl State {
    fn settings(&self) -> Settings {
        Settings {
            theme: self.theme,
            units: self.units,
            hints: self.hints,
            hide_serials: self.hide_serials,
            stick_mode: self.stick_mode,
            map: MapChoices {
                camera: self.map_camera,
                buildings: self.map_buildings,
                basemap: self.map_basemap,
                projection: self.map_projection,
                lighting: self.map_lighting,
                windows: self.map_windows,
                shadows: self.map_shadows,
                trees: self.map_trees,
                telemetry: self.map_telemetry.clone(),
                ..MapChoices::default()
            },
            hidden_lines: self.hidden_lines.iter().cloned().collect(),
            frames: FramesOptions {
                columns: self.frame_columns.clone(),
                widths: self.frame_widths.clone(),
                rows: self.frame_rows.clone(),
            },
        }
    }

    fn of(settings: &Settings, workspaces: &Workspaces, export_images: bool) -> Self {
        let Settings {
            theme,
            units,
            hints,
            hide_serials,
            stick_mode,
            map,
            hidden_lines,
            frames,
        } = settings.clone();
        State {
            theme,
            units,
            workspaces: Some(workspaces.to_save()),
            map_camera: map.camera,
            map_buildings: map.buildings,
            map_basemap: map.basemap,
            map_projection: map.projection,
            map_lighting: map.lighting,
            map_windows: map.windows,
            map_shadows: map.shadows,
            map_trees: map.trees,
            map_telemetry: map.telemetry,
            hints,
            hide_serials,
            export_images,
            stick_mode,
            hidden_lines: hidden_lines.into_iter().collect(),
            frame_columns: frames.columns,
            frame_widths: frames.widths,
            frame_rows: frames.rows,
        }
    }
}

/// The panels the flight at an address has data for, or not, as they were asked
#[derive(Default)]
struct Known {
    flight: usize,
    panes: Vec<(Pane, bool)>,
}

impl Known {
    fn has(&mut self, pane: Pane, flight: Option<&Arc<Flight>>) -> bool {
        let address = flight.map_or(0, |f| Arc::as_ptr(f) as usize);
        if self.flight != address {
            *self = Known {
                flight: address,
                panes: Vec::new(),
            };
        }
        if let Some((_, has)) = self.panes.iter().find(|(p, _)| *p == pane) {
            return *has;
        }
        let has = pane.has_data(flight.map(|f| &**f));
        self.panes.push((pane, has));
        has
    }
}

pub struct Content {
    pub viewer: Viewer,
    pub workspaces: Workspaces,
    /// The images of the log in the flight files exported
    pub export_images: bool,
    /// The dialog that names a workspace, while it is open
    naming: Option<Naming>,
    data: Known,
    toasts: Vec<Toast>,
}

impl Content {
    pub fn new(ctx: &egui::Context, state: State, map: MapSources) -> Self {
        let options = ViewerOptions {
            settings: state.settings(),
            map,
            export: true,
            ..ViewerOptions::default()
        };
        Content {
            viewer: Viewer::new(ctx, options),
            workspaces: (state.workspaces)
                .and_then(Workspaces::loaded)
                .unwrap_or_default(),
            export_images: state.export_images,
            naming: None,
            data: Known::default(),
            toasts: Vec::new(),
        }
    }

    /// What to keep for next time
    pub fn state(&self) -> State {
        State::of(self.viewer.settings(), &self.workspaces, self.export_images)
    }

    /// Between frames, before drawing: the shortcuts, the viewer's work, the toasts. Gives what
    /// happened in the viewer, but its messages, which are toasts. The flight waits, without its
    /// shortcuts, while it is `hidden` by the library.
    pub fn logic(&mut self, ctx: &egui::Context, hidden: bool) -> Vec<Event> {
        self.workspaces.set_flight(self.viewer.flight());
        if !hidden {
            self.shortcuts(ctx);
        } else if self.viewer.is_playing() {
            self.viewer.pause();
        }
        self.viewer.logic(ctx);
        let mut events = self.viewer.events();
        events.retain(|event| match event {
            Event::Notified { message } => {
                self.toast(message.clone(), Tone::Error);
                false
            }
            _ => true,
        });
        toasts::expire(&mut self.toasts, ctx);
        events
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.viewer.flight().is_some() && self.naming.is_none() {
            if ctx.input_mut(|i| i.consume_shortcut(&NEW_TAB)) {
                self.workspaces.add_tab(None);
            }
            // A field being typed in undoes its own
            if !ctx.text_edit_focused() && ctx.input_mut(|i| i.consume_shortcut(&UNDO)) {
                self.workspaces.undo();
            }
        }
        // ⌘1 to ⌘9 open a tab
        const DIGITS: [egui::Key; 9] = [
            egui::Key::Num1,
            egui::Key::Num2,
            egui::Key::Num3,
            egui::Key::Num4,
            egui::Key::Num5,
            egui::Key::Num6,
            egui::Key::Num7,
            egui::Key::Num8,
            egui::Key::Num9,
        ];
        for (index, key) in DIGITS.into_iter().enumerate() {
            let shortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, key);
            if ctx.input_mut(|i| i.consume_shortcut(&shortcut)) {
                self.workspaces.open_tab(index);
            }
        }
        self.viewer.shortcuts(ctx);
    }

    /// What the map of the open tab shows, for the menu bar: the first one when it has several
    #[cfg(any(test, target_os = "macos"))]
    pub fn map_overlays(&self) -> MapOverlays {
        let tab = self.workspaces.tab();
        tab.maps().first().map_or(tab.map, |(_, map)| *map)
    }

    /// A message for the user
    pub fn toast(&mut self, message: String, tone: Tone) {
        self.push_toast(message, tone, None);
    }

    /// What the user just did, and the step that undoes it
    pub fn toast_undo(&mut self, message: String, step: u64) {
        self.push_toast(message, Tone::Neutral, Some(Undo::Workspaces(step)));
    }

    /// Flights went to the trash of the library, and can be put back
    #[cfg(not(target_arch = "wasm32"))]
    pub fn toast_trashed(&mut self, ids: Vec<String>) {
        let message = match ids.len() {
            1 => "The flight is in the trash.".to_owned(),
            count => format!("{count} flights are in the trash."),
        };
        self.push_toast(message, Tone::Neutral, Some(Undo::Trash(ids)));
    }

    fn push_toast(&mut self, message: String, tone: Tone, undo: Option<Undo>) {
        self.toasts.push(Toast {
            message,
            tone,
            // Set on the next frame, which knows the time
            until: f64::NAN,
            undo,
        });
    }

    /// The app's workspaces as at the first launch
    pub fn reset_workspaces(&mut self) {
        self.workspaces.reset_ready();
        self.toast("The default workspaces are back.".into(), Tone::Neutral);
    }

    /// Does what the menu of the workspaces asks for, but with files, which are the app's
    pub fn workspace_action(&mut self, action: Action) {
        let name = self.workspaces.current().name().to_owned();
        match action {
            Action::Open(id) => self.workspaces.open(id),
            Action::Reset => {
                let step = self.workspaces.reset();
                self.toast_undo(format!("{name} was reset."), step);
            }
            Action::New => self.naming = Some(Naming::new(true, self.workspaces.new_name())),
            Action::Rename => self.naming = Some(Naming::new(false, name)),
            Action::Delete => {
                if let Some(step) = self.workspaces.delete() {
                    self.toast_undo(format!("{name} was deleted."), step);
                }
            }
            Action::Export | Action::Import => {}
        }
    }

    /// Adds the workspace of a file, and says so
    pub fn import_workspace(&mut self, bytes: &[u8]) {
        match WorkspaceFile::read(bytes) {
            Ok(file) => {
                let name = self.workspaces.import(file);
                self.toast(format!("{name} was imported."), Tone::Neutral);
            }
            Err(error) => self.toast(error, Tone::Error),
        }
    }

    /// The dialog that names a workspace, while it is open
    pub fn name_workspace(&mut self, ctx: &egui::Context) {
        let Some(naming) = &mut self.naming else {
            return;
        };
        let new = naming.new;
        match naming.ui(ctx) {
            None => return,
            Some(Named::As(name)) if new => self.workspaces.add(name),
            Some(Named::As(name)) => self.workspaces.rename(name),
            Some(Named::Cancelled) => {}
        }
        self.naming = None;
    }

    /// Whether the open flight has data for a panel
    pub fn has_data(&mut self, pane: Pane) -> bool {
        (self.data).has(pane, self.viewer.flight())
    }

    /// The toasts, over everything, `lift` over the bottom of the window. Gives the flights to take
    /// out of the trash.
    pub fn toasts(&mut self, ui: &Ui, lift: f32) -> Vec<String> {
        match toasts::ui(&self.toasts, ui, lift) {
            Some(toasts::Action::Undo(index)) => match self.toasts.remove(index).undo {
                Some(Undo::Workspaces(step)) => self.workspaces.undo_to(step),
                #[cfg(not(target_arch = "wasm32"))]
                Some(Undo::Trash(ids)) => return ids,
                None => {}
            },
            Some(toasts::Action::Close(index)) => {
                self.toasts.remove(index);
            }
            None => {}
        }
        Vec::new()
    }
}

/// The aircraft's name, else its model, else its shape
pub fn title(flight: &Flight) -> String {
    let aircraft = &flight.meta.aircraft;
    aircraft
        .name
        .clone()
        .or_else(|| aircraft.model.clone())
        .or_else(|| Some(aircraft.airframe?.name().to_owned()))
        .unwrap_or_else(|| "Flight".to_owned())
}

#[cfg(test)]
mod tests {
    use dronerefly_flight_views::View;

    use super::*;
    use crate::workspaces::panel_tree;

    fn content(state: State) -> Content {
        let ctx = egui::Context::default();
        Content::new(&ctx, state, MapSources::none())
    }

    /// As the panels do before they are drawn
    fn set_views(content: &mut Content) {
        let tab = content.workspaces.tab_mut();
        let map = tab.map;
        content.viewer.set_views(tab.views_mut(), map);
    }

    #[test]
    fn what_was_chosen_comes_back() {
        let state = State {
            theme: Theme::Light,
            units: Units::Imperial,
            map_camera: MapCamera::Follow,
            map_buildings: false,
            map_basemap: Basemap::Map,
            map_projection: Projection::Mercator,
            map_lighting: Lighting::Dusk,
            map_windows: false,
            map_shadows: false,
            map_trees: false,
            hints: false,
            hide_serials: true,
            export_images: false,
            stick_mode: StickMode::Mode1,
            hidden_lines: vec!["cells/battery_cell_1_voltage".to_owned()],
            frame_columns: Some(vec!["gnss_satellites".to_owned()]),
            ..State::default()
        };
        let json = |state: &State| {
            let mut json = serde_json::to_value(state).unwrap();
            json.as_object_mut().unwrap().remove("workspaces");
            json
        };
        assert_eq!(json(&content(state.clone()).state()), json(&state));
        // What is missing is the default
        let state: State = serde_json::from_str(r#"{"units": "imperial"}"#).unwrap();
        assert_eq!(state.units, Units::Imperial);
        assert!(state.workspaces.is_none() && state.hints);
    }

    #[test]
    fn each_tab_keeps_what_its_map_shows() {
        let mut content = content(State::default());
        set_views(&mut content);
        // Flight, open first, then Data in 2D beside the frames
        let flight = content.workspaces.tab_mut();
        flight.change_maps(|map| (map.three_d, map.sticks) = (true, false));
        let data = (content.workspaces.current().tabs.iter())
            .position(|tab| {
                tab.default_tab() == Some(crate::workspaces::default_tabs::DefaultTab::Data)
            })
            .unwrap();
        content.workspaces.open_tab(data);
        let data = content.map_overlays();
        assert!(!data.three_d && !data.telemetry && data.status);
        set_views(&mut content);
        content.workspaces.open_tab(0);
        set_views(&mut content);
        let flight = content.map_overlays();
        assert!(flight.three_d && !flight.sticks && flight.telemetry);
    }

    #[test]
    fn a_map_added_shows_what_the_last_one_of_the_tab_did() {
        let mut content = content(State::default());
        set_views(&mut content);
        let tab = content.workspaces.tab_mut();
        tab.change_maps(|map| map.sticks = false);
        let map = panel_tree::find(&tab.tree, Pane::Map).unwrap();
        tab.tree.remove_recursively(map);
        assert!(!content.map_overlays().sticks);
        let tab = content.workspaces.tab_mut();
        panel_tree::add_pane(&mut tab.tree, None, View::new(Pane::Map));
        set_views(&mut content);
        assert!(!content.map_overlays().sticks);
    }
}
