//! The step response: how the gyro answers a step of its setpoint, over the time the charts
//! show, worked out again when that time moves by more than a fiftieth of itself. And what the
//! analyser's panels share: the line of values over them, the colors of their maps.

use std::collections::HashMap;
use std::sync::Arc;

use dronerefly_model::tuning::{Signal, StepResponse};
use dronerefly_model::{Angle, Channel, FlightLog};
use egui::{Color32, Ui, Vec2};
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

/// The answer of each axis, and the gyro's rate
type Worked = (Vec<Option<StepResponse>>, Option<f64>);

type Key = (usize, i64, i64);

/// What the step responses worked out, and over what
#[derive(Default)]
pub struct TuningView {
    worked: HashMap<ViewId, (Key, Worked)>,
}

/// Whether the flight has a setpoint and a gyro on an axis
pub(crate) fn has_data(flight: &FlightLog) -> bool {
    AXES.iter()
        .any(|&a| flight.has(Channel::RateSetpoint(a)) && flight.has(Channel::Rate(a)))
}

pub(crate) fn ui(
    ui: &mut Ui,
    view: &mut TuningView,
    id: ViewId,
    flight: &Arc<FlightLog>,
    (from, to): (f64, f64),
) {
    if !has_data(flight) {
        let title = Pane::StepResponse.title();
        widgets::placeholder(ui, Icon::Chart, title, "This log has no setpoint and gyro");
        return;
    }
    ui.spacing_mut().item_spacing.y = 4.0;
    let step = ((to - from) / STEPS).max(1e-3);
    let key = (
        Arc::as_ptr(flight) as usize,
        (from / step).round() as i64,
        (to / step).round() as i64,
    );
    let (steps, rate) = match view.worked.get(&id) {
        Some((known, worked)) if *known == key => worked.clone(),
        _ => {
            let worked = work(flight, from, to);
            view.worked.insert(id, (key, worked.clone()));
            worked
        }
    };
    step_response(ui, &steps, rate);
}

/// The step response of each axis
fn work(flight: &FlightLog, from: f64, to: f64) -> Worked {
    let rate = Signal::of(flight, Channel::Rate(Angle::Roll), from, to).map(|signal| signal.rate);
    let slow = rate.is_some_and(|rate| rate < SLOW);
    let steps = AXES
        .iter()
        .map(|&axis| (!slow).then(|| StepResponse::of(flight, axis, from, to))?)
        .collect();
    (steps, rate)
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

/// The green of the filters' cutoffs over the maps, apart from their reds and the motors' blue
pub(super) const CUTOFF: Color32 = Color32::from_rgb(0x8c, 0xf0, 0x9c);

/// The light blue of the motors' lines over the maps, apart from their reds
pub(super) const MOTOR_LINE: Color32 = Color32::from_rgb(0x7f, 0xd8, 0xff);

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
    use super::{answer_at, StepResponse};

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
}
