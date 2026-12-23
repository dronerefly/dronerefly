//! The flight's content in the app: the viewer, the workspaces its views are in, and the toasts
//! over them.

use std::collections::BTreeMap;

use dronerefly_model::table::Rows;
use dronerefly_model::FlightLog;
use dronerefly_session::Session;
use dronerefly_viewer::panels::frames::FramesOptions;
#[cfg(any(test, target_os = "macos"))]
use dronerefly_viewer::panels::map::MapOverlays;
use dronerefly_viewer::panels::map::{
    Basemap, Lighting, MapCamera, MapChoices, MapSources, MapValue, Projection,
};
use dronerefly_viewer::panels::{Pane, View};
use dronerefly_viewer::ui::icons::Icon;
use dronerefly_viewer::ui::widgets::{self, Tone};
use dronerefly_viewer::units::Units;
use dronerefly_viewer::{theme, Event, Settings, StickMode, Viewer, ViewerOptions};
use egui::{Rect, Stroke, Ui};
use serde::{Deserialize, Serialize};

use crate::docking::{self, Docking, Edit};
use crate::tabs::{self, NEW_TAB};
use crate::toasts::{self, Toast};
use crate::workspace_file::WorkspaceFile;
use crate::workspace_menu::{self, Named, Naming};
use crate::workspaces::Workspaces;

/// Undoes the last change to the workspaces
const UNDO: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z);

/// What a user changes and finds again next time, as saved
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub theme: theme::Choice,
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
    /// The light of the map's scene: of the flight's hour, or of one chosen
    pub map_lighting: Lighting,
    /// The values of the telemetry under the map, in their order
    pub map_telemetry: Vec<MapValue>,
    /// The parts over the map named as the pointer goes over them
    pub hints: bool,
    /// The serial numbers shown only by their ends, and left out of the exports
    pub hide_serials: bool,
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
            theme: theme::Choice::default(),
            units: Units::default(),
            workspaces: None,
            map_camera: MapCamera::default(),
            map_buildings: true,
            map_basemap: Basemap::default(),
            map_projection: Projection::default(),
            map_lighting: Lighting::default(),
            map_telemetry: MapValue::defaults(),
            hints: true,
            hide_serials: false,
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

    fn of(settings: &Settings, workspaces: &Workspaces) -> Self {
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
            map_telemetry: map.telemetry,
            hints,
            hide_serials,
            stick_mode,
            hidden_lines: hidden_lines.into_iter().collect(),
            frame_columns: frames.columns,
            frame_widths: frames.widths,
            frame_rows: frames.rows,
        }
    }
}

pub struct Content {
    pub viewer: Viewer,
    pub workspaces: Workspaces,
    /// The dialog that names a workspace, while it is open
    naming: Option<Naming>,
    /// An edge between panels is being dragged: one change to undo, however long
    resizing: bool,
    /// The panels the flight at this address has data for, or not, as they were asked
    data: (usize, Vec<(Pane, bool)>),
    toasts: Vec<Toast>,
}

impl Content {
    pub fn new(ctx: &egui::Context, session: Session, state: State, map: MapSources) -> Self {
        let options = ViewerOptions {
            settings: state.settings(),
            map,
            export: true,
            ..ViewerOptions::default()
        };
        Content {
            viewer: Viewer::new(ctx, session, options),
            workspaces: (state.workspaces)
                .and_then(Workspaces::loaded)
                .unwrap_or_default(),
            naming: None,
            resizing: false,
            data: (0, Vec::new()),
            toasts: Vec::new(),
        }
    }

    /// What to keep for next time
    pub fn state(&self) -> State {
        State::of(self.viewer.settings(), &self.workspaces)
    }

    /// Between frames, before drawing: the shortcuts, the viewer's work, the toasts. Gives what
    /// happened in the viewer, but its messages, which are toasts.
    pub fn logic(&mut self, ctx: &egui::Context) -> Vec<Event> {
        self.workspaces.set_flight(self.viewer.session.flight());
        self.shortcuts(ctx);
        self.viewer.logic(ctx);
        let mut events = self.viewer.events();
        events.retain(|event| match event {
            Event::Notified { message, tone } => {
                self.toast(message.clone(), *tone);
                false
            }
            _ => true,
        });
        toasts::expire(&mut self.toasts, ctx);
        events
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.viewer.session.flight().is_some() && self.naming.is_none() {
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

    fn push_toast(&mut self, message: String, tone: Tone, undo: Option<u64>) {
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
    pub fn workspace_action(&mut self, action: workspace_menu::Action) {
        use workspace_menu::Action;
        let name = self.workspaces.current().name().to_owned();
        match action {
            Action::Open(id) => self.workspaces.open(id),
            Action::Reset => {
                let step = self.workspaces.reset();
                self.push_toast(format!("{name} was reset."), Tone::Neutral, Some(step));
            }
            Action::New => self.naming = Some(Naming::new(true, self.workspaces.new_name())),
            Action::Rename => self.naming = Some(Naming::new(false, name)),
            Action::Delete => {
                if let Some(step) = self.workspaces.delete() {
                    self.push_toast(format!("{name} was deleted."), Tone::Neutral, Some(step));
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

    /// The tabs of the open workspace: the main navigation
    pub fn tab_bar(&mut self, ui: &mut Ui) {
        let max_width = ui.available_width();
        if let Some(closed) = tabs::bar(ui, &mut self.workspaces, max_width) {
            let message = format!("The tab {} was closed.", closed.name);
            self.push_toast(message, Tone::Neutral, Some(closed.step));
        }
    }

    /// The panels of the open tab, or the catalog when it has none
    pub fn panels(&mut self, ui: &mut Ui) {
        // The menus raised to hold in the window stop under the bars
        self.viewer.set_menus_below(ui.ctx(), ui.max_rect().top());
        let flight = self.viewer.session.flight().cloned();
        let address = flight
            .as_ref()
            .map_or(0, |f| std::sync::Arc::as_ptr(f) as usize);
        if self.data.0 != address {
            self.data = (address, Vec::new());
        }
        let workspace = self.workspaces.current_mut();
        let active = workspace.active;
        let others = (workspace.tabs.iter().enumerate())
            .filter(|(index, _)| *index != active)
            .map(|(index, tab)| (index, tab.name.clone()))
            .collect();
        let tab = workspace.tab_mut();
        let map = tab.map;
        self.viewer.set_views(tab.views_mut(), map);
        // The group shown alone was closed or moved: everything shows again
        if (tab.maximized).is_some_and(|group| tab.tree.tiles.get(group).is_none()) {
            tab.maximized = None;
        }
        let present = docking::panes(&tab.tree);
        if present.is_empty() {
            if let Some(pane) = docking::empty_tab(ui, flight.as_deref()) {
                let before = tab.tree.clone();
                docking::add_pane(&mut tab.tree, None, View::new(pane));
                self.workspaces.remember_panels(before, None);
            }
            return;
        }
        docking::simplify(&mut tab.tree);
        let known = &mut self.data.1;
        let shows = docking::show(&mut tab.tree, tab.maximized, |pane| {
            if let Some((_, has)) = known.iter().find(|(p, _)| *p == pane) {
                return *has;
            }
            let has = pane.has_data(flight.as_deref());
            known.push((pane, has));
            has
        });
        if !shows {
            let detail = "This flight has no data for the panels of this tab.";
            widgets::placeholder(ui, Icon::Panels, "Nothing to show", detail);
            return;
        }
        let arranged = |tree: &_| docking::arrangement(tree, &|view: &View| view.pane.id());
        let before = (arranged(&tab.tree), tab.tree.clone(), tab.maximized);
        let mut edits = Vec::new();
        let mut docking = Docking {
            viewer: &mut self.viewer,
            present,
            others,
            edits: &mut edits,
            maximized: tab.maximized,
            mark: None,
            group: None,
        };
        let area = ui.max_rect();
        tab.tree.ui(&mut docking, ui);
        docking.paint_mark(ui);
        // The frame's edge is around its line (1 point): the tiles touch it, with no margin
        round_corners(ui, area.expand(1.0));
        // A map added to this tab shows what the last one changed in it does
        let changed = self.viewer.end_views();
        let changed = tab
            .views()
            .find(|view| changed.contains(&view.id()) && view.map.is_some());
        if let Some(map) = changed.and_then(|view| view.map) {
            tab.map = map;
        }
        let mut moved = None;
        for edit in edits {
            match edit {
                Edit::Add { to, place, pane } => {
                    docking::add_at(&mut tab.tree, to, place, View::new(pane));
                    // Beside a group shown alone, the panel shows with it
                    if place != docking::Place::Tab {
                        tab.maximized = None;
                    }
                }
                Edit::Show(pane) => {
                    docking::show_pane(&mut tab.tree, pane);
                    let group = docking::find(&tab.tree, pane)
                        .and_then(|tile| tab.tree.tiles.parent_of(tile));
                    if group != tab.maximized {
                        tab.maximized = None;
                    }
                }
                Edit::Move { tile, to } => moved = Some((tile, to)),
                Edit::Maximize(group) => tab.maximized = Some(group),
                Edit::Restore => tab.maximized = None,
            }
        }
        docking::simplify(&mut tab.tree);
        let (arrangement, tree, maximized) = before;
        if arranged(&tab.tree) == arrangement {
            // The drag of an edge ends with the button
            if !ui.input(|i| i.pointer.any_down()) {
                self.resizing = false;
            }
        } else if !std::mem::replace(&mut self.resizing, ui.input(|i| i.pointer.any_down())) {
            self.workspaces.remember_panels(tree, maximized);
        }
        if let Some((tile, to)) = moved {
            self.workspaces.move_pane(tile, to);
        }
    }

    /// The toasts, over everything
    pub fn toasts(&mut self, ui: &Ui) {
        match toasts::ui(&self.toasts, ui) {
            Some(toasts::Action::Undo(index)) => {
                if let Some(step) = self.toasts.remove(index).undo {
                    self.workspaces.undo_to(step);
                }
            }
            Some(toasts::Action::Close(index)) => {
                self.toasts.remove(index);
            }
            None => {}
        }
    }
}

/// The aircraft's name, else its model
pub fn title(flight: &FlightLog) -> String {
    let aircraft = &flight.meta.aircraft;
    aircraft
        .name
        .clone()
        .or_else(|| aircraft.model.clone())
        .unwrap_or_else(|| "Flight".to_owned())
}

/// The open flight's name, then its date, at the middle of `rect`: the date goes first where they
/// don't fit, then the name
pub fn flight_title(ui: &mut Ui, rect: Rect, flight: &FlightLog) {
    const GAP: f32 = 10.0;
    let size = |text: &str, font: egui::FontId| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font, theme::ink())
            .size()
    };
    let (name_font, date_font) = (theme::semibold(14.0), theme::body(13.0));
    let name = title(flight);
    let name_size = size(&name, name_font.clone());
    if name_size.x > rect.width() {
        return;
    }
    let date = flight
        .summary
        .start
        .map(|start| {
            let start = flight.meta.local_time(start).format("%Y-%m-%d %H:%M");
            let date = format!("{start} {}", flight.meta.zone());
            let size = size(&date, date_font.clone());
            (date, size)
        })
        .filter(|(_, size)| name_size.x + GAP + size.x <= rect.width());
    let width = name_size.x + date.as_ref().map_or(0.0, |(_, size)| GAP + size.x);
    let left = rect.center().x - width / 2.0;
    let mut label = |x: f32, size: egui::Vec2, text: String, font: egui::FontId, color| {
        let at = egui::pos2(x, rect.center().y - size.y / 2.0);
        // A little wider than its text, which would wrap for a fraction of a point
        let place = Rect::from_min_size(at, size + egui::vec2(1.0, 0.0));
        let text = egui::RichText::new(text).font(font).color(color);
        ui.put(place, egui::Label::new(text).selectable(false).extend());
    };
    label(left, name_size, name, name_font, theme::ink());
    if let Some((date, size)) = date {
        let x = left + name_size.x + GAP;
        label(x, size, date, date_font, theme::ink_3());
    }
}

/// The tiles are square: what they draw in the corners of the rounded frame is covered with the
/// color around it, and the frame's line drawn again there
fn round_corners(ui: &Ui, frame: Rect) {
    const STEPS: usize = 16;
    let r = f32::from(theme::PANEL_RADIUS);
    let painter = ui.painter();
    let corners = [
        (frame.left_top(), egui::vec2(r, r), 180.0_f32),
        (frame.right_top(), egui::vec2(-r, r), 270.0),
        (frame.right_bottom(), egui::vec2(-r, -r), 0.0),
        (frame.left_bottom(), egui::vec2(r, -r), 90.0),
    ];
    for (corner, offset, from) in corners {
        let center = corner + offset;
        let arc = |radius: f32| -> Vec<egui::Pos2> {
            (0..=STEPS)
                .map(|i| {
                    let angle = (from + 90.0 * i as f32 / STEPS as f32).to_radians();
                    center + radius * egui::vec2(angle.cos(), angle.sin())
                })
                .collect()
        };
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(corner, theme::chrome());
        for point in arc(r) {
            mesh.colored_vertex(point, theme::chrome());
        }
        for i in 1..=STEPS as u32 {
            mesh.add_triangle(0, i, i + 1);
        }
        painter.add(mesh);
        // Opaque: drawn over the frame's own line where nothing covered it, a translucent one
        // would show twice as strong
        let line = theme::over(theme::line(), theme::bg());
        // A little along the straight edges at both ends, so that no pixel is left between
        // them and the arc
        let mut points = arc(r - 0.5);
        let tangent = |degrees: f32| {
            let angle = degrees.to_radians();
            egui::vec2(-angle.sin(), angle.cos())
        };
        let (first, last) = (points[0], points[STEPS]);
        points.insert(0, first - 1.5 * tangent(from));
        points.push(last + 1.5 * tangent(from + 90.0));
        painter.line(points, Stroke::new(1.0, line));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(state: State) -> Content {
        let ctx = egui::Context::default();
        Content::new(&ctx, Session::new(), state, MapSources::none())
    }

    /// As `panels` does before it draws
    fn set_views(content: &mut Content) {
        let tab = content.workspaces.tab_mut();
        let map = tab.map;
        content.viewer.set_views(tab.views_mut(), map);
    }

    #[test]
    fn what_was_chosen_comes_back() {
        let state = State {
            theme: theme::Choice::Light,
            units: Units::Imperial,
            map_camera: MapCamera::Follow,
            map_buildings: false,
            map_basemap: Basemap::Map,
            map_projection: Projection::Mercator,
            map_lighting: Lighting::Dusk,
            hints: false,
            hide_serials: true,
            stick_mode: StickMode::Mode1,
            hidden_lines: vec!["cells/battery_cell_1_voltage".to_owned()],
            frame_columns: Some(vec!["satellites".to_owned()]),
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
            .position(|tab| tab.default_tab() == Some(crate::default_tabs::DefaultTab::Data))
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
        let map = docking::find(&tab.tree, Pane::Map).unwrap();
        tab.tree.remove_recursively(map);
        assert!(!content.map_overlays().sticks);
        let tab = content.workspaces.tab_mut();
        docking::add_pane(&mut tab.tree, None, View::new(Pane::Map));
        set_views(&mut content);
        assert!(!content.map_overlays().sticks);
    }
}
