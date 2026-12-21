//! The flight's content in the app: the viewer, the layouts its views are in, and the toasts over
//! them.

use std::collections::BTreeMap;

use dronerefly_model::table::Rows;
use dronerefly_model::FlightLog;
use dronerefly_model::Profile;
use dronerefly_session::Session;
use dronerefly_viewer::panels::frames::FramesOptions;
#[cfg(any(test, target_os = "macos"))]
use dronerefly_viewer::panels::map::MapOverlays;
use dronerefly_viewer::panels::map::{
    Basemap, Lighting, MapCamera, MapChoices, MapSources, MapValue, Projection,
};
use dronerefly_viewer::panels::View;
use dronerefly_viewer::ui::widgets::Tone;
use dronerefly_viewer::units::Units;
use dronerefly_viewer::{theme, Event, Settings, StickMode, Viewer, ViewerOptions};
use egui::{Rect, Stroke, Ui};
use serde::{Deserialize, Serialize};

use crate::docking::{self, Docking, Edit};
use crate::layouts::{self, Customize, Layouts, NEW_LAYOUT};
use crate::toasts::{self, Act, Toast};

/// What a user changes and finds again next time, as saved
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub theme: theme::Choice,
    pub units: Units,
    /// The layouts as they were left: the default ones when none, or saved by another version
    pub layouts: Option<Layouts>,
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
            layouts: None,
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

    fn of(settings: &Settings, layouts: &Layouts) -> Self {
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
            layouts: Some(layouts.clone()),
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

pub struct Workspace {
    pub viewer: Viewer,
    pub layouts: Layouts,
    toasts: Vec<Toast>,
}

impl Workspace {
    pub fn new(ctx: &egui::Context, session: Session, state: State, map: MapSources) -> Self {
        let options = ViewerOptions {
            settings: state.settings(),
            map,
            export: true,
            ..ViewerOptions::default()
        };
        Workspace {
            viewer: Viewer::new(ctx, session, options),
            layouts: state.layouts.and_then(Layouts::loaded).unwrap_or_default(),
            toasts: Vec::new(),
        }
    }

    /// What to keep for next time
    pub fn state(&self) -> State {
        State::of(self.viewer.settings(), &self.layouts)
    }

    /// Between frames, before drawing: the shortcuts, the viewer's work, the toasts. Gives what
    /// happened in the viewer, but its messages, which are toasts.
    pub fn logic(&mut self, ctx: &egui::Context) -> Vec<Event> {
        // The layouts of the open flight's profile; the last one's without a flight
        let profile = (self.viewer.session.flight())
            .map_or(self.layouts.profile(), |flight| Profile::of(&flight.meta));
        self.layouts.set_profile(profile);
        self.layouts.fit_to(self.viewer.session.flight());
        if self.viewer.session.flight().is_some() {
            if let Some(name) = self.layouts.opening.take() {
                let layouts = &self.layouts;
                let found = (layouts.shown().into_iter())
                    .find(|&i| layouts.tabs[i].name.eq_ignore_ascii_case(&name));
                if let Some(index) = found {
                    self.layouts.open(index);
                }
            }
        }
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
        if self.viewer.session.flight().is_some()
            && ctx.input_mut(|i| i.consume_shortcut(&NEW_LAYOUT))
        {
            self.layouts.add(None);
        }
        // ⌘1 to ⌘9 open a layout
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
                if let Some(&index) = self.layouts.shown().get(index) {
                    self.layouts.open(index);
                }
            }
        }
        self.viewer.shortcuts(ctx);
    }

    /// What the map of the open layout shows, for the menu bar: the first one when it has several
    #[cfg(any(test, target_os = "macos"))]
    pub fn map_overlays(&self) -> MapOverlays {
        let layout = self.layouts.active();
        layout.maps().first().map_or(layout.map, |(_, map)| *map)
    }

    /// A message for the user
    pub fn toast(&mut self, message: String, tone: Tone) {
        self.push_toast(message, tone, None);
    }

    fn push_toast(&mut self, message: String, tone: Tone, act: Option<Act>) {
        self.toasts.push(Toast {
            message,
            tone,
            // Set on the next frame, which knows the time
            until: f64::NAN,
            act,
        });
    }

    /// Back to the layouts of the first launch
    pub fn reset_layouts(&mut self) {
        self.layouts = Layouts::default();
        self.toast("The default layouts are back.".into(), Tone::Neutral);
    }

    /// The tabs of the layouts, in `max_width` at most: the main navigation. Nothing without a
    /// flight.
    pub fn layout_bar(&mut self, ui: &mut Ui, max_width: f32) {
        if self.viewer.session.flight().is_none() {
            return;
        }
        let removed = (self.layouts).with_shown(|layouts| layouts::bar(ui, layouts, max_width));
        if let Some(removed) = removed {
            // Offers to put it back
            let message = format!("The layout {} was deleted.", removed.name());
            self.push_toast(message, Tone::Neutral, Some(Act::Undo(removed)));
        }
    }

    /// The panels of the open layout, or the catalog when it has none
    pub fn panels(&mut self, ui: &mut Ui) {
        // The menus raised to hold in the window stop under the top bar
        self.viewer.set_menus_below(ui.ctx(), ui.max_rect().top());
        let others = self.layouts.others();
        let layout = self.layouts.active_mut();
        let map = layout.map;
        self.viewer.set_views(layout.views_mut(), map);
        // The group shown alone was closed or moved: everything shows again
        if let Some(tile) = layout.maximized {
            if layout.tree.tiles.get(tile).is_none() {
                layout.maximized = None;
                docking::restore(&mut layout.tree);
            }
        }
        let present = docking::panes(&layout.tree);
        if present.is_empty() {
            let flight = self.viewer.session.flight().map(|f| &**f);
            if let Some(pane) = docking::catalog_grid(ui, flight) {
                docking::add_pane(&mut layout.tree, None, View::new(pane));
            }
            return;
        }
        // A template's panels stay as they are: what would change them is undone, and offered
        // in a copy
        let before =
            (layout.is_template()).then(|| (docking::structure(&layout.tree), layout.tree.clone()));
        let mut edits = Vec::new();
        let mut docking = Docking {
            viewer: &mut self.viewer,
            present,
            others,
            edits: &mut edits,
            maximized: layout.maximized,
        };
        let area = ui.max_rect();
        layout.tree.ui(&mut docking, ui);
        // The frame's edge is around its line (1 point): the tiles touch it, with no margin
        round_corners(ui, area.expand(1.0));
        // A map added to this layout shows what the last one changed in it does
        let changed = self.viewer.end_views();
        let changed = layout
            .views()
            .find(|view| changed.contains(&view.id()) && view.map.is_some());
        if let Some(map) = changed.and_then(|view| view.map) {
            layout.map = map;
        }
        for edit in edits {
            let layout = self.layouts.active_mut();
            match edit {
                Edit::Add { to, pane } => {
                    docking::add_pane(&mut layout.tree, Some(to), View::new(pane));
                }
                Edit::Show(pane) => docking::show_pane(&mut layout.tree, pane),
                Edit::Move { tile, to } => self.layouts.move_pane(tile, to),
                Edit::Maximize(tile) => {
                    docking::maximize(&mut layout.tree, tile);
                    layout.maximized = Some(tile);
                }
                Edit::Restore => {
                    docking::restore(&mut layout.tree);
                    layout.maximized = None;
                }
            }
        }
        if let Some((structure, tree)) = before {
            let layout = self.layouts.active_mut();
            if docking::structure(&layout.tree) != structure {
                let changed = std::mem::replace(&mut layout.tree, tree);
                let message = format!(
                    "{} is a template: its panels stay as they are. A copy of it is yours to change.",
                    layout.name
                );
                let change = Customize::new(layout, changed);
                self.push_toast(
                    message,
                    Tone::Neutral,
                    Some(Act::Customize(Box::new(change))),
                );
            }
        }
    }

    /// The toasts, over everything
    pub fn toasts(&mut self, ui: &Ui) {
        match toasts::ui(&self.toasts, ui) {
            Some(toasts::Action::Act(index)) => match self.toasts.remove(index).act {
                Some(Act::Undo(removed)) => self.layouts.restore(removed),
                Some(Act::Customize(change)) => self.layouts.customize(*change),
                None => {}
            },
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

/// The open flight's name, then its date, in what room is left: the date goes first, then the name
pub fn flight_title(ui: &mut Ui, flight: &FlightLog) {
    let width = |text: &str, font: egui::FontId| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font, theme::ink())
            .size()
            .x
            + ui.spacing().item_spacing.x
    };
    let mut room = ui.available_width() - 16.0;
    let name = Some(title(flight)).filter(|text| {
        room -= width(text, theme::semibold(14.0));
        room >= 0.0
    });
    let date = flight
        .summary
        .start
        .map(|start| {
            let start = flight.meta.local_time(start).format("%Y-%m-%d %H:%M");
            format!("{start} {}", flight.meta.zone())
        })
        .filter(|text| {
            room -= width(text, theme::body(13.0));
            room >= 0.0
        });
    let label = |ui: &mut Ui, text: String, font: egui::FontId, color| {
        ui.add(
            egui::Label::new(egui::RichText::new(text).font(font).color(color)).selectable(false),
        );
    };
    if let Some(date) = date {
        label(ui, date, theme::body(13.0), theme::ink_3());
    }
    if let Some(name) = name {
        label(ui, name, theme::semibold(14.0), theme::ink());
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
    use dronerefly_viewer::panels::Pane;

    use super::*;

    fn workspace(state: State) -> Workspace {
        let ctx = egui::Context::default();
        Workspace::new(&ctx, Session::new(), state, MapSources::none())
    }

    /// As `panels` does before it draws
    fn set_views(workspace: &mut Workspace) {
        let layout = workspace.layouts.active_mut();
        let map = layout.map;
        workspace.viewer.set_views(layout.views_mut(), map);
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
            json.as_object_mut().unwrap().remove("layouts");
            json
        };
        assert_eq!(json(&workspace(state.clone()).state()), json(&state));
        // What is missing is the default
        let state: State = serde_json::from_str(r#"{"units": "imperial"}"#).unwrap();
        assert_eq!(state.units, Units::Imperial);
        assert!(state.layouts.is_none() && state.hints);
    }

    #[test]
    fn each_layout_keeps_what_its_map_shows() {
        let mut workspace = workspace(State::default());
        set_views(&mut workspace);
        // Flight, open first, then Data in 2D beside the frames
        let flight = workspace.layouts.active_mut();
        flight.change_maps(|map| (map.three_d, map.sticks) = (true, false));
        let data = (workspace.layouts.tabs.iter())
            .position(|l| l.template == Some(crate::templates::Template::Data))
            .unwrap();
        workspace.layouts.open(data);
        let data = workspace.map_overlays();
        assert!(!data.three_d && !data.telemetry && data.status);
        set_views(&mut workspace);
        workspace.layouts.open(0);
        set_views(&mut workspace);
        let flight = workspace.map_overlays();
        assert!(flight.three_d && !flight.sticks && flight.telemetry);
    }

    #[test]
    fn a_map_added_shows_what_the_last_one_of_the_layout_did() {
        let mut workspace = workspace(State::default());
        set_views(&mut workspace);
        let layout = workspace.layouts.active_mut();
        layout.change_maps(|map| map.sticks = false);
        let map = docking::find(&layout.tree, Pane::Map).unwrap();
        layout.tree.remove_recursively(map);
        assert!(!workspace.map_overlays().sticks);
        let layout = workspace.layouts.active_mut();
        docking::add_pane(&mut layout.tree, None, View::new(Pane::Map));
        set_views(&mut workspace);
        assert!(!workspace.map_overlays().sticks);
    }
}
