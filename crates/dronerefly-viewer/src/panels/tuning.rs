//! The panels of the tuning: the noise map, over the selection or the whole flight, from pieces
//! worked out once, and how the gyro answers a step of its setpoint, over the time the charts
//! show, worked out again when that time moves by more than a fiftieth of itself.

use std::collections::HashMap;
use std::sync::Arc;

use dronerefly_model::tuning::{
    d_term_before, NoiseOverTime, NoisePieces, Signal, StepResponse, ThrottleNoise, THROTTLE_BINS,
};
use dronerefly_model::{Angle, Channel, Filter, FilterInput, FilterKind, FlightLog};
use egui::{Color32, Pos2, Rect, Stroke, Ui, Vec2};
use egui_plot::{AxisHints, HLine, Line, Plot, PlotPoint, PlotPoints};

use super::{Pane, ViewId};
use crate::theme::{self, Hue};
use crate::ui::icons::Icon;
use crate::ui::widgets;

/// The steps the time shown is cut in: it is worked out again past one of them
const STEPS: f64 = 50.0;
const AXES: [Angle; 3] = [Angle::Roll, Angle::Pitch, Angle::Yaw];
/// The colors of the axes, as in the attitude's chart
const AXIS_HUES: [Hue; 3] = [Hue::Teal, Hue::Orange, Hue::Purple];
const AXIS_NAMES: [&str; 3] = ["Roll", "Pitch", "Yaw"];
const CHOICE_HEIGHT: f32 = 20.0;

/// What a panel worked out, and over what
#[derive(Clone)]
enum Worked {
    /// The answer of each axis, and the gyro's rate
    Steps(Vec<Option<StepResponse>>, Option<f64>),
}

/// What the noise by throttle is of
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
enum Source {
    #[default]
    Gyro,
    DTerm,
}

/// How the noise is laid out: by throttle, or over the time analysed
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
enum Layout {
    #[default]
    Throttle,
    Time,
}

/// The noise of one axis, before its filters and after
#[derive(Clone)]
struct Noise {
    source: Source,
    before: Option<Map>,
    after: Option<Map>,
    /// The filters of what it is of, as the log's settings set them
    filters: Vec<Filter>,
}

#[derive(Clone)]
enum Map {
    Throttle(ThrottleNoise),
    Time(NoiseOverTime),
}

impl Map {
    fn frequencies(&self) -> &[f64] {
        match self {
            Map::Throttle(map) => &map.frequencies,
            Map::Time(map) => &map.frequencies,
        }
    }

    /// The highest frequency a cell is louder than `level` at
    fn highest_shown(&self, level: f64) -> Option<f64> {
        let rows = match self {
            Map::Throttle(map) => &map.noise,
            Map::Time(map) => &map.noise,
        };
        let bin = (rows.iter())
            .filter_map(|row| row.iter().rposition(|v| v.is_finite() && *v > level))
            .max()?;
        self.frequencies().get(bin).copied()
    }

    fn cells(&self) -> impl Iterator<Item = f64> + '_ {
        let rows = match self {
            Map::Throttle(map) => &map.noise,
            Map::Time(map) => &map.noise,
        };
        rows.iter().flatten().copied().filter(|v| v.is_finite())
    }

    fn has_motors(&self) -> bool {
        let motors = match self {
            Map::Throttle(map) => &map.motors,
            Map::Time(map) => &map.motors,
        };
        motors.iter().any(|m| m.is_finite())
    }

    /// The mean and the peak, in decibels
    fn mean_and_peak(&self) -> Option<(f64, f64)> {
        match self {
            Map::Throttle(map) => map.mean_and_peak(),
            Map::Time(_) => {
                let (sum, n, peak) = self
                    .cells()
                    .fold((0.0, 0usize, f64::NEG_INFINITY), |(s, n, p), v| {
                        (s + 10f64.powf(v / 20.0), n + 1, p.max(v))
                    });
                (n > 0).then(|| (20.0 * (sum / n as f64).log10(), peak))
            }
        }
    }
}

type Key = (usize, Pane, Angle, i64, i64);

/// The panels' choices and what they worked out
#[derive(Default)]
pub struct TuningView {
    axes: HashMap<ViewId, Angle>,
    sources: HashMap<ViewId, Source>,
    layouts: HashMap<ViewId, Layout>,
    worked: HashMap<ViewId, (Key, Worked)>,
    /// The pieces of the noise before the filters and after, by flight, axis and source
    pieces: HashMap<(usize, Angle, Source), BeforeAfter>,
}

/// The pieces of the noise before the filters and after
type BeforeAfter = (Option<NoisePieces>, Option<NoisePieces>);

/// The columns the noise over time cuts the time analysed in
const TIME_COLUMNS: usize = 160;

/// The noise map of the time analysed, from the pieces kept: those the time reaches for the first
/// time are worked out, the others summed again, so that a new selection is quick
fn noise(
    view: &mut TuningView,
    flight: &Arc<FlightLog>,
    axis: Angle,
    (source, layout): (Source, Layout),
    (from, to): (f64, f64),
) -> Noise {
    let key = (Arc::as_ptr(flight) as usize, axis, source);
    // Only the flight open keeps its pieces
    view.pieces.retain(|(f, _, _), _| *f == key.0);
    let (before, after) = view.pieces.entry(key).or_insert_with(|| {
        let values = |channel: Channel| -> Option<Vec<f64>> {
            let series = flight
                .has(channel)
                .then(|| flight.series_on(channel, channel))??;
            Some((0..series.len()).map(|i| series.get(i)).collect())
        };
        let pieces = |beside: Channel, values: Option<Vec<f64>>| {
            NoisePieces::new(flight, beside, vec![values?])
        };
        let (rate, unfiltered) = (Channel::Rate(axis), Channel::RateUnfiltered(axis));
        match source {
            Source::Gyro => (
                pieces(unfiltered, values(unfiltered)),
                pieces(rate, values(rate)),
            ),
            Source::DTerm => {
                // Worked out from the gyro: the log has the D term after its filters only
                let d = Channel::Pid(dronerefly_model::Term::D, axis);
                (
                    pieces(rate, d_term_before(flight, axis)),
                    pieces(d, values(d)),
                )
            }
        }
    });
    let map = |pieces: &mut Option<NoisePieces>| {
        let pieces = pieces.as_mut()?;
        match layout {
            Layout::Throttle => pieces.by_throttle(from, to).map(Map::Throttle),
            Layout::Time => pieces.over_time(from, to, TIME_COLUMNS).map(Map::Time),
        }
    };
    let (before, after) = (map(before), map(after));
    let input = match source {
        Source::Gyro => FilterInput::Gyro,
        Source::DTerm => FilterInput::DTerm,
    };
    let filters = (flight.meta.tuning.iter())
        .flat_map(|tuning| &tuning.filters)
        .filter(|filter| filter.input == input && filter.kind != FilterKind::MotorNotch)
        .cloned()
        .collect();
    Noise {
        source,
        before,
        after,
        filters,
    }
}

/// Whether the flight has what the panel needs
pub(crate) fn has_data(pane: Pane, flight: &FlightLog) -> bool {
    match pane {
        Pane::StepResponse => AXES
            .iter()
            .any(|&a| flight.has(Channel::RateSetpoint(a)) && flight.has(Channel::Rate(a))),
        // A gyro the log has, not the turn of the heading worked out from its records
        _ => AXES
            .iter()
            .any(|&a| flight.has(Channel::Rate(a)) && !flight.is_computed(Channel::Rate(a))),
    }
}

pub(crate) fn ui(
    ui: &mut Ui,
    view: &mut TuningView,
    id: ViewId,
    pane: Pane,
    flight: &Arc<FlightLog>,
    (from, to): (f64, f64),
    playhead: f64,
) -> Option<f64> {
    if !has_data(pane, flight) {
        let detail = match pane {
            Pane::StepResponse => "This log has no setpoint and gyro",
            _ => "This log has no gyro",
        };
        widgets::placeholder(ui, Icon::Chart, pane.title(), detail);
        return None;
    }
    ui.spacing_mut().item_spacing.y = 4.0;
    let mut source = Source::Gyro;
    let mut layout = Layout::Throttle;
    let axis = if pane == Pane::ThrottleNoise {
        let axis = *view.axes.entry(id).or_insert(Angle::Roll);
        let selected = AXES.iter().position(|a| *a == axis).unwrap_or(0);
        ui.horizontal(|ui| {
            if pane == Pane::ThrottleNoise {
                source = *view.sources.entry(id).or_default();
                let at = usize::from(source == Source::DTerm);
                let names = ["Gyro", "D term"];
                if let Some(i) = widgets::segmented_sized(ui, &names, at, 11.0, CHOICE_HEIGHT) {
                    source = [Source::Gyro, Source::DTerm][i];
                    view.sources.insert(id, source);
                }
                ui.add_space(6.0);
                layout = *view.layouts.entry(id).or_default();
                let at = usize::from(layout == Layout::Time);
                let names = ["By throttle", "Over time"];
                if let Some(i) = widgets::segmented_sized(ui, &names, at, 11.0, CHOICE_HEIGHT) {
                    layout = [Layout::Throttle, Layout::Time][i];
                    view.layouts.insert(id, layout);
                }
                ui.add_space(6.0);
            }
            if let Some(i) =
                widgets::segmented_sized(ui, &AXIS_NAMES, selected, 11.0, CHOICE_HEIGHT)
            {
                view.axes.insert(id, AXES[i]);
            }
        });
        view.axes[&id]
    } else {
        Angle::Roll
    };
    if pane == Pane::ThrottleNoise {
        let noise = noise(view, flight, axis, (source, layout), (from, to));
        return throttle_noise(ui, noise, (from, to), playhead);
    }
    let step = ((to - from) / STEPS).max(1e-3);
    let key = (
        Arc::as_ptr(flight) as usize,
        pane,
        axis,
        (from / step).round() as i64,
        (to / step).round() as i64,
    );
    let worked = match view.worked.get(&id) {
        Some((known, worked)) if *known == key => worked.clone(),
        _ => {
            let worked = work(flight, from, to);
            view.worked.insert(id, (key, worked.clone()));
            worked
        }
    };
    match worked {
        Worked::Steps(steps, rate) => step_response(ui, &steps, rate),
    }
    None
}

/// The step response of each axis
fn work(flight: &FlightLog, from: f64, to: f64) -> Worked {
    let rate = Signal::of(flight, Channel::Rate(Angle::Roll), from, to).map(|signal| signal.rate);
    let slow = rate.is_some_and(|rate| rate < SLOW);
    let steps = AXES
        .iter()
        .map(|&axis| (!slow).then(|| StepResponse::of(flight, axis, from, to))?)
        .collect();
    Worked::Steps(steps, rate)
}

/// The line of values over a panel, in the mono font and the colors of what it shows, as the
/// charts': how it was worked out in its tooltip
pub(super) fn readout(ui: &mut Ui, parts: &[Part], detail: &str) {
    let response = ui
        .scope(|ui| {
            // Its lines as high as their text, not as a control: read before the row is laid
            ui.spacing_mut().interact_size.y = 14.0;
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 2.0);
            ui.horizontal_wrapped(|ui| {
                for part in parts {
                    widgets::keyed(ui, part.dot, false, &part.name, &part.value);
                }
            })
        })
        .response;
    if !detail.is_empty() {
        ui.interact(
            response.rect,
            response.id.with("readout"),
            egui::Sense::hover(),
        )
        .on_hover_text(detail);
    }
}

/// One item of a [`readout`]: a name and its value, keyed by a dot to the line they are of
pub(super) struct Part {
    pub dot: Option<Color32>,
    pub name: String,
    pub value: String,
}

impl Part {
    pub fn of(dot: Color32, name: impl Into<String>, value: impl Into<String>) -> Self {
        Part {
            dot: Some(dot),
            name: name.into(),
            value: value.into(),
        }
    }

    /// A name and its value, of no line: what a map shows
    pub fn named(name: impl Into<String>, value: impl Into<String>) -> Self {
        Part {
            dot: None,
            name: name.into(),
            value: value.into(),
        }
    }

    /// Text of no line, as a unit
    pub fn plain(text: impl Into<String>) -> Self {
        Part {
            dot: None,
            name: text.into(),
            value: String::new(),
        }
    }
}

/// From quiet to loud: black, then red, yellow and white, as Blackbox Explorer and PIDtoolbox
pub(super) fn heat(value: f64) -> Color32 {
    let stops = [
        Color32::BLACK,
        Color32::from_rgb(0x8a, 0x0a, 0x0a),
        Color32::from_rgb(0xe8, 0x2a, 0x10),
        Color32::from_rgb(0xff, 0xc4, 0x30),
        Color32::WHITE,
    ];
    let at = value.clamp(0.0, 1.0) * (stops.len() - 1) as f64;
    let i = (at.floor() as usize).min(stops.len() - 2);
    let t = (at - i as f64) as f32;
    let [a, b] = [stops[i], stops[i + 1]];
    Color32::from_rgb(
        (f32::from(a.r()) + (f32::from(b.r()) - f32::from(a.r())) * t) as u8,
        (f32::from(a.g()) + (f32::from(b.g()) - f32::from(a.g())) * t) as u8,
        (f32::from(a.b()) + (f32::from(b.b()) - f32::from(a.b())) * t) as u8,
    )
}

/// How close to the playhead, in points, the pointer grabs it
const PLAYHEAD_GRAB: f32 = 6.0;
/// Decibels under the loudest that the colors show: quieter is black
const SHOWN_DB: f64 = 40.0;
/// Over this part of the colors' range a cell shows on the black: the frequencies go up to the
/// highest one that does
const VISIBLE: f64 = 0.15;

/// The highest frequency of the maps: a quarter over the loudest one shown, on a round number,
/// up to half the rate
fn fitted_top(loudest: f64, nyquist: f64) -> f64 {
    let wanted = loudest * 1.25;
    let step = match wanted {
        w if w < 100.0 => 10.0,
        w if w < 200.0 => 25.0,
        w if w < 500.0 => 50.0,
        _ => 100.0,
    };
    ((wanted / step).ceil() * step).clamp(nyquist.min(50.0), nyquist)
}

/// The noise before the filters and after on one scale, as loud in both, as bright: by
/// throttle side by side, over time one above the other
/// The time to go to, when the playhead is clicked or dragged on the maps over time
fn throttle_noise(ui: &mut Ui, noise: Noise, (from, to): (f64, f64), playhead: f64) -> Option<f64> {
    let Noise {
        source,
        before,
        after,
        filters,
    } = noise;
    let maps: Vec<(&str, Map)> = [("Before its filters", before), ("After its filters", after)]
        .into_iter()
        .filter_map(|(name, map)| Some((name, map?)))
        .collect();
    if maps.is_empty() {
        let what = match source {
            Source::Gyro => "Too few records in the selection",
            Source::DTerm => "No D term that moves on this axis: a plane has none",
        };
        widgets::placeholder(ui, Icon::Chart, Pane::ThrottleNoise.title(), what);
        return None;
    }
    let what = match (source, maps.len()) {
        (Source::Gyro, 2) => "The gyro before its filters and after",
        (Source::Gyro, _) if maps[0].0.starts_with("After") => {
            "The gyro after its filters: the log has none before"
        }
        (Source::Gyro, _) => "The gyro before its filters",
        (Source::DTerm, 2) => {
            "The D term before its filters, worked out from the gyro's change, and after them"
        }
        (Source::DTerm, _) => "The D term after its filters",
    };
    let by_time = matches!(maps[0].1, Map::Time(_));
    let range = match &maps[0].1 {
        Map::Throttle(map) => map.throttle_range().map_or(String::new(), |(low, high)| {
            format!(" · throttle {low:.0} to {high:.0} %")
        }),
        Map::Time(_) => String::new(),
    };
    let lines = match maps[0].1.has_motors() {
        true => " · the motors and their harmonics dotted",
        false => "",
    };
    let green = match filters.is_empty() {
        true => "",
        false => " · the filters' cutoffs in green",
    };
    // What it shows, on hover: the maps say the rest
    let text = format!("{what}{range}{lines}{green}").replace(" · ", "\n");
    // Over time, the playhead is clicked or dragged as on the charts
    let sense = match by_time {
        true => egui::Sense::click_and_drag(),
        false => egui::Sense::hover(),
    };
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), ui.available_height().max(40.0)),
        sense,
    );
    let painter = ui.painter_at(rect);
    // One scale for both, down from the loudest
    let high = maps
        .iter()
        .flat_map(|(_, map)| map.cells())
        .fold(f64::NEG_INFINITY, f64::max);
    let low = maps
        .iter()
        .flat_map(|(_, map)| map.cells())
        .fold(f64::INFINITY, f64::min)
        .max(high - SHOWN_DB);
    // The frequencies up to where either map still shows something, the same for both
    let nyquist = maps
        .iter()
        .map(|(_, map)| map.frequencies().last().copied().unwrap_or(1.0))
        .fold(1.0f64, f64::max);
    let loudest = maps
        .iter()
        .filter_map(|(_, map)| map.highest_shown(low + VISIBLE * (high - low)))
        .fold(0.0f64, f64::max);
    let top = fitted_top(loudest, nyquist);
    let text = match top < nyquist {
        true => format!("{text}\nUp to {top:.0} Hz: above it, up to {nyquist:.0} Hz, all is quiet"),
        false => text,
    };
    let response = response.on_hover_text(text);
    let mut across = None;
    let left = if by_time { 44.0 } else { 34.0 };
    let gap = 8.0;
    let bottom = 16.0;
    let count = maps.len() as f32;
    for (k, (name, map)) in maps.iter().enumerate() {
        let area = if by_time {
            let height = (rect.height() - bottom - gap * (count - 1.0)) / count;
            let y = rect.top() + k as f32 * (height + gap);
            Rect::from_min_size(
                Pos2::new(rect.left() + left, y),
                Vec2::new(rect.width() - left, height),
            )
        } else {
            let width = (rect.width() - left - gap * (count - 1.0)) / count;
            let x = rect.left() + left + k as f32 * (width + gap);
            Rect::from_min_max(
                Pos2::new(x, rect.top()),
                Pos2::new(x + width, rect.bottom() - bottom),
            )
        };
        match map {
            Map::Throttle(map) => {
                heatmap(&painter, area, map, (low, high), top, k == 0);
                cutoffs(&painter, area, &filters, top);
            }
            Map::Time(map) => {
                across = Some(area.x_range());
                let last = k + 1 == maps.len();
                let span = (from, to);
                over_time(&painter, area, map, (low, high), top, span, playhead, last);
                cutoffs_over_time(&painter, area, &filters, top, map, (from, to));
            }
        }
        let figures = map.mean_and_peak().map_or(String::new(), |(mean, peak)| {
            format!("\nmean {mean:.0} dB · peak {peak:.0} dB")
        });
        let label = if maps.len() > 1 { *name } else { "" };
        painter.text(
            area.left_top() + Vec2::new(6.0, 4.0),
            egui::Align2::LEFT_TOP,
            format!("{label}{figures}").trim_start(),
            theme::body(10.0),
            Color32::WHITE,
        );
    }
    let (left, right) = (across?.min, across?.max);
    let seconds = (to - from).max(1e-9);
    let x_of = |t: f64| left + (right - left) * ((t - from) / seconds) as f32;
    let t_of = |x: f32| from + seconds * f64::from((x - left) / (right - left));
    let pointer = response.hover_pos().or(response.interact_pointer_pos());
    let near = pointer.is_some_and(|p| (p.x - x_of(playhead)).abs() <= PLAYHEAD_GRAB);
    let dragging = response.dragged();
    if near || dragging {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        // Thicker while it is grabbed, as on the charts
        if (from..=to).contains(&playhead) {
            let x = x_of(playhead);
            painter.line_segment(
                [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom() - 16.0)],
                Stroke::new(2.0, Color32::WHITE),
            );
        }
    }
    let seek = (response.clicked() || dragging)
        .then(|| response.interact_pointer_pos())
        .flatten()?;
    Some(t_of(seek.x.clamp(left, right)).clamp(from, to))
}

/// The green of the filters' cutoffs over the maps, apart from their reds and the motors' blue
pub(super) const CUTOFF: Color32 = Color32::from_rgb(0x8c, 0xf0, 0x9c);

/// The ends of a notch to draw: its centre, and the top of a dynamic one's range
fn notch_ends(filter: &Filter) -> impl Iterator<Item = f64> {
    let top = filter
        .max_hz
        .filter(|_| filter.kind == FilterKind::DynamicNotch);
    [Some(filter.hz), top].into_iter().flatten()
}

/// The filters' cutoffs over a map by throttle, frequency across and throttle up: a lowpass as a
/// line through the throttles, bending where it follows the throttle, a notch dashed, the range
/// of a dynamic notch dashed at both ends; each named at the bottom
fn cutoffs(painter: &egui::Painter, area: Rect, filters: &[Filter], top: f64) {
    let x_of = |hz: f64| area.left() + area.width() * (hz / top) as f32;
    let y_of = |throttle: f64| area.bottom() - area.height() * throttle as f32;
    let font = theme::body(9.0);
    let mut named = Vec::new();
    for filter in filters {
        match filter.kind {
            FilterKind::Lowpass => {
                let points: Vec<Pos2> = (0..=20)
                    .map(|k| f64::from(k) / 20.0)
                    .map(|throttle| Pos2::new(x_of(filter.cutoff_at(throttle)), y_of(throttle)))
                    .filter(|p| p.x <= area.right())
                    .collect();
                if points.len() > 1 {
                    painter.add(egui::Shape::line(points, Stroke::new(1.2, CUTOFF)));
                }
                let name = match filter.max_hz {
                    Some(max) => format!("LPF {:.0}–{max:.0}", filter.hz),
                    None => format!("LPF {:.0}", filter.hz),
                };
                named.push((x_of(filter.hz), name));
            }
            FilterKind::Notch | FilterKind::DynamicNotch => {
                for hz in notch_ends(filter) {
                    let x = x_of(hz);
                    if x <= area.right() {
                        painter.extend(egui::Shape::dashed_line(
                            &[Pos2::new(x, area.top()), Pos2::new(x, area.bottom())],
                            Stroke::new(1.0, CUTOFF),
                            4.0,
                            2.5,
                        ));
                    }
                }
                let name = match (filter.kind, filter.max_hz) {
                    (FilterKind::DynamicNotch, Some(max)) => {
                        format!("dyn notch {:.0}–{max:.0}", filter.hz)
                    }
                    _ => format!("notch {:.0}", filter.hz),
                };
                named.push((x_of(filter.hz), name));
            }
            FilterKind::MotorNotch => {}
        }
    }
    // The names at the bottom, each on a row of its own, that none covers another
    for (row, (x, name)) in named.into_iter().enumerate() {
        if x > area.right() {
            continue;
        }
        let y = area.bottom() - 4.0 - row as f32 * 11.0;
        let at = Pos2::new(x + 3.0, y);
        painter.text(at, egui::Align2::LEFT_BOTTOM, name, font.clone(), CUTOFF);
    }
}

/// The filters' cutoffs over a map over time, frequency up: a lowpass that follows the throttle
/// moves with it from a column to the next
fn cutoffs_over_time(
    painter: &egui::Painter,
    area: Rect,
    filters: &[Filter],
    top: f64,
    map: &NoiseOverTime,
    (from, to): (f64, f64),
) {
    let y_of = |hz: f64| area.bottom() - area.height() * (hz / top) as f32;
    let x_of = |t: f64| area.left() + area.width() * ((t - from) / (to - from).max(1e-9)) as f32;
    for filter in filters {
        match filter.kind {
            FilterKind::Lowpass => {
                let points: Vec<Pos2> = (map.throttle.iter().enumerate())
                    .map(|(column, throttle)| {
                        let throttle = if throttle.is_finite() { *throttle } else { 0.0 };
                        let x = x_of(map.times[column]);
                        Pos2::new(x, y_of(filter.cutoff_at(throttle)))
                    })
                    .filter(|p| p.y >= area.top() && (area.left()..=area.right()).contains(&p.x))
                    .collect();
                if points.len() > 1 {
                    painter.add(egui::Shape::line(points, Stroke::new(1.2, CUTOFF)));
                }
            }
            FilterKind::Notch | FilterKind::DynamicNotch => {
                for hz in notch_ends(filter) {
                    let y = y_of(hz);
                    if y >= area.top() {
                        painter.extend(egui::Shape::dashed_line(
                            &[Pos2::new(area.left(), y), Pos2::new(area.right(), y)],
                            Stroke::new(1.0, CUTOFF),
                            4.0,
                            2.5,
                        ));
                    }
                }
            }
            FilterKind::MotorNotch => {}
        }
    }
}

/// The light blue of the motors' lines over the maps, apart from their reds
pub(super) const MOTOR_LINE: Color32 = Color32::from_rgb(0x7f, 0xd8, 0xff);

/// One map of the noise over time in `area`: time across over the time analysed, the frequency
/// up, the motors' frequencies over it, the playhead; the times under it when `last`
#[expect(clippy::too_many_arguments, reason = "the map and where it goes")]
fn over_time(
    painter: &egui::Painter,
    area: Rect,
    noise: &NoiseOverTime,
    (low, high): (f64, f64),
    top: f64,
    (from, to): (f64, f64),
    playhead: f64,
    last: bool,
) {
    let font = theme::mono(10.0);
    painter.rect_filled(area, 0.0, Color32::BLACK);
    let bins = noise.frequencies.iter().take_while(|f| **f <= top).count();
    let seconds = (to - from).max(1e-9);
    let x_of = |t: f64| area.left() + area.width() * ((t - from) / seconds) as f32;
    let w = area.width() * (noise.span / seconds) as f32;
    let h = area.height() * (bin_width(&noise.frequencies) / top) as f32;
    // The columns at the edges go past the map: the painter is clipped to it
    let clipped = painter.with_clip_rect(area.intersect(painter.clip_rect()));
    let mut mesh = egui::Mesh::default();
    for (column, values) in noise.noise.iter().enumerate() {
        let x = x_of(noise.times[column]) - w / 2.0;
        for (bin, value) in values.iter().take(bins).enumerate() {
            let y = area.bottom() - (bin + 1) as f32 * h;
            let color = heat((value - low) / (high - low).max(1e-9));
            mesh.add_colored_rect(
                Rect::from_min_size(Pos2::new(x, y), Vec2::new(w + 0.5, h + 0.5)),
                color,
            );
        }
    }
    clipped.add(mesh);
    for harmonic in 1..=3 {
        let points: Vec<Pos2> = noise
            .motors
            .iter()
            .enumerate()
            .filter(|(_, hz)| hz.is_finite() && **hz * f64::from(harmonic) <= top)
            .map(|(column, hz)| {
                let x = x_of(noise.times[column]);
                let y = area.bottom() - area.height() * (hz * f64::from(harmonic) / top) as f32;
                Pos2::new(x, y)
            })
            .collect();
        if points.len() > 1 {
            clipped.extend(egui::Shape::dotted_line(&points, MOTOR_LINE, 3.0, 0.9));
        }
    }
    if (from..=to).contains(&playhead) {
        let x = area.left() + area.width() * ((playhead - from) / (to - from)) as f32;
        painter.line_segment(
            [Pos2::new(x, area.top()), Pos2::new(x, area.bottom())],
            Stroke::new(1.0, Color32::WHITE),
        );
        painter.add(widgets::playhead_head(
            Pos2::new(x, area.top()),
            Color32::WHITE,
        ));
    }
    painter.rect_stroke(
        area,
        0.0,
        Stroke::new(1.0, theme::line()),
        egui::StrokeKind::Inside,
    );
    // The hertz down its left side, at the bottom, the middle and the top
    for k in 0..=2 {
        let frequency = top * f64::from(k) / 2.0;
        let y = area.bottom() - area.height() * k as f32 / 2.0;
        painter.text(
            Pos2::new(
                area.left() - 4.0,
                y.clamp(area.top() + 6.0, area.bottom() - 6.0),
            ),
            egui::Align2::RIGHT_CENTER,
            format!("{frequency:.0} Hz"),
            font.clone(),
            theme::ink_3(),
        );
    }
    if last {
        let marks = (area.width() / 90.0).clamp(2.0, 8.0) as usize;
        for k in 0..=marks {
            let t = from + (to - from) * k as f64 / marks as f64;
            let x = area.left() + area.width() * k as f32 / marks as f32;
            let align = match k {
                0 => egui::Align2::LEFT_TOP,
                _ if k == marks => egui::Align2::RIGHT_TOP,
                _ => egui::Align2::CENTER_TOP,
            };
            let seconds = t.max(0.0).round() as i64;
            painter.text(
                Pos2::new(x, area.bottom() + 2.0),
                align,
                format!("{}:{:02}", seconds / 60, seconds % 60),
                font.clone(),
                theme::ink_3(),
            );
        }
    }
}

/// Hertz between two bins of a map
fn bin_width(frequencies: &[f64]) -> f64 {
    match frequencies {
        [first, second, ..] => second - first,
        _ => 1.0,
    }
}

/// One map of the noise by throttle in `area`: the motors' frequencies over it, the throttle down
/// its left side when `throttle`, the hertz under it
fn heatmap(
    painter: &egui::Painter,
    area: Rect,
    noise: &ThrottleNoise,
    (low, high): (f64, f64),
    top: f64,
    throttle: bool,
) {
    let font = theme::mono(10.0);
    let bins = noise.frequencies.iter().take_while(|f| **f <= top).count();
    // Black where it is quiet, as the tools pilots know
    painter.rect_filled(area, 0.0, Color32::BLACK);
    let mut mesh = egui::Mesh::default();
    let (w, h) = (
        area.width() * (bin_width(&noise.frequencies) / top) as f32,
        area.height() / THROTTLE_BINS as f32,
    );
    // Blurred by a cell each way, the rows the throttle never was in left out
    let blurred = super::analyser::blur(&noise.noise, low);
    let rows = (noise.noise.iter().zip(&blurred)).map(|(raw, blurred)| {
        (raw.iter().zip(blurred))
            .map(|(raw, blurred)| if raw.is_finite() { *blurred } else { f64::NAN })
            .collect::<Vec<f64>>()
    });
    for (row, values) in rows.enumerate() {
        // Full throttle at the top
        let y = area.bottom() - (row + 1) as f32 * h;
        for (bin, value) in values.iter().take(bins).enumerate() {
            if !value.is_finite() {
                continue;
            }
            let x = area.left() + bin as f32 * w;
            let color = heat((value - low) / (high - low).max(1e-9));
            mesh.add_colored_rect(
                Rect::from_min_size(Pos2::new(x, y), Vec2::new(w + 0.5, h + 0.5)),
                color,
            );
        }
    }
    painter.add(mesh);
    // The motors' frequency and its harmonics, through the bins the motors were measured in
    for harmonic in 1..=3 {
        let points: Vec<Pos2> = noise
            .motors
            .iter()
            .enumerate()
            .filter(|(_, hz)| hz.is_finite())
            .map(|(row, hz)| {
                let x = area.left() + area.width() * (hz * f64::from(harmonic) / top) as f32;
                let y = area.bottom() - (row as f32 + 0.5) * h;
                Pos2::new(x, y)
            })
            .filter(|p| p.x <= area.right())
            .collect();
        if points.len() > 1 {
            painter.extend(egui::Shape::dotted_line(&points, MOTOR_LINE, 3.0, 0.9));
        }
    }
    painter.rect_stroke(
        area,
        0.0,
        Stroke::new(1.0, theme::line()),
        egui::StrokeKind::Inside,
    );
    if throttle {
        for percent in [0, 50, 100] {
            let y = area.bottom() - area.height() * percent as f32 / 100.0;
            painter.text(
                Pos2::new(
                    area.left() - 4.0,
                    y.clamp(area.top() + 6.0, area.bottom() - 6.0),
                ),
                egui::Align2::RIGHT_CENTER,
                format!("{percent}%"),
                font.clone(),
                theme::ink_3(),
            );
        }
    }
    // A mark every round number of hertz, five or so across, fewer when it is narrow
    let most = (area.width() / 60.0).clamp(2.0, 6.0) as f64;
    let every = [10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0]
        .into_iter()
        .find(|every| top / every <= most)
        .unwrap_or(1000.0);
    let marks = (top / every).floor() as usize;
    for k in 0..=marks {
        let frequency = every * k as f64;
        let x = area.left() + area.width() * (frequency / top) as f32;
        // The marks at the ends inside the map, not cut by its edges
        let align = match k {
            0 => egui::Align2::LEFT_TOP,
            _ if x > area.right() - 20.0 => egui::Align2::RIGHT_TOP,
            _ => egui::Align2::CENTER_TOP,
        };
        painter.text(
            Pos2::new(x, area.bottom() + 2.0),
            align,
            format!("{frequency:.0} Hz"),
            font.clone(),
            theme::ink_3(),
        );
    }
}

/// Under it, the gyro's records are too far apart to see an answer of a few milliseconds
const SLOW: f64 = 100.0;

fn step_response(ui: &mut Ui, steps: &[Option<StepResponse>], rate: Option<f64>) {
    if steps.iter().all(Option::is_none) {
        let why = match rate {
            Some(rate) if rate < SLOW => format!(
                "The gyro is logged {rate:.0} times a second: too few to see how it answers"
            ),
            _ => "The sticks barely move in the time shown: widen it to more of the flight".into(),
        };
        widgets::placeholder(ui, Icon::Chart, Pane::StepResponse.title(), &why);
        return;
    }
    // Each axis in its color with its delay and overshoot, the windows on hover
    let mut windows = Vec::new();
    let parts: Vec<Part> = (steps.iter().zip(AXIS_HUES).zip(AXIS_NAMES))
        .filter_map(|((step, hue), name)| {
            let step = step.as_ref()?;
            let delay = step
                .delay()
                .map_or("—".into(), |d| format!("{:.0} ms", d * 1000.0));
            let overshoot = (step.peak().1 - 1.0) * 100.0;
            windows.push(format!("{name}: {} windows", step.windows));
            let value = format!("{delay} · {overshoot:+.0}%");
            Some(Part::of(theme::hue(hue), name, value))
        })
        .collect();
    let detail = format!(
        "The delay to half the step, and how far over it the gyro goes\nAveraged over one-second windows where the sticks move: few, a less sure answer\n{}",
        windows.join(" · ")
    );
    readout(ui, &parts, &detail);
    let height = ui.available_height().max(40.0);
    let shown = Plot::new(("step response", ui.scope_id()))
        .height(height)
        .allow_zoom(false)
        .allow_drag(false)
        .allow_scroll(false)
        .show_background(false)
        .grid_color(theme::line())
        .grid_spacing(egui::Rangef::new(14.0, 120.0))
        .include_y(0.0)
        .include_y(1.5)
        .custom_x_axes(vec![super::charts::axis(AxisHints::new_x())
            .formatter(|mark, _| format!("{:.0} ms", mark.value * 1000.0))
            .label_spacing(egui::Rangef::new(40.0, 56.0))])
        .custom_y_axes(vec![super::charts::axis(AxisHints::new_y())
            .label_spacing(egui::Rangef::new(14.0, 20.0))
            .min_thickness(32.0)])
        // The values under the pointer in the tooltip of the charts, not the plot's own
        .label_formatter(|_| None)
        .show_x(false)
        .show_y(false)
        .show(ui, |plot| {
            // Over the plot only: outside it, the pointer's time is past what is shown
            let at = (plot.response().hovered())
                .then(|| plot.pointer_coordinate().map(|p| p.x))
                .flatten();
            plot.hline(
                HLine::new("", 1.0)
                    .color(theme::ink_4())
                    .style(super::charts::DASHED)
                    .allow_hover(false),
            );
            for ((step, hue), name) in steps.iter().zip(AXIS_HUES).zip(AXIS_NAMES) {
                if let Some(step) = step {
                    let points: Vec<[f64; 2]> = step
                        .t
                        .iter()
                        .zip(&step.answer)
                        .map(|(t, v)| [*t, *v])
                        .collect();
                    plot.line(
                        Line::new(name, PlotPoints::new(points))
                            .color(theme::hue(hue))
                            .width(1.5)
                            .allow_hover(false),
                    );
                }
            }
            at
        });
    // Each axis's answer at the time under the pointer
    if let Some(x) = shown.inner.filter(|_| shown.response.hovered()) {
        // The pointer's line painted over the plot, not one of its items: those widen its bounds
        // to take them in, and the line would push them on as the pointer goes right
        let frame = *shown.transform.frame();
        let line_x = shown.transform.position_from_point_x(x);
        if !frame.x_range().contains(line_x) {
            return;
        }
        let painter = ui.painter().with_clip_rect(frame);
        painter.vline(
            line_x,
            frame.y_range(),
            egui::Stroke::new(1.0, theme::ink_4()),
        );
        let rows: Vec<(Color32, String, String)> = (steps.iter().zip(AXIS_HUES).zip(AXIS_NAMES))
            .filter_map(|((step, hue), name)| {
                let value = answer_at(step.as_ref()?, x)?;
                // A dot where the line crosses the curve, as on the charts
                let at = shown
                    .transform
                    .position_from_point(&PlotPoint::new(x, value));
                painter.circle_filled(at, 3.5, theme::hue(hue));
                Some((theme::hue(hue), name.to_owned(), format!("{value:.2}")))
            })
            .collect();
        let header = format!("{:.0} ms", x * 1000.0);
        widgets::values_tooltip(&shown.response, &header, &rows);
    }
}

/// The answer `x` seconds after the step, between the two points around it
fn answer_at(step: &StepResponse, x: f64) -> Option<f64> {
    let after = step.t.partition_point(|t| *t < x);
    let (t, answer) = (&step.t, &step.answer);
    match after {
        0 => answer.first().copied(),
        _ if after >= t.len() => answer.last().copied(),
        _ => {
            let (t0, t1) = (t[after - 1], t[after]);
            let k = ((x - t0) / (t1 - t0).max(f64::EPSILON)).clamp(0.0, 1.0);
            Some(answer[after - 1] + (answer[after] - answer[after - 1]) * k)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{answer_at, fitted_top, StepResponse};

    #[test]
    fn the_answer_under_the_pointer_is_read_between_its_two_points() {
        let step = StepResponse {
            t: vec![0.0, 0.01, 0.02],
            answer: vec![0.0, 1.0, 0.5],
            windows: 1,
        };
        assert_eq!(answer_at(&step, 0.005), Some(0.5));
        assert_eq!(answer_at(&step, 0.015), Some(0.75));
        assert_eq!(answer_at(&step, -1.0), Some(0.0));
        assert_eq!(answer_at(&step, 1.0), Some(0.5));
    }

    #[test]
    fn the_maps_go_a_quarter_over_the_loudest_frequency_on_a_round_number() {
        // A plane's gyro, quiet over 50 Hz, recorded 500 times a second
        assert_eq!(fitted_top(48.0, 248.0), 60.0);
        assert_eq!(fitted_top(120.0, 248.0), 150.0);
        assert_eq!(fitted_top(300.0, 1000.0), 400.0);
        // Never past half the rate, never under 50 Hz where the rate allows
        assert_eq!(fitted_top(230.0, 248.0), 248.0);
        assert_eq!(fitted_top(4.0, 248.0), 50.0);
        assert_eq!(fitted_top(4.0, 30.0), 30.0);
    }
}
