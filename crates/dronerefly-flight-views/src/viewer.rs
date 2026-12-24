//! The viewer: the session it shows and its clock, what every view of the flight shares, and what
//! happens to them between frames. Its host says which views there are, draws each where it wants
//! it with [`Viewer::show`], commands it, and reads its events.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use dronerefly_flight_map::Ground;
use dronerefly_model::analysis::Analysis;
use dronerefly_model::{Channel, Flight};
use dronerefly_session::{
    Apply, Call, Channels, CommandError, Direction, Dispatched, ErrorCode, Session, Stop,
};
use egui::Ui;
use serde_json::{json, Value};

use crate::jobs::Jobs;
use crate::panels::analyser::{self, AnalyserView};
use crate::panels::charts::{self, ChartsView};
use crate::panels::frames::{self, FramesOptions, FramesView};
use crate::panels::map::{
    self, Lighting, MapCamera, MapChoices, MapOverlays, MapSources, Maps, Projection, TileServer,
};
use crate::panels::scene::platform::ViewerPlatform;
use crate::panels::snapshots::SnapshotsView;
use crate::panels::sticks::StickMode;
use crate::panels::tuning;
use crate::panels::{
    attitude, details, events, proximity, sticks, Pane, View, ViewId, PANEL_MARGIN,
};
use crate::theme;
use crate::timeline;
use crate::ui::widgets;
use crate::units::Units;

/// The time between the frames of the playback: under a 60th of a second, so that the next one
/// is on the screen's next frame at 60 Hz, and on its second at 120 Hz
const PLAYBACK_FRAME: std::time::Duration = std::time::Duration::from_micros(14_000);
/// How far an arrow moves the playhead, in seconds
const ARROW_STEP: f64 = 10.0;

/// How a viewer starts
#[derive(Default)]
pub struct ViewerOptions {
    /// The colors of the host, one palette per theme: the viewer's own by default
    pub palettes: theme::Palettes,
    pub settings: Settings,
    /// Where the map's tiles come from
    pub map: MapSources,
    /// Whether the table offers its columns as a file, for the host to make:
    /// [`Event::ExportRequested`]
    pub export: bool,
}

/// What every view follows, and where the views added start from: the host keeps it where it
/// wants, from [`Viewer::settings`]
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub theme: theme::Choice,
    pub units: Units,
    /// The parts over the map named as the pointer goes over them
    pub hints: bool,
    /// The serial numbers shown only by their ends, and left out of the exports
    pub hide_serials: bool,
    /// Which axes each stick of the remote moves, over the map and in the sticks' panel
    pub stick_mode: StickMode,
    /// What was last chosen of a map, but what its view keeps
    pub map: MapChoices,
    /// The lines last hidden in each chart, as `chart/channel`
    pub hidden_lines: BTreeSet<String>,
    /// The columns last chosen for a table of the frames
    pub frames: FramesOptions,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: theme::Choice::default(),
            units: Units::default(),
            hints: true,
            hide_serials: false,
            stick_mode: StickMode::default(),
            map: MapChoices::default(),
            hidden_lines: BTreeSet::new(),
            frames: FramesOptions::default(),
        }
    }
}

/// What happened in the viewer, for its host: drained once per frame with [`Viewer::events`]
#[derive(Debug)]
#[non_exhaustive]
pub enum Event {
    /// A command whose work ran off the UI thread (opening a file) ended
    Finished {
        id: String,
        result: Result<Value, CommandError>,
    },
    /// What the user asked for in a view failed: why, to show
    Notified {
        message: String,
    },
    /// A flight opened: from its file, or given by the host
    FlightLoaded,
    FlightClosed,
    /// A flight file couldn't be opened
    FlightFailed {
        error: CommandError,
    },
    /// The user asked for the columns of the table as a file, which the host makes: only with
    /// [`ViewerOptions::export`]
    ExportRequested {
        channels: Vec<Channel>,
        /// The table's rows: every channel at a rate, or one stream as recorded
        rows: dronerefly_model::table::Rows,
    },
    /// The playhead moved, at most once per frame: seconds since the flight's first frame
    PlayheadChanged {
        t: f64,
    },
    PlayingChanged {
        playing: bool,
    },
    SpeedChanged {
        speed: f64,
    },
    SelectionChanged {
        selection: Option<Range<f64>>,
    },
    /// Channels came after the flight opened: those of the ground under it, the height above the
    /// ground and the ground's height. `channel_list` has them from now on.
    ChannelsChanged,
    /// The user asked for a spectrum analyser's curve as a file, which the host saves: only with
    /// [`ViewerOptions::export`]
    CurveExportRequested {
        name: String,
        csv: String,
    },
    /// The user asked for an image of the flight as a file, which the host saves: only with
    /// [`ViewerOptions::export`]
    ImageExportRequested {
        name: String,
        extension: &'static str,
        bytes: std::sync::Arc<[u8]>,
    },
    /// The user asked to put curves from files over a spectrum analyser: the host asks for the
    /// files and gives them to [`Viewer::import_curves`]. Only with [`ViewerOptions::export`]
    CurveImportRequested,
}

/// The end of a command's work, with the command's id
type Ran = (String, Result<Apply, CommandError>);

pub struct Viewer {
    /// The open flight and its clock, which the commands act on
    pub(crate) session: Session,
    /// When the playback last moved the playhead, on egui's clock: none while paused
    ticked: Option<f64>,
    /// Whether the table offers its columns as a file
    export: bool,
    /// The maps of the views
    maps: Maps,
    settings: Settings,
    palettes: theme::Palettes,
    charts: ChartsView,
    /// What the panels of the tuning worked out, by view
    tuning: tuning::TuningView,
    analyser: AnalyserView,
    /// The analyser the files of [`Event::CurveImportRequested`] are for, and whether it shows
    /// the density
    importing: Option<(ViewId, bool)>,
    /// What the tables of the frames keep, by view
    frames: HashMap<ViewId, FramesView>,
    /// The images of the flight, decoded
    snapshots: SnapshotsView,
    /// The ground under the open flight, from the elevation tiles
    ground: Ground,
    /// What the views ask for, run once they are drawn
    calls: Vec<Call>,
    /// The views whose options the user changed this frame
    changed: Vec<ViewId>,
    ctx: egui::Context,
    /// The work of the commands, off the UI thread
    jobs: Jobs<Ran>,
    /// What happened, until the host reads it
    events: Vec<Event>,
}

impl Viewer {
    /// A viewer with no flight yet: see [`Viewer::open`]. The map's renderer must be installed
    /// before ([`crate::install_map_renderer`]).
    pub fn new(ctx: &egui::Context, options: ViewerOptions) -> Self {
        let ViewerOptions {
            palettes,
            settings,
            map,
            export,
        } = options;
        theme::apply(ctx, &palettes, settings.theme);
        let elevation = map.elevation.clone();
        Viewer {
            session: Session::new(),
            ticked: None,
            export,
            maps: Maps::new(ctx, map, settings.map.clone()),
            settings,
            palettes,
            charts: ChartsView::default(),
            tuning: tuning::TuningView::default(),
            analyser: AnalyserView::default(),
            importing: None,
            frames: HashMap::new(),
            snapshots: SnapshotsView::new(ctx),
            ground: Ground::new(ViewerPlatform::of(ctx), elevation),
            calls: Vec::new(),
            changed: Vec::new(),
            ctx: ctx.clone(),
            jobs: Jobs::new(ctx),
            events: Vec::new(),
        }
    }

    /// First in a frame: the theme chosen, then the palette of the theme egui resolved from it
    /// and from the system, for everything drawn in this frame
    pub fn begin_frame(&mut self, ctx: &egui::Context) {
        if ctx.options(|o| o.theme_preference) != self.settings.theme.into() {
            ctx.set_theme(self.settings.theme);
        }
        theme::follow(ctx, &self.palettes);
        crate::ui::hint::set_shown(ctx, self.settings.hints);
    }

    /// What was chosen, to keep for next time
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Follows from the next frame on
    pub fn set_theme(&mut self, theme: theme::Choice) {
        self.settings.theme = theme;
        self.ctx.request_repaint();
    }

    pub fn set_units(&mut self, units: Units) {
        self.settings.units = units;
        self.ctx.request_repaint();
    }

    /// Keeps the panels' menus under `top`, where the host's own bars end: a menu raised to hold
    /// in the window stops there. By default they go up to the window's top.
    #[doc(hidden)]
    pub fn set_menus_below(&mut self, ctx: &egui::Context, top: f32) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(crate::ui::MENUS_BELOW), top));
    }

    /// Whether the parts over the map are named as the pointer goes over them
    pub fn set_hints(&mut self, hints: bool) {
        self.settings.hints = hints;
        self.ctx.request_repaint();
    }

    /// Whether the serial numbers are shown only by their ends
    pub fn set_hide_serials(&mut self, hide: bool) {
        self.settings.hide_serials = hide;
        self.ctx.request_repaint();
    }

    /// Which axes each stick of the remote moves
    pub fn set_stick_mode(&mut self, mode: StickMode) {
        self.settings.stick_mode = mode;
        self.ctx.request_repaint();
    }

    /// How every map draws the world far out
    pub fn set_map_projection(&mut self, projection: Projection) {
        self.settings.map.projection = projection;
        self.maps.set_projection(projection);
        self.ctx.request_repaint();
    }

    /// The light of every map
    pub fn set_map_lighting(&mut self, lighting: Lighting) {
        self.settings.map.lighting = lighting;
        self.maps.set_lighting(lighting);
        self.ctx.request_repaint();
    }

    /// Whether every map shows the trees, where its vector tiles hold them
    pub fn set_map_trees(&mut self, trees: bool) {
        self.settings.map.trees = trees;
        self.maps.set_trees(trees);
        self.ctx.request_repaint();
    }

    /// Whether the buildings of every map have windows on their walls
    pub fn set_map_windows(&mut self, windows: bool) {
        self.settings.map.windows = windows;
        self.maps.set_windows(windows);
        self.ctx.request_repaint();
    }

    /// Whether the buildings of every map cast shadows
    pub fn set_map_shadows(&mut self, shadows: bool) {
        self.settings.map.shadows = shadows;
        self.maps.set_shadows(shadows);
        self.ctx.request_repaint();
    }

    /// How the camera of every map moves with the aircraft
    pub fn set_map_camera(&mut self, camera: MapCamera) {
        self.settings.map.camera = camera;
        self.maps.set_camera(camera);
        self.ctx.request_repaint();
    }

    /// Every map nearer for a factor below 1, farther above, as their zoom buttons: in a short
    /// glide
    pub fn zoom_maps(&mut self, factor: f32) {
        self.maps.zoom_by(factor);
        self.ctx.request_repaint();
    }

    /// The imagery draped on the land, none for a plain color: the land is fetched again
    pub fn set_map_imagery(&mut self, imagery: Option<TileServer>) {
        self.maps.set_imagery(imagery);
        self.ctx.request_repaint();
    }

    /// The vector tiles the maps and their buildings are made of, none to leave them out: what
    /// was made of the others is made again
    pub fn set_map_vector(&mut self, vector: Option<TileServer>) {
        self.maps.set_vector(vector);
        self.ctx.request_repaint();
    }

    /// Takes the trees from vector tiles of their own, or without, from those of the map
    pub fn set_map_tree_tiles(&mut self, trees: Option<TileServer>) {
        self.maps.set_tree_tiles(trees);
        self.ctx.request_repaint();
    }

    /// What the map of a view chose that the view doesn't keep: its camera, its land, its
    /// projection, its buildings and its values. None until [`Viewer::set_views`] gave the view.
    pub fn map_choices(&self, view: ViewId) -> Option<MapChoices> {
        self.maps.choices_of(view)
    }

    /// Sets them for the map of this view alone
    pub fn set_map_choices(&mut self, view: ViewId, choices: &MapChoices) {
        self.maps.set_choices_of(view, choices);
        self.settings.map = self.maps.choices().clone();
        self.ctx.request_repaint();
    }

    /// Brings the map of a view back to the whole flight
    pub fn fit_map(&mut self, view: ViewId) {
        if let Some(map) = self.maps.get_mut(view) {
            map.fit();
            self.ctx.request_repaint();
        }
    }

    /// Brings the map of a view nearer, by a factor above 1, or further
    pub fn zoom_map(&mut self, view: ViewId, factor: f32) {
        if let Some(map) = self.maps.get_mut(view) {
            // The map's own factor is that of the distance
            map.zoom_by(1.0 / factor);
            self.ctx.request_repaint();
        }
    }

    /// Draws in other colors from the next frame on
    pub fn set_palettes(&mut self, ctx: &egui::Context, palettes: theme::Palettes) {
        theme::set_palettes(ctx, &palettes);
        self.palettes = palettes;
    }

    /// Shows a flight, in place of the one open: that of a log, as `dronerefly-flight-log` reads it,
    /// or of a `.refly`
    pub fn open(&mut self, flight: impl Into<Arc<Flight>>) {
        self.session.set_flight(flight);
        self.ctx.request_repaint();
    }

    pub fn close(&mut self) {
        self.session.close_flight();
        self.ctx.request_repaint();
    }

    pub fn flight(&self) -> Option<&Arc<Flight>> {
        self.session.flight()
    }

    /// The channels of the flight, with those of the ground under it once its relief came: the height
    /// above the ground
    pub fn channels(&self) -> Option<Channels<'_>> {
        self.session.channels()
    }

    #[doc(hidden)]
    pub fn ground(&self) -> Option<&Arc<Flight>> {
        self.session.ground()
    }

    /// What the channels come to beyond the flight's summary, its highest altitude from the ground's
    /// when the log has none
    pub fn analysis(&self) -> Option<Analysis> {
        self.session.analysis()
    }

    /// Plays from the playhead, or from the start at the end
    pub fn play(&mut self) {
        self.session.play();
        self.ctx.request_repaint();
    }

    pub fn pause(&mut self) {
        self.session.pause();
        self.ctx.request_repaint();
    }

    pub fn is_playing(&self) -> bool {
        self.session.is_playing()
    }

    /// Where the playhead is, in seconds since the start of the flight
    pub fn time(&self) -> f64 {
        self.session.playhead()
    }

    /// Moves the playhead, in seconds since the start of the flight
    pub fn seek(&mut self, t: f64) {
        self.session.seek(t);
        self.ctx.request_repaint();
    }

    /// Moves the playhead to the next or the previous event, or change of flight mode
    pub fn step(&mut self, direction: Direction, to: Stop) {
        self.session.step(direction, to);
        self.ctx.request_repaint();
    }

    pub fn speed(&self) -> f64 {
        self.session.speed()
    }

    /// The speed of the playback, from 0.1 to 10 times real time
    pub fn set_speed(&mut self, speed: f64) {
        self.session.set_speed(speed);
    }

    /// The range of time selected, which the analyses work over
    pub fn selection(&self) -> Option<Range<f64>> {
        self.session.selection()
    }

    pub fn set_selection(&mut self, selection: Option<Range<f64>>) {
        self.session.set_selection(selection);
        self.ctx.request_repaint();
    }

    /// Between frames, before drawing: the work that ended and the playback
    #[profiling::function]
    pub fn logic(&mut self, ctx: &egui::Context) {
        for ended in self.jobs.poll() {
            // A job that panics ends with an error of its command: `spawn_or` below
            let Ok((id, done)) = ended else { continue };
            let result = self.session.apply(done);
            if let ("flight_open", Err(error)) = (id.as_str(), &result) {
                let error = error.clone();
                self.events.push(Event::FlightFailed { error });
            }
            self.events.push(Event::Finished { id, result });
        }
        // The ground's channels once its tiles came, for the panels and the commands alike
        if let Some(ground) = self.ground.update(self.session.flight()) {
            self.session.set_ground(ground);
        }
        if self.session.is_playing() {
            // The time since the last tick, by the clock: egui's `stable_dt` is a fixed 60th of a
            // second after a repaint asked with a delay, as below, however soon the frame comes.
            // A long frame (the window was hidden) doesn't jump the playhead.
            let now = ctx.input(|i| i.time);
            let dt = self.ticked.map_or(0.0, |ticked| now - ticked);
            self.ticked = Some(now);
            self.session.tick(dt.clamp(0.0, 0.1));
            // At 60 frames a second, not at the screen's 120: the log has ten values a second,
            // the frames between them only cost. Asked a little early, so that a 120 Hz screen
            // draws every other frame rather than missing one in two.
            ctx.request_repaint_after(PLAYBACK_FRAME);
        } else {
            self.ticked = None;
        }
    }

    /// Runs a command of the session: its result when it ran at once, `None` when its work runs
    /// off the UI thread, whose result comes as [`Event::Finished`]
    pub fn execute(&mut self, call: Call) -> Option<Result<Value, CommandError>> {
        let id = call.id.clone();
        match self.session.dispatch(call) {
            Dispatched::Done(result) => Some(result),
            Dispatched::Work(work) => {
                let failed_id = id.clone();
                self.jobs
                    .spawn_or(async move { (id, work.await) }, move |message| {
                        (
                            failed_id,
                            Err(CommandError::new(ErrorCode::Internal, message)),
                        )
                    });
                None
            }
        }
    }

    /// What happened since the last time: the host reads it once per frame
    pub fn events(&mut self) -> Vec<Event> {
        let changes = self.session.changes();
        if changes.flight {
            self.events.push(match self.session.flight() {
                Some(_) => Event::FlightLoaded,
                None => Event::FlightClosed,
            });
        }
        if changes.playhead {
            let t = self.session.playhead();
            self.events.push(Event::PlayheadChanged { t });
        }
        if changes.playing {
            let playing = self.session.is_playing();
            self.events.push(Event::PlayingChanged { playing });
        }
        if changes.speed {
            let speed = self.session.speed();
            self.events.push(Event::SpeedChanged { speed });
        }
        if changes.selection {
            let selection = self.session.selection();
            self.events.push(Event::SelectionChanged { selection });
        }
        if changes.ground && self.session.ground().is_some() {
            self.events.push(Event::ChannelsChanged);
        }
        std::mem::take(&mut self.events)
    }

    /// Runs a command the views asked for: its error is a message for the user
    fn run(&mut self, call: Call) {
        if let Some(Err(error)) = self.execute(call) {
            self.events.push(Event::Notified {
                message: error.for_people(),
            });
            // For the host to read it
            self.ctx.request_repaint();
        }
    }

    /// Whether work of a command runs, or the map or the ground still loads what it shows
    pub fn is_busy(&self) -> bool {
        self.jobs.is_busy() || self.maps.is_loading() || self.ground.is_loading()
    }

    /// What the analyses work over: the selection, the whole flight without one
    fn analysed(&self) -> (f64, f64) {
        self.session
            .selection()
            .map_or((self.session.start(), self.session.end()), |range| {
                (range.start, range.end)
            })
    }

    /// Curves from files for the analyser that asked for them: `(name, text)`. What went wrong,
    /// by file.
    pub fn import_curves(&mut self, files: Vec<(String, String)>) -> Vec<String> {
        let Some((view, density)) = self.importing.take() else {
            return Vec::new();
        };
        self.ctx.request_repaint();
        self.analyser.import(view, density, files)
    }

    /// The keys of the playback, for a host that wants them: Space, and the arrows to move the
    /// playhead by a few seconds, with Shift to the events, with Alt to the changes of flight
    /// mode. Not while the user types.
    pub fn shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        if !typing
            && self.session.flight().is_some()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space))
        {
            let id = if self.session.is_playing() {
                "playback_pause"
            } else {
                "playback_play"
            };
            self.run(Call::new(id, json!({})));
        }
        if typing || self.session.flight().is_none() {
            return;
        }
        if let Some(flight) = self.session.flight() {
            self.snapshots.shortcuts(ctx, flight);
        }
        // I and O: the selection's start and end at the playhead, again to take it off; what the
        // analyses work over
        for (key, start) in [(egui::Key::I, true), (egui::Key::O, false)] {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                let (first, last) = (self.session.start(), self.session.end());
                let at = self.session.playhead();
                let range = mark(self.session.selection(), (first, last), at, start);
                let call = match range {
                    Some(range) => Call::new(
                        "selection_set",
                        json!({ "from": range.start, "to": range.end }),
                    ),
                    None => Call::new("selection_clear", json!({})),
                };
                self.run(call);
            }
        }
        for (key, direction, sign) in [
            (egui::Key::ArrowLeft, "previous", -1.0),
            (egui::Key::ArrowRight, "next", 1.0),
        ] {
            let params = json!({ "direction": direction });
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                let t = self.session.playhead() + sign * ARROW_STEP;
                self.run(Call::new("playback_seek", json!({ "t": t })));
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, key)) {
                self.run(Call::new("playback_step_event", params));
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, key)) {
                self.run(Call::new("playback_step_flight_mode", params));
            }
        }
    }

    /// The views there are from now on, with or without a flight: each is given the options it
    /// doesn't have yet, `map` for a map, what was last chosen for the others. A map takes over
    /// the land and the camera of one that left.
    pub fn set_views<'a>(&mut self, views: impl Iterator<Item = &'a mut View>, map: MapOverlays) {
        let mut maps: Vec<(ViewId, MapOverlays)> = Vec::new();
        for view in views {
            view.settle(map, &self.settings.hidden_lines, &self.settings.frames);
            maps.extend(view.map.map(|map| (view.id(), map)));
        }
        // Always in the same order
        maps.sort_by_key(|(id, _)| *id);
        self.maps.show(&maps);
        self.settings.map = self.maps.choices().clone();
    }

    /// Draws a view in `ui`, one of those given to [`Viewer::set_views`]
    #[profiling::function]
    pub fn show(&mut self, ui: &mut Ui, view: &mut View) {
        let id = view.id();
        if let (Pane::Map, Some(_), Some(map)) =
            (view.pane, self.session.flight(), self.maps.get_mut(id))
        {
            let snapshot = map::ui(
                ui,
                map,
                &self.session,
                self.session.ground().map(|g| &**g),
                self.settings.units,
                self.settings.stick_mode,
                &mut self.calls,
            );
            if let Some(overlays) = self.maps.changed(id) {
                view.map = Some(overlays);
                self.changed.push(id);
            }
            self.settings.map = self.maps.choices().clone();
            if let Some((flight, t)) = self.session.flight().zip(snapshot) {
                self.snapshots.preview(ui, flight, t);
            }
            return;
        }
        // A chart runs closer to its panel's edges: its axes have room of their own
        let margin = match view.pane {
            // The lanes of the states scroll up and down: under the top edge, their bar in the
            // right margin, on the edge
            Pane::Chart(charts::Chart::States) => egui::Margin {
                left: 6,
                right: 10,
                top: 0,
                bottom: 4,
            },
            Pane::Chart(_) => egui::Margin {
                left: 6,
                right: 10,
                top: 4,
                bottom: 4,
            },
            // The tuning's plots and maps as close to their edges as the charts, their controls
            // as far from the top as from the right
            Pane::Analyser | Pane::StepResponse => egui::Margin {
                left: 6,
                right: 6,
                top: 6,
                bottom: 4,
            },
            // A list scrolls to its panel's edges, its margin inside what scrolls
            Pane::Events
            | Pane::Snapshots
            | Pane::Details
            | Pane::BatteryDetails
            | Pane::Frames => egui::Margin::ZERO,
            _ => egui::Margin::same(PANEL_MARGIN),
        };
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            match (&mut view.pane, self.session.flight()) {
                (Pane::Chart(chart), Some(_)) => {
                    let options = view.chart.get_or_insert_default();
                    let before = options.clone();
                    charts::ui(
                        ui,
                        &mut self.charts,
                        id,
                        options,
                        &self.session,
                        self.session.ground(),
                        self.settings.units,
                        &mut self.calls,
                        chart,
                    );
                    if *options != before {
                        options.keep(*chart, &mut self.settings.hidden_lines);
                        self.changed.push(id);
                    }
                }
                (Pane::Analyser, Some(flight)) => {
                    let options = view.analyser.get_or_insert_default();
                    let before = options.clone();
                    let mut requests = Vec::new();
                    let range = self.analysed();
                    let playhead = self.session.playhead();
                    let analyser = &mut self.analyser;
                    let seek = analyser::ui(
                        ui,
                        analyser,
                        id,
                        options,
                        flight,
                        range,
                        playhead,
                        &mut requests,
                    );
                    if let Some(t) = seek {
                        self.calls
                            .push(Call::new("playback_seek", json!({ "t": t })));
                    }
                    let density = options.kind == analyser::Kind::Density;
                    if *options != before {
                        self.changed.push(id);
                    }
                    for (view, request) in requests.into_iter().filter(|_| self.export) {
                        self.events.push(match request {
                            analyser::Request::Export { name, csv } => {
                                Event::CurveExportRequested { name, csv }
                            }
                            analyser::Request::Import => {
                                self.importing = Some((view, density));
                                Event::CurveImportRequested
                            }
                        });
                        self.ctx.request_repaint();
                    }
                }
                (Pane::StepResponse, Some(flight)) => {
                    let options = view.step.get_or_insert_default();
                    let before = options.clone();
                    let shown = self.charts.time_shown(flight, self.session.playhead());
                    tuning::ui(ui, &mut self.tuning, id, options, flight, shown);
                    if *options != before {
                        self.changed.push(id);
                    }
                }
                (Pane::Attitude, Some(flight)) => {
                    attitude::ui(ui, flight, self.session.playhead(), view.airframe)
                }
                (Pane::Sticks, Some(flight)) => sticks::ui(
                    ui,
                    flight,
                    self.session.playhead(),
                    self.settings.stick_mode,
                ),
                (Pane::Proximity, Some(flight)) => {
                    proximity::ui(ui, flight, self.session.playhead(), self.settings.units)
                }
                (Pane::Events, Some(flight)) => events::ui(
                    ui,
                    flight,
                    self.session.playhead(),
                    self.settings.units,
                    &mut self.calls,
                ),
                (Pane::Snapshots, Some(flight)) => {
                    self.snapshots
                        .ui(ui, flight, self.session.playhead(), &mut self.calls)
                }
                (pane @ (Pane::Details | Pane::BatteryDetails), Some(flight)) => {
                    let part = match pane {
                        Pane::Details => details::Part::All,
                        _ => details::Part::Batteries,
                    };
                    let channels = Channels {
                        flight,
                        ground: self.session.ground().map(|ground| &**ground),
                    };
                    details::ui(
                        ui,
                        channels,
                        self.settings.units,
                        self.settings.hide_serials,
                        part,
                    )
                }
                (Pane::Frames, Some(_)) => {
                    let options = view.frames.get_or_insert_default();
                    let before = options.clone();
                    let export = frames::ui(
                        ui,
                        self.frames.entry(id).or_default(),
                        options,
                        &self.session,
                        self.settings.units,
                        self.export,
                        &mut self.calls,
                    );
                    if let Some(channels) = export {
                        let rows = options.rows.clone();
                        self.events.push(Event::ExportRequested { channels, rows });
                        // For the host to read it
                        self.ctx.request_repaint();
                    }
                    if *options != before {
                        self.settings.frames = options.clone();
                        self.changed.push(id);
                    }
                }
                (Pane::Unknown, _) => {}
                (pane, Some(_)) => {
                    widgets::placeholder(ui, pane.icon(), pane.title(), "Coming in the viewer v0.1")
                }
                (pane, None) => {
                    widgets::placeholder(ui, pane.icon(), pane.title(), "No flight open")
                }
            }
        });
    }

    /// Once every view is drawn: runs what they asked for, and gives those whose options the
    /// user changed
    pub fn end_views(&mut self) -> Vec<ViewId> {
        self.charts.end_frame(&self.ctx);
        if let Some(flight) = self.session.flight() {
            let save = self.snapshots.enlarged(&self.ctx, flight, self.export);
            if let Some(save) = save {
                self.events.push(Event::ImageExportRequested {
                    name: save.name,
                    extension: save.extension,
                    bytes: save.bytes,
                });
                self.ctx.request_repaint();
            }
        }
        for call in std::mem::take(&mut self.calls) {
            self.run(call);
        }
        std::mem::take(&mut self.changed)
    }

    /// Shows an image of the flight large, over the app: that of a place in the panel of the
    /// snapshots, from 0
    #[doc(hidden)]
    pub fn enlarge_snapshot(&mut self, place: usize) {
        if let Some(flight) = self.session.flight() {
            self.snapshots.enlarge(flight, place);
        }
    }

    /// The timeline: the playback controls and the time bar
    pub fn timeline(&mut self, ui: &mut Ui) {
        for call in timeline::ui(&self.session, ui) {
            self.run(call);
        }
    }

    /// Whether the panels offer their files from now on, as [`ViewerOptions::export`]
    pub fn set_export(&mut self, export: bool) {
        self.export = export;
    }

    /// Leaves the shadows of the buildings and the trees out of the maps from now on, whatever the
    /// settings say, or not: for a small device, which they would slow down
    #[doc(hidden)]
    pub fn keep_maps_simple(&mut self, simple: bool) {
        self.maps.keep_simple(simple);
    }

    /// The timeline for a thumb on a narrow screen, on two lines
    #[doc(hidden)]
    pub fn touch_timeline(&mut self, ui: &mut Ui) {
        for call in timeline::touch(&self.session, ui) {
            self.run(call);
        }
    }
}

/// The selection once its start (or its end) is marked at `at`: the other end kept, the flight's
/// own where there was none, or the start past it; marked again where it is, it goes back to
/// the flight's, and the selection is gone once both are
fn mark(
    selection: Option<Range<f64>>,
    (first, last): (f64, f64),
    at: f64,
    start: bool,
) -> Option<Range<f64>> {
    let (from, to) = selection.map_or((first, last), |range| (range.start, range.end));
    let same = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let (from, to) = match start {
        true if same(from, at) => (first, to),
        true if at >= to => (at, last),
        true => (at, to),
        false if same(to, at) => (from, last),
        false if at <= from => (first, at),
        false => (from, at),
    };
    (!(same(from, first) && same(to, last)) && to > from).then_some(from..to)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_and_out_mark_the_selection_and_take_it_off_again() {
        let flight = (0.0, 100.0);
        let selection = mark(None, flight, 20.0, true);
        assert_eq!(selection, Some(20.0..100.0));
        let selection = mark(selection, flight, 60.0, false);
        assert_eq!(selection, Some(20.0..60.0));
        // An end before the start starts again from the flight's
        assert_eq!(
            mark(selection.clone(), flight, 10.0, false),
            Some(0.0..10.0)
        );
        // A start past the end runs to the flight's
        assert_eq!(
            mark(selection.clone(), flight, 80.0, true),
            Some(80.0..100.0)
        );
        // Marked again where it is: back to the flight's, and then nothing
        let selection = mark(selection, flight, 20.0, true);
        assert_eq!(selection, Some(0.0..60.0));
        assert_eq!(mark(selection, flight, 60.0, false), None);
    }

    fn viewer() -> Viewer {
        let ctx = egui::Context::default();
        let options = ViewerOptions {
            map: MapSources::none(),
            ..ViewerOptions::default()
        };
        Viewer::new(&ctx, options)
    }

    /// The flight of a log, of 304 s
    fn flight() -> std::sync::Arc<dronerefly_model::Flight> {
        use dronerefly_import::{importer_for, ImportContext};
        let log = include_bytes!("../../../tests/fixtures/v11_spark.txt");
        let importer = importer_for("spark.txt", log).unwrap();
        importer
            .import(log, &ImportContext::default())
            .unwrap()
            .into()
    }

    #[test]
    fn the_session_changes_are_events() {
        let mut viewer = viewer();
        viewer.session.set_flight(flight());
        assert!(matches!(viewer.events().as_slice(), [Event::FlightLoaded]));
        viewer
            .execute(Call::new("playback_seek", json!({ "t": 12 })))
            .unwrap()
            .unwrap();
        viewer
            .execute(Call::new("playback_seek", json!({ "t": 15 })))
            .unwrap()
            .unwrap();
        assert!(matches!(
            viewer.events().as_slice(),
            [Event::PlayheadChanged { t }] if *t == 15.0
        ));
        viewer.session.close_flight();
        // The playhead back to 0 with it
        assert!(matches!(
            viewer.events().as_slice(),
            [Event::FlightClosed, Event::PlayheadChanged { .. }]
        ));
    }

    #[test]
    fn a_host_drives_the_playback_without_commands() {
        let mut viewer = viewer();
        // Nothing without a flight
        viewer.play();
        viewer.set_selection(Some(1.0..2.0));
        assert!(!viewer.is_playing() && viewer.selection().is_none());

        viewer.open(flight());
        viewer.seek(12.0);
        viewer.set_speed(2.0);
        viewer.play();
        assert_eq!((viewer.time(), viewer.speed()), (12.0, 2.0));
        assert!(viewer.is_playing());
        viewer.step(Direction::Next, Stop::Event);
        assert!(viewer.time() > 12.0);
        viewer.seek(1e9);
        assert_eq!(viewer.time(), viewer.flight().unwrap().end());
        viewer.close();
        assert!(viewer.flight().is_none() && viewer.time() == 0.0);
    }

    #[test]
    fn the_playback_follows_the_clock_at_any_frame_rate() {
        let mut viewer = viewer();
        viewer.session.set_flight(flight());
        let ctx = egui::Context::default();
        let mut time = 0.0;
        for rate in [30, 60, 120, 240] {
            for (id, params) in [
                ("playback_seek", json!({ "t": 5 })),
                ("playback_play", json!({})),
            ] {
                viewer.execute(Call::new(id, params)).unwrap().unwrap();
            }
            // The frame it starts on, then two seconds of them
            for _ in 0..=2 * rate {
                let input = egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| viewer.logic(ui.ctx()));
                output.textures_delta.clear();
                time += 1.0 / f64::from(rate);
            }
            let t = viewer.session.playhead();
            assert!((t - 7.0).abs() < 1e-6, "{t} at {rate} frames a second");
            viewer
                .execute(Call::new("playback_pause", json!({})))
                .unwrap()
                .unwrap();
            viewer.logic(&ctx);
            // Paused for long: nothing to catch up
            time += 60.0;
        }
    }

    #[test]
    fn a_view_added_starts_from_what_was_last_chosen() {
        let mut viewer = viewer();
        viewer.settings.hidden_lines.insert("height/a".into());
        viewer.settings.frames.columns = Some(vec!["gnss_satellites".into()]);
        let panes = [Pane::Map, Pane::Chart(charts::Chart::Height), Pane::Frames];
        let mut views = panes.map(View::new);
        let map = MapOverlays {
            legend: false,
            ..MapOverlays::default()
        };
        viewer.set_views(views.iter_mut(), map);
        let [of_map, chart, frames] = &views;
        assert_eq!(of_map.map, Some(map));
        assert!(chart.chart.as_ref().unwrap().hidden.contains("a"));
        assert_eq!(frames.frames.as_ref(), Some(&viewer.settings.frames));
    }

    #[test]
    fn a_camera_set_is_kept_until_2d_leaves_the_eyes_it_sees_from() {
        let mut viewer = viewer();
        let mut views = [View::new(Pane::Map)];
        let three_d = MapOverlays {
            three_d: true,
            ..MapOverlays::default()
        };
        viewer.set_map_camera(MapCamera::Fpv);
        viewer.set_views(views.iter_mut(), three_d);
        assert_eq!(viewer.settings().map.camera, MapCamera::Fpv);
        views[0].map = Some(MapOverlays::default());
        viewer.set_views(views.iter_mut(), three_d);
        assert_eq!(viewer.settings().map.camera, MapCamera::Free);
    }
}
