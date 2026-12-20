//! The spectrum analyser: the frequencies of any channel over the selection, the whole flight
//! without one. Worked out once for what it is shown, as Blackbox Explorer does, and kept while
//! the playhead moves.
//!
//! - Seven analyses: the amplitude or the power spectral density by frequency, each also by
//!   throttle and by the motors' speed, and the gyro's error by setpoint.
//! - The filters the log's settings set over them: all, those of the gyro, the D term or the
//!   yaw, none, or those of the channel shown.
//! - Other channels over the amplitude or the density to compare, and curves from files: as many
//!   as six in all, the files exported from it in the same way.

use std::collections::HashMap;
use std::sync::Arc;

use dronerefly_model::analyser::{
    Curve, ErrorBySetpoint, Measure, Records, Versus, VersusMap, DENSITY_SEGMENT,
    DENSITY_SEGMENT_MIN, VERSUS_ROWS,
};
use dronerefly_model::{
    Angle, Channel, ChannelKind, Filter, FilterInput, FilterKind, FlightLog, Term,
};
use egui::{Color32, Pos2, Rect, Stroke, Ui, Vec2};
use egui_plot::{AxisHints, Bar, BarChart, HoverPosition, Line, Plot, PlotPoints, Span, VLine};
use serde::{Deserialize, Serialize};

use super::charts::axis;
use super::charts::DASHED;
use super::tuning::{heat, readout, Part, CUTOFF, MOTOR_LINE};
use super::ViewId;
use crate::theme::{self, Hue};
use crate::ui::widgets;

/// What the analyser shows
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Frequency,
    FrequencyByThrottle,
    FrequencyByRpm,
    Density,
    DensityByThrottle,
    DensityByRpm,
    ErrorBySetpoint,
}

const KINDS: [(Kind, &str); 7] = [
    (Kind::Frequency, "Frequency"),
    (Kind::FrequencyByThrottle, "Freq. vs throttle"),
    (Kind::FrequencyByRpm, "Freq. vs RPM"),
    (Kind::Density, "Power spectral density"),
    (Kind::DensityByThrottle, "PSD vs throttle"),
    (Kind::DensityByRpm, "PSD vs RPM"),
    (Kind::ErrorBySetpoint, "Error vs setpoint"),
];

impl Kind {
    fn map(self) -> Option<(Versus, Measure)> {
        match self {
            Kind::FrequencyByThrottle => Some((Versus::Throttle, Measure::Amplitude)),
            Kind::FrequencyByRpm => Some((Versus::Rpm, Measure::Amplitude)),
            Kind::DensityByThrottle => Some((Versus::Throttle, Measure::Density)),
            Kind::DensityByRpm => Some((Versus::Rpm, Measure::Density)),
            _ => None,
        }
    }

    /// Whether it shows curves, which others can be compared with
    fn has_curves(self) -> bool {
        matches!(self, Kind::Frequency | Kind::Density)
    }
}

/// The filters drawn over the spectra
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overlay {
    #[default]
    All,
    Gyro,
    DTerm,
    Yaw,
    None,
    /// Those of what the channel is: the gyro's for the gyro, the D term's for it, the yaw's too
    /// for an axis of yaw
    Auto,
}

const OVERLAYS: [(Overlay, &str); 6] = [
    (Overlay::All, "All filters"),
    (Overlay::Gyro, "Gyro filters"),
    (Overlay::DTerm, "D term filters"),
    (Overlay::Yaw, "Yaw filters"),
    (Overlay::None, "No filters"),
    (Overlay::Auto, "Filters of the channel"),
];

/// Curves at most, the channel's and those compared or from files
const CURVES: usize = 6;
/// Their colors, the channel's first
const CURVE_HUES: [Hue; CURVES] = [
    Hue::Blue,
    Hue::Amber,
    Hue::Purple,
    Hue::Pink,
    Hue::Teal,
    Hue::Orange,
];
/// The amplitude's highest peak is looked for from there, under it the sticks move the gyro
const FREQUENCY_PEAK_FROM: f64 = 100.0;
const DENSITY_PEAK_FROM: f64 = 50.0;
/// The filters over the curves, on the panel's ground: the green of the maps' cutoffs, dark
/// enough on a light one
fn filter_ink() -> Color32 {
    theme::hue(Hue::Green)
}
/// The amplitude's scale is set from there: under it the sticks go far above the noise
const SCALE_FROM: f64 = 5.0;
/// The error by setpoint shows at least this much, and its parts
const ERROR_SHOWN: f64 = 100.0;
const ERROR_GROUPS: usize = 10;

/// The choices of an analyser, kept with its layout
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnalyserOptions {
    pub kind: Kind,
    /// The channel analysed by each kind, by its id: each keeps its own
    pub channels: HashMap<Kind, String>,
    pub overlay: Overlay,
    /// The power spectral density's segments, as a power of two
    pub segment: u32,
    /// Hann's window over the segments, else none
    pub hann: bool,
    /// The colors of the density's maps: from `min_db` black to `max_db` white, black too
    /// under `limit_db`
    pub max_db: f64,
    pub min_db: f64,
    pub limit_db: f64,
    /// How bright the amplitude's maps are
    pub gain: f64,
    /// Other channels over the curves, by their ids
    pub compared: Vec<String>,
}

impl Default for AnalyserOptions {
    fn default() -> Self {
        AnalyserOptions {
            kind: Kind::default(),
            channels: HashMap::new(),
            overlay: Overlay::default(),
            segment: DENSITY_SEGMENT,
            hann: true,
            max_db: 10.0,
            min_db: -40.0,
            limit_db: -40.0,
            gain: 1.0,
            compared: Vec::new(),
        }
    }
}

/// A curve from a file, of the amplitude or of the density
#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    pub name: String,
    pub density: bool,
    pub points: Vec<[f64; 2]>,
}

/// What the analyser asks of the host: files in and out
pub enum Request {
    /// A file of the curve shown, named so
    Export { name: String, csv: String },
    /// Files of curves to put over it
    Import,
}

type Key = (usize, Kind, String, Vec<String>, u32, bool, u64, u64);

#[derive(Clone)]
enum Worked {
    /// The channel's curve then those compared, each with its channel
    Curves(Vec<(Channel, Curve)>),
    Map(Arc<VersusMap>),
    Error(Arc<ErrorBySetpoint>, Angle),
    Nothing(&'static str),
}

/// What the analysers worked out, and the curves from files
#[derive(Default)]
pub struct AnalyserView {
    worked: HashMap<ViewId, (Key, Worked)>,
    imported: HashMap<ViewId, Vec<Imported>>,
}

impl AnalyserView {
    /// Curves from files for an analyser: `(name, text)`, the text as [`csv`] writes it. The
    /// errors, by file.
    pub fn import(
        &mut self,
        id: ViewId,
        density: bool,
        files: Vec<(String, String)>,
    ) -> Vec<String> {
        let curves = self.imported.entry(id).or_default();
        let mut errors = Vec::new();
        for (name, text) in files {
            match parse(&text) {
                Some(points) if curves.len() < CURVES => curves.push(Imported {
                    name: name.split('.').next().unwrap_or(&name).to_owned(),
                    density,
                    points,
                }),
                Some(_) => errors.push(format!("{name}: {CURVES} curves at most")),
                None => errors.push(format!("{name}: not a curve, as \"x,y\" lines")),
            }
        }
        errors
    }
}

/// The text of a curve: a line "x,y", then a line of hertz and value for each frequency
pub fn csv(curve: &Curve) -> String {
    let mut text = String::from("x,y\n");
    for (f, v) in curve.frequencies.iter().zip(&curve.values) {
        text.push_str(&format!("{f},{v}\n"));
    }
    text
}

fn parse(text: &str) -> Option<Vec<[f64; 2]>> {
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next()?.split(',').map(str::trim).collect();
    if head != ["x", "y"] {
        return None;
    }
    lines
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (x, y) = line.split_once(',')?;
            Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
        })
        .collect()
}

/// The channels a flight has that can be analysed: sampled, with numbers
fn channels(flight: &FlightLog) -> Vec<Channel> {
    let mut channels: Vec<Channel> = flight
        .channels()
        .filter(|channel| channel.info().kind == ChannelKind::Sampled)
        .filter(|channel| flight.sampled(*channel).is_some())
        .collect();
    channels.sort_by_key(|channel| channel.label());
    channels.dedup();
    channels
}

/// The roll gyro first shown: after its filters, unless the log has it before them far more
/// often, as an autopilot's batches of the gyro beside its slow log of it
fn roll_gyro(flight: &FlightLog, choices: &[Channel]) -> Option<Channel> {
    let rate = |channel: Channel| {
        let (timeline, _) = flight.sampled(channel)?;
        let duration = timeline.duration();
        (duration > 0.0).then(|| timeline.len() as f64 / duration)
    };
    let filtered = Some(Channel::Rate(Angle::Roll)).filter(|c| choices.contains(c));
    let unfiltered = Some(Channel::RateUnfiltered(Angle::Roll)).filter(|c| choices.contains(c));
    match (filtered, unfiltered) {
        (Some(f), Some(u)) if rate(u).unwrap_or(0.0) > 2.0 * rate(f).unwrap_or(0.0) => Some(u),
        (Some(f), _) => Some(f),
        (None, u) => u,
    }
}

/// The channels that a kind of analysis can be of, among those the flight has: the gyro of
/// each axis with a setpoint for the error against it, which is of the axis only, else any
fn choices(flight: &FlightLog, kind: Kind, available: &[Channel]) -> Vec<Channel> {
    match kind {
        Kind::ErrorBySetpoint => [Angle::Roll, Angle::Pitch, Angle::Yaw]
            .into_iter()
            .filter(|&axis| available.contains(&Channel::Rate(axis)))
            .filter(|&axis| flight.has(Channel::RateSetpoint(axis)))
            .map(Channel::Rate)
            .collect(),
        _ => available.to_vec(),
    }
}

/// How a choice of the menu of channels reads: the axis alone for the error against the
/// setpoint
fn choice_label(kind: Kind, channel: Channel) -> String {
    match (kind, axis_of(channel)) {
        (Kind::ErrorBySetpoint, Some(Angle::Roll)) => "Roll".into(),
        (Kind::ErrorBySetpoint, Some(Angle::Pitch)) => "Pitch".into(),
        (Kind::ErrorBySetpoint, Some(Angle::Yaw)) => "Yaw".into(),
        _ => channel.label(),
    }
}

/// The axis of a channel of one: its error is that of the axis
fn axis_of(channel: Channel) -> Option<Angle> {
    match channel {
        Channel::Rate(axis)
        | Channel::RateUnfiltered(axis)
        | Channel::RateSetpoint(axis)
        | Channel::Pid(_, axis)
        | Channel::PidSum(axis) => Some(axis),
        _ => None,
    }
}

/// The filters to draw over a channel
fn filters(flight: &FlightLog, overlay: Overlay, channel: Channel) -> Vec<Filter> {
    let all = flight.meta.tuning.iter().flat_map(|tuning| &tuning.filters);
    let auto = |input: FilterInput| match input {
        FilterInput::Gyro => matches!(channel, Channel::Rate(_) | Channel::RateUnfiltered(_)),
        FilterInput::DTerm => matches!(channel, Channel::Pid(Term::D, _)),
        FilterInput::Yaw => axis_of(channel) == Some(Angle::Yaw),
    };
    all.filter(|filter| filter.kind != FilterKind::MotorNotch)
        .filter(|filter| match overlay {
            Overlay::All => true,
            Overlay::Gyro => filter.input == FilterInput::Gyro,
            Overlay::DTerm => filter.input == FilterInput::DTerm,
            Overlay::Yaw => filter.input == FilterInput::Yaw,
            Overlay::None => false,
            Overlay::Auto => auto(filter.input),
        })
        .cloned()
        .collect()
}

/// A filter's name, as drawn by it
fn filter_name(filter: &Filter) -> String {
    let input = match filter.input {
        FilterInput::Gyro => "Gyro",
        FilterInput::DTerm => "D term",
        FilterInput::Yaw => "Yaw",
    };
    let shape = filter
        .shape
        .map_or(String::new(), |s| format!(" ({})", s.name()));
    match (filter.kind, filter.max_hz) {
        (FilterKind::Lowpass, Some(max)) => {
            format!("{input} LPF{shape} {:.0}–{max:.0} Hz", filter.hz)
        }
        (FilterKind::Lowpass, None) => format!("{input} LPF{shape} {:.0} Hz", filter.hz),
        (FilterKind::Notch, _) => match filter.cutoff_hz {
            Some(cutoff) => format!("{input} notch {:.0} Hz from {cutoff:.0}", filter.hz),
            None => format!("{input} notch {:.0} Hz", filter.hz),
        },
        (FilterKind::DynamicNotch, Some(max)) => {
            format!("{input} dynamic notch {:.0}–{max:.0} Hz", filter.hz)
        }
        _ => format!("{input} dynamic notch from {:.0} Hz", filter.hz),
    }
}

pub(crate) fn ui(
    ui: &mut Ui,
    view: &mut AnalyserView,
    id: ViewId,
    options: &mut AnalyserOptions,
    flight: &Arc<FlightLog>,
    range: (f64, f64),
    requests: &mut Vec<(ViewId, Request)>,
) {
    let available = channels(flight);
    let choices = choices(flight, options.kind, &available);
    let channel = (options.channels.get(&options.kind))
        .and_then(|id| Channel::from_id(id))
        .filter(|c| choices.contains(c))
        .or_else(|| roll_gyro(flight, &choices))
        .or_else(|| choices.first().copied());
    // As tight as the charts': the menus, the figures, the plot
    ui.spacing_mut().item_spacing.y = 2.0;
    controls(
        ui, view, id, options, flight, channel, &choices, &available, requests,
    );
    let Some(channel) = channel else {
        let why = match options.kind {
            Kind::ErrorBySetpoint => "This log has no gyro and setpoint on any axis",
            _ => "This flight has no channel to analyse",
        };
        widgets::placeholder(ui, crate::ui::icons::Icon::Chart, "Spectrum analyzer", why);
        return;
    };

    let compared: Vec<Channel> = match options.kind.has_curves() {
        true => (options.compared.iter())
            .filter_map(|id| Channel::from_id(id))
            .filter(|c| *c != channel && available.contains(c))
            .take(CURVES - 1)
            .collect(),
        false => Vec::new(),
    };
    let key: Key = (
        Arc::as_ptr(flight) as usize,
        options.kind,
        channel.id(),
        compared.iter().map(Channel::id).collect(),
        options.segment,
        options.hann,
        range.0.to_bits(),
        range.1.to_bits(),
    );
    let worked = match view.worked.get(&id) {
        Some((known, worked)) if *known == key => worked.clone(),
        _ => {
            let worked = work(flight, options, channel, &compared, range);
            view.worked.insert(id, (key, worked.clone()));
            worked
        }
    };
    let filters = filters(flight, options.overlay, channel);
    let imported: Vec<Imported> = (view.imported.get(&id).into_iter().flatten())
        .filter(|curve| curve.density == (options.kind == Kind::Density))
        .cloned()
        .collect();
    match worked {
        Worked::Curves(curves) => draw_curves(ui, options, &curves, &imported, &filters),
        Worked::Map(map) => draw_map(ui, id, options, channel, &map, &filters),
        Worked::Error(error, axis) => draw_error(ui, &error, axis),
        Worked::Nothing(why) => {
            widgets::placeholder(ui, crate::ui::icons::Icon::Chart, "Spectrum analyzer", why);
        }
    }
}

fn work(
    flight: &FlightLog,
    options: &AnalyserOptions,
    channel: Channel,
    compared: &[Channel],
    (from, to): (f64, f64),
) -> Worked {
    if let Some((versus, measure)) = options.kind.map() {
        let map = VersusMap::of(flight, channel, (from, to), versus, measure, options.hann);
        return match (map, versus) {
            (Some(map), _) => Worked::Map(Arc::new(map)),
            (None, Versus::Throttle) => {
                Worked::Nothing("This channel has no throttle beside it, or too few records")
            }
            (None, Versus::Rpm) => Worked::Nothing(
                "This log has no motor speed beside this channel: its ESCs don't report it",
            ),
        };
    }
    if options.kind == Kind::ErrorBySetpoint {
        let axis = axis_of(channel).unwrap_or(Angle::Roll);
        return match ErrorBySetpoint::of(flight, axis, (from, to)) {
            Some(error) => Worked::Error(Arc::new(error), axis),
            None => Worked::Nothing("This log has no gyro and setpoint on this axis"),
        };
    }
    let curve = |channel: Channel| {
        let records = Records::of(flight, channel, from, to)?;
        match options.kind {
            Kind::Density => Curve::density(&records, options.segment, options.hann),
            _ => Curve::amplitude(&records, options.hann),
        }
    };
    let curves: Vec<(Channel, Curve)> = std::iter::once(channel)
        .chain(compared.iter().copied())
        .filter_map(|channel| Some((channel, curve(channel)?)))
        .collect();
    match curves.first() {
        Some((first, _)) if *first == channel => Worked::Curves(curves),
        _ => Worked::Nothing("Too few records of this channel"),
    }
}

/// The line above the analysis: of what, what it is, and the menu of the rest
#[expect(clippy::too_many_arguments, reason = "the parts of the controls")]
fn controls(
    ui: &mut Ui,
    view: &mut AnalyserView,
    id: ViewId,
    options: &mut AnalyserOptions,
    flight: &FlightLog,
    channel: Option<Channel>,
    choices: &[Channel],
    available: &[Channel],
    requests: &mut Vec<(ViewId, Request)>,
) {
    // A row as high as its menus, no more
    let size = Vec2::new(ui.available_width(), widgets::COMPACT_HEIGHT);
    let row = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(size, row, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        // How it is analysed and of what, changed often: in sight. Of what among what that
        // kind can be of, kept for each kind.
        let kinds: Vec<&str> = KINDS.iter().map(|(_, name)| *name).collect();
        let at = KINDS
            .iter()
            .position(|(k, _)| *k == options.kind)
            .unwrap_or(0);
        if let Some(i) = widgets::dropdown(ui, "analyser kind", &kinds, at) {
            options.kind = KINDS[i].0;
        }
        if let Some(channel) = channel {
            let labels: Vec<String> = (choices.iter())
                .map(|c| choice_label(options.kind, *c))
                .collect();
            let names: Vec<&str> = labels.iter().map(String::as_str).collect();
            let at = choices.iter().position(|c| *c == channel).unwrap_or(0);
            if let Some(i) = widgets::dropdown(ui, "analyser channel", &names, at) {
                options.channels.insert(options.kind, choices[i].id());
            }
        }
        // The rest, set once, in the menu at the right
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            settings(ui, view, id, options, flight, channel, available, requests);
        });
    });
}

/// A row of a menu with a value to set at its right
fn value_row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(label)
                .font(theme::body(13.0))
                .color(theme::ink_2()),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(4.0);
            add(ui);
        });
    });
}

/// The menu of what is set once: the filters shown, Hann's window, the settings of the
/// analysis, the curves compared, and the files
#[expect(clippy::too_many_arguments, reason = "the parts of the controls")]
fn settings(
    ui: &mut Ui,
    view: &mut AnalyserView,
    id: ViewId,
    options: &mut AnalyserOptions,
    flight: &FlightLog,
    channel: Option<Channel>,
    available: &[Channel],
    requests: &mut Vec<(ViewId, Request)>,
) {
    let menu = widgets::compact_icon_button(ui, crate::ui::icons::Icon::Settings, "Options");
    widgets::click_menu(&menu, 240.0, |ui| {
        if options.kind != Kind::ErrorBySetpoint {
            widgets::submenu_row(ui, None, "Filters shown", |ui| {
                for (overlay, name) in OVERLAYS {
                    let on = options.overlay == overlay;
                    if widgets::menu_row(ui, None, name, None, on).clicked() {
                        options.overlay = overlay;
                    }
                }
            });
        }
        if widgets::menu_row(ui, None, "Hann window", None, options.hann).clicked() {
            options.hann = !options.hann;
        }
        match options.kind {
            Kind::Density => value_row(ui, "Segment", |ui| {
                let mut power = options.segment;
                ui.add(
                    egui::DragValue::new(&mut power)
                        .range(DENSITY_SEGMENT_MIN..=20)
                        .custom_formatter(|p, _| format!("{}", 1u64 << p as u32))
                        .custom_parser(|text| {
                            let n: f64 = text.parse().ok()?;
                            Some(n.log2().round())
                        }),
                );
                options.segment = power;
            }),
            Kind::DensityByThrottle | Kind::DensityByRpm => {
                let (mut min, mut max, mut limit) =
                    (options.min_db, options.max_db, options.limit_db);
                value_row(ui, "Black at, dB", |ui| {
                    ui.add(
                        egui::DragValue::new(&mut min)
                            .range(-100.0..=max - 5.0)
                            .speed(1.0),
                    );
                });
                value_row(ui, "White at, dB", |ui| {
                    ui.add(
                        egui::DragValue::new(&mut max)
                            .range(min + 5.0..=100.0)
                            .speed(1.0),
                    );
                });
                value_row(ui, "Black under, dB", |ui| {
                    ui.add(egui::DragValue::new(&mut limit).range(min..=max).speed(1.0));
                });
                (options.min_db, options.max_db) = (min, max);
                options.limit_db = limit.clamp(min, max);
            }
            _ => {}
        }
        if !options.kind.has_curves() {
            return;
        }
        widgets::menu_separator(ui);
        widgets::submenu_row(ui, None, "Compare with", |ui| {
            egui::ScrollArea::vertical()
                .max_height(360.0)
                .show(ui, |ui| {
                    for other in available.iter().filter(|c| Some(**c) != channel) {
                        let id = other.id();
                        let on = options.compared.contains(&id);
                        let full = options.compared.len() >= CURVES - 1;
                        let row = ui.add_enabled_ui(on || !full, |ui| {
                            widgets::menu_row(ui, None, &other.label(), None, on)
                        });
                        if row.inner.clicked() {
                            match on {
                                true => options.compared.retain(|c| *c != id),
                                false => options.compared.push(id),
                            }
                        }
                    }
                });
        });
        if !options.compared.is_empty()
            && widgets::menu_row(ui, None, "Compare with none", None, false).clicked()
        {
            options.compared.clear();
        }
        widgets::menu_separator(ui);
        if widgets::menu_row(ui, None, "Export the curve…", None, false).clicked() {
            if let Some((_, Worked::Curves(curves))) = view.worked.get(&id) {
                let suffix = if options.kind == Kind::Density {
                    "psd"
                } else {
                    "sp"
                };
                let log = flight.meta.source.format.replace(' ', "_");
                let name = format!("{log}_{}_{suffix}.csv", curves[0].0.id());
                requests.push((
                    id,
                    Request::Export {
                        name,
                        csv: csv(&curves[0].1),
                    },
                ));
            }
            ui.close();
        }
        if widgets::menu_row(ui, None, "Import curves…", None, false).clicked() {
            requests.push((id, Request::Import));
            ui.close();
        }
        let imported = view
            .imported
            .get(&id)
            .is_some_and(|curves| !curves.is_empty());
        if imported
            && widgets::menu_row(ui, None, "Clear the imported curves", None, false).clicked()
        {
            view.imported.remove(&id);
        }
    });
}

/// A tick's number, with as many decimals as the step between ticks needs, as the charts'
fn tick(mark: egui_plot::GridMark) -> String {
    let decimals = (-mark.step_size.log10().floor()).clamp(0.0, 4.0) as usize;
    widgets::number(mark.value, decimals)
}

/// The highest frequency there is, half the rate
fn top(rate: f64) -> f64 {
    rate / 2.0
}

/// The curves of the amplitude or the density, those compared and from files over them, the
/// filters, and the highest peak marked
fn draw_curves(
    ui: &mut Ui,
    options: &AnalyserOptions,
    curves: &[(Channel, Curve)],
    imported: &[Imported],
    filters: &[Filter],
) {
    let density = options.kind == Kind::Density;
    let (channel, main) = &curves[0];
    let unit = channel.info().unit;
    let top = top(main.rate);
    let peak = main.peak(if density {
        DENSITY_PEAK_FROM
    } else {
        FREQUENCY_PEAK_FROM
    });
    let y_unit = match density {
        true => format!("dB ({unit})²/Hz"),
        false => unit.to_owned(),
    };
    // Each curve in its color, the unit, the loudest peak; how it was worked out on hover
    let mut parts: Vec<Part> = (curves.iter().enumerate())
        .map(|(k, (channel, _))| Part::of(theme::hue(CURVE_HUES[k]), channel.label(), ""))
        .chain(imported.iter().enumerate().map(|(k, curve)| {
            let hue = CURVE_HUES[(curves.len() + k) % CURVES];
            Part::of(theme::hue(hue), format!("{} (file)", curve.name), "")
        }))
        .collect();
    parts.push(Part::plain(y_unit.clone()));
    if let Some((f, v)) = peak {
        let value = match density {
            true => format!("{v:.1} dB"),
            false => format!("{} {unit}", widgets::number(v, 2)),
        };
        parts.push(Part::of(
            theme::error(),
            "loudest",
            format!("{f:.0} Hz {value}"),
        ));
    }
    let mut detail = format!(
        "{:.0} records a second, {} segment{} of {} records{}",
        main.rate,
        main.segments,
        if main.segments == 1 { "" } else { "s" },
        main.size,
        if options.hann {
            " in Hann's window"
        } else {
            ""
        },
    );
    if !density {
        detail.push_str(&format!(
            "\nScaled from {SCALE_FROM:.0} Hz: the sticks under it go above"
        ));
    }
    readout(ui, &parts, &detail);
    let height = ui.available_height().max(40.0);
    let shown = |curve: &Curve| -> Vec<[f64; 2]> {
        (curve.frequencies.iter().zip(&curve.values))
            .skip(1)
            .filter(|(f, _)| **f <= top)
            .map(|(f, v)| [*f, *v])
            .collect()
    };
    let (low, high) = curves
        .iter()
        .flat_map(|(_, c)| shown(c))
        .chain(imported.iter().flat_map(|c| c.points.clone()))
        .filter(|p| p[0] <= top && (density || p[0] >= SCALE_FROM))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| {
            (l.min(p[1]), h.max(p[1]))
        });
    let floor = if density { low } else { 0.0 };
    let ceiling = high + (high - floor).abs() * 0.05;
    let (floor, ceiling) = match floor.is_finite() && ceiling > floor {
        true => (floor, ceiling),
        false => (0.0, 1.0),
    };
    // Back to the whole of it when what is shown changes, or on a double click
    let reset = (
        options.kind,
        curves.iter().map(|(c, _)| c.id()).collect::<Vec<_>>(),
        imported.len(),
    );
    Plot::new(("analyser curves", ui.scope_id(), reset))
        .height(height)
        .default_x_bounds(0.0, top)
        .default_y_bounds(floor, ceiling)
        .allow_scroll(false)
        .allow_axis_zoom_drag([true, false])
        .show_background(false)
        .grid_color(theme::line())
        .grid_spacing(egui::Rangef::new(14.0, 120.0))
        .custom_x_axes(vec![axis(AxisHints::new_x())
            .formatter(|mark, _| tick(mark))
            .label_spacing(egui::Rangef::new(40.0, 56.0))])
        .custom_y_axes(vec![axis(AxisHints::new_y())
            .formatter(|mark, _| tick(mark))
            .label_spacing(egui::Rangef::new(14.0, 20.0))
            .min_thickness(36.0)])
        .label_formatter(move |hover| match hover {
            HoverPosition::NearDataPoint {
                plot_name,
                position,
                ..
            } => Some(format!(
                "{plot_name}\n{:.0} Hz, {} {y_unit}",
                position.x,
                widgets::number(position.y, 2)
            )),
            HoverPosition::Elsewhere { position } => Some(format!(
                "{:.0} Hz, {} {y_unit}",
                position.x,
                widgets::number(position.y, 2)
            )),
        })
        .show(ui, |plot| {
            // The labels from the top of what is shown, as zoomed
            let bounds = plot.plot_bounds();
            let (high, floor) = (bounds.max()[1], bounds.min()[1]);
            for (k, (channel, curve)) in curves.iter().enumerate() {
                let color = theme::hue(CURVE_HUES[k]);
                let mut line = Line::new(channel.label(), PlotPoints::new(shown(curve)))
                    .color(color)
                    .width(1.2);
                if k == 0 && !density && curves.len() + imported.len() == 1 {
                    line = line.fill(0.0).fill_alpha(0.25);
                }
                plot.line(line);
            }
            for (k, curve) in imported.iter().enumerate() {
                let hue = CURVE_HUES[(curves.len() + k) % CURVES];
                let points: Vec<[f64; 2]> = curve
                    .points
                    .iter()
                    .copied()
                    .filter(|p| p[0] <= top)
                    .collect();
                plot.line(
                    Line::new(curve.name.clone(), PlotPoints::new(points))
                        .color(theme::hue(hue))
                        .width(1.0)
                        .style(DASHED),
                );
            }
            // The filters' labels down from the top, each by its line
            let shown_filters = filters.iter().filter(|f| f.hz <= top);
            let step = (high - floor).abs() * 0.07;
            for (row, filter) in shown_filters.enumerate() {
                filter_lines(plot, filter, top);
                plot.text(
                    egui_plot::Text::new(
                        "",
                        egui_plot::PlotPoint::new(filter.hz, high - step * row as f64),
                        egui::RichText::new(format!(" {} ", filter_name(filter)))
                            .font(theme::body(10.0))
                            .color(filter_ink()),
                    )
                    .anchor(match filter.hz > top / 2.0 {
                        true => egui::Align2::RIGHT_TOP,
                        false => egui::Align2::LEFT_TOP,
                    }),
                );
            }
            if let Some((f, _)) = peak {
                plot.vline(
                    VLine::new("", f)
                        .color(theme::error().gamma_multiply(0.55))
                        .width(3.0),
                );
            }
        });
}

/// A filter over curves: a line at its cutoff, the two ends of the cutoffs it goes between, a
/// band for a notch
fn filter_lines(plot: &mut egui_plot::PlotUi<'_>, filter: &Filter, top: f64) {
    // Named by their labels, out of the legend
    let name = String::new();
    let stroke = |line: VLine| line.color(filter_ink()).width(1.2);
    match filter.kind {
        FilterKind::Lowpass => {
            plot.vline(stroke(VLine::new(name.clone(), filter.hz)));
            if let Some(max) = filter.max_hz.filter(|m| *m <= top) {
                plot.vline(stroke(VLine::new(name, max)).style(DASHED));
            }
        }
        FilterKind::Notch => {
            if let Some(cutoff) = filter.cutoff_hz {
                let band = cutoff..=2.0 * filter.hz - cutoff;
                plot.span(
                    Span::new(name.clone(), band.clone())
                        .fill(filter_ink().gamma_multiply(0.12))
                        .border_width(0.0),
                );
                for edge in [*band.start(), *band.end()] {
                    plot.vline(stroke(VLine::new(name.clone(), edge)).style(DASHED));
                }
            }
            plot.vline(stroke(VLine::new(name, filter.hz)));
        }
        FilterKind::DynamicNotch => {
            let high = filter.max_hz.unwrap_or(top).min(top);
            plot.span(
                Span::new(name.clone(), filter.hz..=high)
                    .fill(filter_ink().gamma_multiply(0.06))
                    .border_width(0.0),
            );
            for edge in [filter.hz, high] {
                plot.vline(stroke(VLine::new(name.clone(), edge)).style(DASHED));
            }
        }
        FilterKind::MotorNotch => {}
    }
}

/// Blurred by one cell each way, as a gaussian: rows without a value are the background
pub(super) fn blur(rows: &[Vec<f64>], background: f64) -> Vec<Vec<f64>> {
    let height = rows.len();
    let width = rows.first().map_or(0, Vec::len);
    let at = |r: usize, c: usize| {
        let v = rows[r][c];
        if v.is_finite() {
            v
        } else {
            background
        }
    };
    let weights = [1.0, 2.0, 1.0];
    (0..height)
        .map(|r| {
            (0..width)
                .map(|c| {
                    let mut sum = 0.0;
                    let mut total = 0.0;
                    for (dr, wr) in weights.iter().enumerate() {
                        for (dc, wc) in weights.iter().enumerate() {
                            let (rr, cc) = (r + dr, c + dc);
                            if rr == 0 || cc == 0 || rr > height || cc > width {
                                continue;
                            }
                            sum += wr * wc * at(rr - 1, cc - 1);
                            total += wr * wc;
                        }
                    }
                    sum / total
                })
                .collect()
        })
        .collect()
}

/// A map by throttle or the motors' frequency: frequency across, the rows up, blurred and
/// smoothed between the cells, the filters and the motors' harmonics over it
fn draw_map(
    ui: &mut Ui,
    id: ViewId,
    options: &mut AnalyserOptions,
    channel: Channel,
    map: &VersusMap,
    filters: &[Filter],
) {
    let density = map.measure == Measure::Density;
    let unit = channel.info().unit;
    let top = top(map.rate);
    let pieces: usize = map.pieces.iter().sum();
    let mut detail = format!(
        "{:.0} records a second, {pieces} pieces of 0.3 s, blurred by a cell each way\nDrag \
         the frequencies under the map to zoom, the map to move; a double click shows them all",
        map.rate
    );
    if map.versus == Versus::Rpm {
        detail
            .push_str("\nEach motor's frequency: a piece in the row of each, its harmonics dotted");
    }
    let measure = match density {
        true => format!("dB ({unit})²/Hz"),
        false => unit.to_owned(),
    };
    let rows = match map.versus {
        Versus::Throttle => "by throttle %",
        Versus::Rpm => "by motor Hz",
    };
    // The legend, and the gain at the right of its line
    let row = ui.cursor().top();
    let right = ui.max_rect().right();
    ui.scope(|ui| {
        ui.set_max_width((ui.available_width() - GAIN_WIDTH - 12.0).max(40.0));
        readout(
            ui,
            &[
                // No line on a map: no dot
                Part::named(channel.label(), format!("{measure} {rows}")),
            ],
            &detail,
        );
    });
    let slider = Rect::from_min_size(
        Pos2::new(right - GAIN_WIDTH - 4.0, row),
        Vec2::new(GAIN_WIDTH, 14.0),
    );
    gain_slider(
        ui,
        slider,
        ui.scope_id().with(("analyser gain", id)),
        density,
        options,
    );
    let height = ui.available_height().max(60.0);
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), height),
        egui::Sense::click_and_drag(),
    );
    let painter = ui.painter_at(rect);
    let font = theme::mono(10.0);
    // The rows' scale down the left side, as wide as its labels; the map to the right edge,
    // under the gain
    let row_unit = match map.versus {
        Versus::Throttle => "%",
        Versus::Rpm => " Hz",
    };
    let row_labels: Vec<(f64, String)> = (0..=4)
        .map(|k| map.low + (map.high - map.low) * f64::from(k) / 4.0)
        .map(|level| (level, format!("{level:.0}{row_unit}")))
        .collect();
    let gutter = (row_labels.iter())
        .map(|(_, text)| {
            let galley = painter.layout_no_wrap(text.clone(), font.clone(), Color32::PLACEHOLDER);
            galley.size().x
        })
        .fold(0.0, f32::max);
    let area = Rect::from_min_max(
        Pos2::new(rect.left() + gutter + 4.0, rect.top() + 2.0),
        Pos2::new(rect.right() - 4.0, rect.bottom() - 16.0),
    );
    let (low_hz, high_hz) = frequencies_shown(ui, &response, area, top);
    painter.rect_filled(area, 0.0, Color32::BLACK);
    let bins = map
        .frequencies
        .iter()
        .take_while(|f| **f <= top)
        .count()
        .max(2);
    let background = if density { options.min_db } else { 0.0 };
    let rows: Vec<Vec<f64>> = map.rows.iter().map(|row| row[..bins].to_vec()).collect();
    let rows = blur(&rows, background);
    // The brightest of the frequencies shown, white
    let reference = match density {
        true => 1.0,
        false => {
            let shown = |c: &usize| (low_hz..=high_hz).contains(&map.frequencies[*c]);
            let most = (rows.iter())
                .flat_map(|row| (0..row.len()).filter(shown).map(|c| row[c]))
                .fold(0.0f64, f64::max);
            most.max(1e-12)
        }
    };
    // How far up the scale a value is, from black at 0 to white at 1
    let (min_db, max_db, limit_db, gain) = (
        options.min_db,
        options.max_db,
        options.limit_db,
        options.gain,
    );
    let shade_level = move |v: f64| -> f64 {
        match density {
            true => {
                let v = if v < limit_db { min_db } else { v };
                (v - min_db) / (max_db - min_db)
            }
            false => v / reference * gain,
        }
    };
    let shade = |v: f64| heat(shade_level(v));
    // A vertex at each cell's middle, colors blended between them
    let x_of = |f: f64| area.left() + area.width() * ((f - low_hz) / (high_hz - low_hz)) as f32;
    let row_height = area.height() / VERSUS_ROWS as f32;
    let y_of_row = |r: f32| area.bottom() - (r + 0.5) * row_height;
    let mut mesh = egui::Mesh::default();
    for (r, row) in rows.iter().enumerate() {
        for (c, value) in row.iter().enumerate() {
            let x = x_of(map.frequencies[c]);
            mesh.colored_vertex(Pos2::new(x, y_of_row(r as f32)), shade(*value));
        }
    }
    let width = bins as u32;
    for r in 0..VERSUS_ROWS as u32 - 1 {
        for c in 0..width - 1 {
            let i = r * width + c;
            mesh.add_triangle(i, i + 1, i + width);
            mesh.add_triangle(i + 1, i + width + 1, i + width);
        }
    }
    painter.with_clip_rect(area).add(mesh);
    // The rows' scale down the left side, the frequencies under
    let y_of = |level: f64| {
        area.bottom() - area.height() * ((level - map.low) / (map.high - map.low)) as f32
    };
    for (level, text) in row_labels {
        painter.text(
            Pos2::new(
                area.left() - 4.0,
                y_of(level).clamp(area.top() + 6.0, area.bottom() - 6.0),
            ),
            egui::Align2::RIGHT_CENTER,
            text,
            font.clone(),
            theme::ink_3(),
        );
    }
    frequency_marks(&painter, area, low_hz, high_hz, &font);
    // The motors' frequency and its harmonics on the map by their speed: where the noise of
    // each is
    if map.versus == Versus::Rpm {
        for harmonic in 1..=3 {
            let h = f64::from(harmonic);
            let points = [map.low, map.high]
                .map(|hz| Pos2::new(x_of(hz * h), y_of(hz)))
                .to_vec();
            painter
                .with_clip_rect(area)
                .extend(egui::Shape::dotted_line(&points, MOTOR_LINE, 3.0, 0.9));
        }
    }
    // The filters: a lowpass that follows the throttle bends with it on the map by throttle
    let clipped = painter.with_clip_rect(area);
    for (row, filter) in filters.iter().enumerate() {
        let name = filter_name(filter);
        match filter.kind {
            FilterKind::Lowpass => {
                let points: Vec<Pos2> = match (map.versus, filter.max_hz) {
                    (Versus::Throttle, Some(_)) => (0..=20)
                        .map(|k| f64::from(k) / 20.0)
                        .map(|t| Pos2::new(x_of(filter.cutoff_at(t)), y_of(t * 100.0)))
                        .collect(),
                    _ => vec![
                        Pos2::new(x_of(filter.hz), area.top()),
                        Pos2::new(x_of(filter.hz), area.bottom()),
                    ],
                };
                clipped.add(egui::Shape::line(points, Stroke::new(1.2, CUTOFF)));
            }
            FilterKind::Notch | FilterKind::DynamicNotch => {
                let (low, high) = match (filter.kind, filter.cutoff_hz, filter.max_hz) {
                    (FilterKind::Notch, Some(cutoff), _) => (cutoff, 2.0 * filter.hz - cutoff),
                    (FilterKind::DynamicNotch, _, Some(max)) => (filter.hz, max),
                    _ => (filter.hz, filter.hz),
                };
                for hz in [low, high] {
                    clipped.extend(egui::Shape::dashed_line(
                        &[
                            Pos2::new(x_of(hz), area.top()),
                            Pos2::new(x_of(hz), area.bottom()),
                        ],
                        Stroke::new(1.0, CUTOFF),
                        4.0,
                        2.5,
                    ));
                }
            }
            FilterKind::MotorNotch => {}
        }
        let x = x_of(filter.hz);
        if x > area.left() && x < area.right() - 20.0 {
            clipped.text(
                Pos2::new(x + 3.0, area.top() + 4.0 + row as f32 * 12.0),
                egui::Align2::LEFT_TOP,
                name,
                theme::body(9.0),
                CUTOFF,
            );
        }
    }
    painter.rect_stroke(
        area,
        0.0,
        Stroke::new(1.0, theme::line()),
        egui::StrokeKind::Inside,
    );
    // What is under the pointer: the frequency, the row, the cell
    if let Some(pointer) = response.hover_pos().filter(|p| area.contains(*p)) {
        let f = low_hz + f64::from((pointer.x - area.left()) / area.width()) * (high_hz - low_hz);
        let level =
            map.low + f64::from((area.bottom() - pointer.y) / area.height()) * (map.high - map.low);
        let column = map.frequencies.partition_point(|x| *x < f).min(bins - 1);
        let value = rows[map.row_of(level)][column];
        let cell = match density {
            true => format!("{value:.1} dB"),
            false => format!("{} {unit}", widgets::number(value, 2)),
        };
        let cross = Stroke::new(1.0, Color32::from_white_alpha(120));
        painter.line_segment(
            [
                Pos2::new(pointer.x, area.top()),
                Pos2::new(pointer.x, area.bottom()),
            ],
            cross,
        );
        painter.line_segment(
            [
                Pos2::new(area.left(), pointer.y),
                Pos2::new(area.right(), pointer.y),
            ],
            cross,
        );
        let label = format!("{f:.0} Hz · {level:.0}{row_unit} · {cell}");
        let right = pointer.x > area.center().x;
        painter.text(
            pointer + Vec2::new(if right { -8.0 } else { 8.0 }, -8.0),
            if right {
                egui::Align2::RIGHT_BOTTOM
            } else {
                egui::Align2::LEFT_BOTTOM
            },
            label,
            theme::body(11.0),
            Color32::WHITE,
        );
    }
}

/// How wide the gain of a map is, at the right of its legend
const GAIN_WIDTH: f32 = 96.0;
/// How far the density's white goes, in dB, from the darkest to the brightest
const WHITE_DB: (f64, f64) = (60.0, -50.0);

/// The gain of a map's colors in a slider over their scale, black on the left to white on
/// the right: further right, brighter. Of the amplitude, its gain, from a tenth to ten times;
/// of the density, where white is, black as far under it as it was. Set by a click or a drag on
/// it, back to its default on a double click.
fn gain_slider(ui: &Ui, rect: Rect, id: egui::Id, density: bool, options: &mut AnalyserOptions) {
    const HANDLE: Vec2 = Vec2::new(5.0, 14.0);
    let defaults = AnalyserOptions::default();
    let (from, to) = (0.1f64.ln(), 10f64.ln());
    let at = match density {
        true => (options.max_db - WHITE_DB.0) / (WHITE_DB.1 - WHITE_DB.0),
        false => (options.gain.ln() - from) / (to - from),
    }
    .clamp(0.0, 1.0);
    let response = ui
        .interact(rect, id, egui::Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let tip = match density {
        true => format!(
            "White at {:.0} dB, black at {:.0} dB",
            options.max_db, options.min_db
        ),
        false => format!("Gain ×{}", widgets::number(options.gain, 1)),
    };
    let response = response.on_hover_text(tip);
    let track = rect.shrink2(Vec2::new(HANDLE.x / 2.0, 0.0));
    if response.double_clicked() {
        (
            options.gain,
            options.min_db,
            options.max_db,
            options.limit_db,
        ) = (
            defaults.gain,
            defaults.min_db,
            defaults.max_db,
            defaults.limit_db,
        );
    } else if let Some(pointer) = response
        .interact_pointer_pos()
        .filter(|_| response.dragged() || response.clicked())
    {
        let t = f64::from((pointer.x - track.left()) / track.width()).clamp(0.0, 1.0);
        match density {
            true => {
                let span = options.max_db - options.min_db;
                options.max_db = WHITE_DB.0 + (WHITE_DB.1 - WHITE_DB.0) * t;
                options.min_db = options.max_db - span;
                options.limit_db = options.limit_db.clamp(options.min_db, options.max_db);
            }
            false => options.gain = (from + (to - from) * t).exp(),
        }
    }
    let painter = ui.painter();
    // The scale, black to white, in a rounded band
    let band = Rect::from_center_size(track.center(), Vec2::new(track.width(), 6.0));
    const STEPS: u32 = 24;
    let mut mesh = egui::Mesh::default();
    for i in 0..=STEPS {
        let t = f64::from(i) / f64::from(STEPS);
        let x = band.left() + band.width() * t as f32;
        mesh.colored_vertex(Pos2::new(x, band.top()), heat(t));
        mesh.colored_vertex(Pos2::new(x, band.bottom()), heat(t));
        if i > 0 {
            let k = 2 * i;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k + 1, k);
        }
    }
    painter.add(mesh);
    let edge = match response.hovered() || response.dragged() {
        true => theme::ink_3(),
        false => theme::line(),
    };
    painter.rect_stroke(band, 2.0, Stroke::new(1.0, edge), egui::StrokeKind::Outside);
    // The handle where the gain is
    let x = track.left() + track.width() * at as f32;
    let handle = Rect::from_center_size(Pos2::new(x, track.center().y), HANDLE);
    painter.rect_filled(handle, 2.5, Color32::WHITE);
    painter.rect_stroke(
        handle,
        2.5,
        Stroke::new(1.0, Color32::from_black_alpha(160)),
        egui::StrokeKind::Outside,
    );
}

/// The marks of a map's frequencies under it, as the charts': at the multiples of each power
/// of ten, the finer ones fading in as they get room while it zooms, their labels after them;
/// their unit once, under the rows' scale at their left
fn frequency_marks(painter: &egui::Painter, area: Rect, low: f64, high: f64, font: &egui::FontId) {
    // Points apart for a mark to show, faded in from the first to the second; for its label
    const MARK: (f64, f64) = (8.0, 40.0);
    const LABEL: (f64, f64) = (30.0, 44.0);
    painter.text(
        Pos2::new(area.left() - 4.0, area.bottom() + 3.0),
        egui::Align2::RIGHT_TOP,
        "Hz",
        font.clone(),
        theme::ink_3(),
    );
    let per_hz = f64::from(area.width()) / (high - low);
    let x_of = |f: f64| area.left() + ((f - low) * per_hz) as f32;
    let fade =
        |spacing: f64, (from, to): (f64, f64)| ((spacing - from) / (to - from)).clamp(0.0, 1.0);
    let finest = 10f64.powf((MARK.0 / per_hz).log10().ceil());
    let first = (low / finest).ceil() as i64;
    let last = (high / finest).floor() as i64;
    for k in first..=last {
        let f = k as f64 * finest;
        // The largest step it is a multiple of, of the three shown
        let step = [100.0, 10.0, 1.0]
            .into_iter()
            .map(|m| finest * m)
            .find(|step| k % ((step / finest).round() as i64) == 0)
            .unwrap_or(finest);
        let spacing = step * per_hz;
        let (mark, label) = (fade(spacing, MARK), fade(spacing, LABEL));
        let x = x_of(f);
        if mark > 0.0 {
            let color = theme::ink_3().gamma_multiply(mark as f32);
            painter.line_segment(
                [
                    Pos2::new(x, area.bottom()),
                    Pos2::new(x, area.bottom() + 3.0),
                ],
                Stroke::new(1.0, color),
            );
        }
        if label > 0.0 {
            let decimals = (-step.log10()).ceil().max(0.0) as usize;
            let text = format!("{f:.decimals$}");
            let galley = painter.layout_no_wrap(text, font.clone(), Color32::PLACEHOLDER);
            // Kept inside the map's width at its ends
            let half = galley.size().x / 2.0;
            let left = (x - half).clamp(area.left(), area.right() - 2.0 * half);
            let color = theme::ink_3().gamma_multiply(label as f32);
            painter.galley(Pos2::new(left, area.bottom() + 3.0), galley, color);
        }
    }
}

/// The frequencies a map shows, of the whole band up to `top`: zoomed by a drag of their axis
/// under it, to the right in, about where it was grabbed, or by a pinch over the map; moved by a
/// drag of the map or a sideways scroll; the whole band again on a double click. Kept for the
/// panel while the app runs.
fn frequencies_shown(ui: &Ui, response: &egui::Response, area: Rect, top: f64) -> (f64, f64) {
    let id = response.id.with("frequencies shown");
    let (mut low, mut high) = (ui.ctx().data(|d| d.get_temp::<(f64, f64)>(id)))
        .filter(|(low, high)| *low >= 0.0 && high > low && *high <= top)
        .unwrap_or((0.0, top));
    let per_point = (high - low) / f64::from(area.width());
    let at = |x: f32| low + f64::from(x - area.left()) * per_point;
    let axis = Rect::from_min_max(
        Pos2::new(area.left(), area.bottom()),
        Pos2::new(area.right(), response.rect.bottom()),
    );
    let (press, dragging, delta, pinch, scroll, pointer) = ui.input(|i| {
        let dragging = i.pointer.primary_down() && i.pointer.is_decidedly_dragging();
        (
            i.pointer.press_origin(),
            dragging,
            i.pointer.delta().x,
            i.zoom_delta_2d().x,
            i.smooth_scroll_delta.x,
            i.pointer.hover_pos(),
        )
    });
    let (mut factor, mut center, mut shift) = (1.0, low, 0.0);
    match press.filter(|p| dragging && axis.contains(*p)) {
        Some(from) => {
            factor = f64::from(1.0 + (0.02 * delta).clamp(-0.5, 0.5));
            center = at(from.x);
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        None if response.dragged_by(egui::PointerButton::Primary) => {
            shift -= f64::from(delta) * per_point;
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        None => {}
    }
    if let Some(pointer) = pointer.filter(|p| response.rect.contains(*p)) {
        if axis.contains(pointer) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if pinch != 1.0 {
            factor *= f64::from(pinch);
            center = at(pointer.x.clamp(area.left(), area.right()));
        }
        shift -= f64::from(scroll) * per_point;
    }
    if factor > 0.0 && factor != 1.0 {
        low = center + (low - center) / factor;
        high = center + (high - center) / factor;
    }
    low += shift;
    high += shift;
    // At least a hundredth of the band, at most all of it, inside it
    let span = (high - low).clamp(top / 100.0, top);
    let low = low.clamp(0.0, top - span);
    let shown = match response.double_clicked() {
        true => (0.0, top),
        false => (low, low + span),
    };
    ui.ctx().data_mut(|d| d.insert_temp(id, shown));
    shown
}

/// The error by setpoint: a line through each degree a second asked for, and the average of
/// each tenth of what is shown in bars
fn draw_error(ui: &mut Ui, error: &ErrorBySetpoint, axis: Angle) {
    // Every rate asked for, by hundreds
    let shown = ((error.error.len() as f64 / 100.0).ceil() * 100.0).max(ERROR_SHOWN);
    let groups = error.groups(shown, ERROR_GROUPS);
    // In the axis's color, as on the charts and the step response
    let (axis_name, hue) = match axis {
        Angle::Roll => ("roll", Hue::Teal),
        Angle::Pitch => ("pitch", Hue::Orange),
        Angle::Yaw => ("yaw", Hue::Purple),
    };
    let records: usize = error.records.iter().sum();
    readout(
        ui,
        &[
            Part::of(theme::hue(hue), format!("Error on the {axis_name}"), ""),
            Part::plain("°/s off by °/s asked for"),
        ],
        &format!(
            "The gyro's error on average at each rate asked for either way, from {records} records\nThe bars: the average of each tenth"
        ),
    );
    let height = ui.available_height().max(40.0);
    let most = (error.error.iter().take(shown as usize))
        .chain(&groups)
        .filter(|v| v.is_finite())
        .fold(0.0f64, |m, v| m.max(*v));
    let ceiling = ((most / 5.0).floor() + 1.0) * 5.0;
    Plot::new(("analyser error", ui.scope_id()))
        .height(height)
        .default_x_bounds(0.0, shown)
        .default_y_bounds(0.0, ceiling)
        .allow_scroll(false)
        .show_background(false)
        .grid_color(theme::line())
        .grid_spacing(egui::Rangef::new(14.0, 120.0))
        .custom_x_axes(vec![super::charts::axis(AxisHints::new_x())
            .formatter(|mark, _| tick(mark))
            .label_spacing(egui::Rangef::new(40.0, 56.0))])
        .custom_y_axes(vec![super::charts::axis(AxisHints::new_y())
            .formatter(|mark, _| tick(mark))
            .label_spacing(egui::Rangef::new(14.0, 20.0))
            .min_thickness(36.0)])
        .label_formatter(|hover| {
            let position = match hover {
                HoverPosition::NearDataPoint { position, .. } => position,
                HoverPosition::Elsewhere { position } => position,
            };
            Some(format!(
                "asked {:.0} °/s, off {:.1} °/s",
                position.x, position.y
            ))
        })
        .show(ui, |plot| {
            let points: Vec<[f64; 2]> = (error.error.iter().enumerate())
                .filter(|(at, v)| v.is_finite() && (*at as f64) <= shown)
                .map(|(at, v)| [at as f64, *v])
                .collect();
            plot.line(
                // Each rate's own average under the tenths', which are read first
                Line::new("Error", PlotPoints::new(points))
                    .color(theme::hue(hue).gamma_multiply(0.4))
                    .width(1.0),
            );
            let width = shown / ERROR_GROUPS as f64;
            let bars: Vec<Bar> = (groups.iter().enumerate())
                .filter(|(_, v)| v.is_finite())
                .map(|(g, v)| {
                    Bar::new((g as f64 + 0.5) * width, *v)
                        .width(width * 0.96)
                        .name(format!("{v:.1} °/s"))
                })
                .collect();
            plot.bar_chart(
                BarChart::new("Average", bars)
                    .color(theme::hue(hue).gamma_multiply(0.5))
                    .element_formatter(Box::new(|bar, _| format!("{:.1} °/s", bar.value))),
            );
            for (g, v) in groups.iter().enumerate().filter(|(_, v)| v.is_finite()) {
                plot.text(
                    egui_plot::Text::new(
                        "",
                        egui_plot::PlotPoint::new((g as f64 + 0.5) * width, *v),
                        egui::RichText::new(format!("{v:.1}"))
                            .font(theme::mono(10.0))
                            .color(theme::ink()),
                    )
                    .anchor(egui::Align2::CENTER_BOTTOM),
                );
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_of_the_frequencies_zooms_about_where_it_grabbed_and_a_double_click_shows_all() {
        use egui::{Event, PointerButton, RawInput};
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0));
        let shown = std::cell::Cell::new((0.0, 0.0));
        let frame = |events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(500.0, 300.0), egui::Sense::click_and_drag());
                let area = Rect::from_min_max(rect.min, rect.max - Vec2::new(0.0, 16.0));
                shown.set(frequencies_shown(ui, &response, area, 1000.0));
            });
            output.textures_delta.clear();
        };
        let button = |at: Pos2, pressed: bool| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(Vec::new());
        assert_eq!(shown.get(), (0.0, 1000.0));
        // Grabbed at 200 Hz on the axis, dragged to the right
        let grab = Pos2::new(100.0, 292.0);
        frame(vec![Event::PointerMoved(grab), button(grab, true)]);
        for step in 1..=10 {
            let at = grab + Vec2::new(10.0 * step as f32, 0.0);
            frame(vec![Event::PointerMoved(at)]);
        }
        let (low, high) = shown.get();
        assert!(high - low < 900.0, "zoomed in: {low} {high}");
        assert!(
            low < 200.0 && high > 200.0,
            "about where it was grabbed: {low} {high}"
        );
        let end = grab + Vec2::new(100.0, 0.0);
        frame(vec![button(end, false)]);
        // A double click on the map
        let map = Pos2::new(250.0, 100.0);
        for _ in 0..2 {
            frame(vec![Event::PointerMoved(map), button(map, true)]);
            frame(vec![button(map, false)]);
        }
        assert_eq!(shown.get(), (0.0, 1000.0));
    }

    #[test]
    fn a_curve_goes_out_and_comes_back_in_the_same() {
        let curve = Curve {
            frequencies: vec![0.0, 10.0, 20.0],
            values: vec![-3.5, 1.25, 7.0],
            segments: 1,
            size: 4,
            rate: 40.0,
        };
        let text = csv(&curve);
        assert!(text.starts_with("x,y\n0,-3.5\n10,1.25\n"));
        assert_eq!(
            parse(&text),
            Some(vec![[0.0, -3.5], [10.0, 1.25], [20.0, 7.0]])
        );
        assert_eq!(parse("a,b\n1,2"), None);
        assert_eq!(parse("x,y\n1;2"), None);
    }

    #[test]
    fn a_blur_spreads_a_cell_to_its_neighbours_and_keeps_the_rows_without_one_dark() {
        let rows = vec![vec![0.0, 0.0, 0.0], vec![0.0, 16.0, 0.0], vec![f64::NAN; 3]];
        let blurred = blur(&rows, 0.0);
        assert!(
            (blurred[1][1] - 16.0 * 4.0 / 16.0).abs() < 1e-9,
            "{}",
            blurred[1][1]
        );
        assert!(blurred[0][0] > 0.0 && blurred[0][0] < blurred[1][1]);
        assert!(blurred[2][1] > 0.0 && blurred[2][1] < blurred[1][1]);
    }

    #[test]
    fn the_filters_of_the_channel_are_its_own() {
        use dronerefly_model::{FlightData, Frames, LogMeta, Tuning};
        let filter = |input| Filter {
            input,
            kind: FilterKind::Lowpass,
            hz: 100.0,
            max_hz: None,
            expo: None,
            harmonics: None,
            cutoff_hz: None,
            shape: None,
        };
        let meta = LogMeta {
            tuning: Some(Tuning {
                filters: vec![
                    filter(FilterInput::Gyro),
                    filter(FilterInput::DTerm),
                    filter(FilterInput::Yaw),
                ],
                ..Tuning::default()
            }),
            ..LogMeta::default()
        };
        let flight = FlightLog::new(FlightData::from_frames(meta, Frames::default()));
        let inputs = |overlay, channel| -> Vec<FilterInput> {
            filters(&flight, overlay, channel)
                .iter()
                .map(|f| f.input)
                .collect()
        };
        assert_eq!(inputs(Overlay::All, Channel::Rate(Angle::Roll)).len(), 3);
        assert!(inputs(Overlay::None, Channel::Rate(Angle::Roll)).is_empty());
        assert_eq!(
            inputs(Overlay::Auto, Channel::Rate(Angle::Roll)),
            [FilterInput::Gyro]
        );
        assert_eq!(
            inputs(Overlay::Auto, Channel::Rate(Angle::Yaw)),
            [FilterInput::Gyro, FilterInput::Yaw]
        );
        assert_eq!(
            inputs(Overlay::Auto, Channel::Pid(Term::D, Angle::Pitch)),
            [FilterInput::DTerm]
        );
    }
}
