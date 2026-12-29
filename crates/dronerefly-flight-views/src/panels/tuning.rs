//! The step response: how the gyro answers a step of its setpoint, over the whole flight, or the
//! time the charts show, worked out again when that time moves by more than a fiftieth of
//! itself. And what the
//! analyser's panels share: the line of values over them, the colors of their maps.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dronerefly_flight_display::step::{
    answer_at, sure, told, work, Worked, AXES, AXIS_HUES, AXIS_NAMES, OVERS, SLOW,
};
pub use dronerefly_flight_display::step::{has_data, Over};
use dronerefly_model::tuning::StepResponse;
use dronerefly_model::{Angle, Flight};
use egui::{Color32, Ui, Vec2};
use egui_plot::{AxisHints, FilledArea, HLine, Line, Plot, PlotPoint, PlotPoints};
use serde::{Deserialize, Serialize};

use super::{Pane, ViewId};
use crate::theme;
use crate::ui::icons::Icon;
use crate::ui::widgets;

/// The steps the time shown is cut in: it is worked out again past one of them
const STEPS: f64 = 50.0;

type Key = (usize, i64, i64);

/// What the step responses worked out, and over what
#[derive(Default)]
pub struct TuningView {
    worked: HashMap<ViewId, (Key, Worked)>,
}

/// The choices of a step response, kept with its view
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StepOptions {
    pub over: Over,
    /// The axes hidden by a click on their name
    pub hidden: BTreeSet<Angle>,
}

pub(crate) fn ui(
    ui: &mut Ui,
    view: &mut TuningView,
    id: ViewId,
    options: &mut StepOptions,
    flight: &Arc<Flight>,
    shown: (f64, f64),
) {
    if !has_data(flight) {
        let title = Pane::StepResponse.title();
        widgets::placeholder(ui, Icon::Chart, title, "This log has no setpoint and gyro");
        return;
    }
    ui.spacing_mut().item_spacing.y = 4.0;
    // A row as high as its menu, no more
    let size = Vec2::new(ui.available_width(), widgets::COMPACT_HEIGHT);
    let row = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(size, row, |ui| {
        let names = OVERS.map(|(_, name)| name);
        let at = OVERS.iter().position(|(over, _)| *over == options.over);
        if let Some(i) = widgets::dropdown(ui, "step response over", &names, at.unwrap_or(0)) {
            options.over = OVERS[i].0;
        }
    });
    let (from, to) = match options.over {
        Over::Flight => (0.0, flight.summary.duration),
        Over::Shown => shown,
    };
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
    step_response(ui, &steps, rate, options);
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

/// From quiet to loud: black, then red, yellow and white
pub(super) fn heat(value: f64) -> Color32 {
    let stops: [[u8; 3]; 5] = [
        [0x00, 0x00, 0x00],
        [0x8a, 0x0a, 0x0a],
        [0xe8, 0x2a, 0x10],
        [0xff, 0xc4, 0x30],
        [0xff, 0xff, 0xff],
    ];
    let at = value.clamp(0.0, 1.0) * (stops.len() - 1) as f64;
    let i = (at.floor() as usize).min(stops.len() - 2);
    let t = (at - i as f64) as f32;
    let (a, b) = (stops[i], stops[i + 1]);
    let [r, g, b] =
        [0, 1, 2].map(|k| (f32::from(a[k]) + (f32::from(b[k]) - f32::from(a[k])) * t) as u8);
    Color32::from_rgb(r, g, b)
}

/// The green of the filters' cutoffs over the maps, apart from their reds and the motors' blue
pub(super) const CUTOFF: Color32 = Color32::from_rgb(0x8c, 0xf0, 0x9c);

/// The light blue of the motors' lines over the maps, apart from their reds
pub(super) const MOTOR_LINE: Color32 = Color32::from_rgb(0x7f, 0xd8, 0xff);

fn step_response(
    ui: &mut Ui,
    steps: &[Option<StepResponse>],
    rate: Option<f64>,
    options: &mut StepOptions,
) {
    if !steps.iter().flatten().any(sure) {
        let why = match rate {
            Some(rate) if rate < SLOW => format!(
                "The gyro is logged {rate:.0} times a second: too few to see how it answers"
            ),
            _ if options.over == Over::Shown => {
                "Too few moves of the sticks in the time shown: widen it, or take the whole flight"
                    .into()
            }
            _ => "The sticks move too little in this flight to see how the gyro answers".into(),
        };
        widgets::placeholder(ui, Icon::Chart, Pane::StepResponse.title(), &why);
        return;
    }
    legend(ui, steps, &mut options.hidden);
    // What is drawn: the axes that aren't hidden
    let steps: Vec<Option<&StepResponse>> = (steps.iter().zip(AXES))
        .map(|(step, axis)| {
            let step = step.as_ref()?;
            (sure(step) && !options.hidden.contains(&axis)).then_some(step)
        })
        .collect();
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
            // Where the middle half of the windows are, under every line
            for ((step, hue), name) in steps.iter().zip(AXIS_HUES).zip(AXIS_NAMES) {
                if let Some(step) = step {
                    let (low, high): (Vec<f64>, Vec<f64>) = step.spread.iter().copied().unzip();
                    plot.add(
                        FilledArea::new(name, &step.t, &low, &high)
                            .id(("spread", name))
                            .fill_color(theme::hue(hue).gamma_multiply(0.14))
                            .allow_hover(false),
                    );
                }
            }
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
                let value = answer_at((*step)?, x)?;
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

/// Each axis in its color, with its delay and its overshoot: a click on one hides its line or
/// shows it again, the last one shown staying, as on the charts
fn legend(ui: &mut Ui, steps: &[Option<StepResponse>], hidden: &mut BTreeSet<Angle>) {
    let shown = (steps.iter().zip(AXES))
        .filter(|(step, axis)| step.as_ref().is_some_and(sure) && !hidden.contains(axis))
        .count();
    ui.scope(|ui| {
        // Its lines as high as their text, not as a control: read before the row is laid
        ui.spacing_mut().interact_size.y = 14.0;
        ui.spacing_mut().item_spacing = Vec2::new(10.0, 2.0);
        ui.horizontal_wrapped(|ui| {
            for (i, step) in steps.iter().enumerate() {
                let Some(step) = step else { continue };
                let (name, hue) = (AXIS_NAMES[i], theme::hue(AXIS_HUES[i]));
                let is_hidden = hidden.contains(&AXES[i]);
                let keyed = widgets::keyed(ui, Some(hue), is_hidden, name, &told(step));
                let toggles = is_hidden || (sure(step) && shown > 1);
                let action = match (toggles, is_hidden) {
                    (false, _) => String::new(),
                    (true, true) => format!("\n\nClick to show {name}"),
                    (true, false) => format!("\n\nClick to hide {name}"),
                };
                let detail = format!(
                    "The delay to half of what is asked, then how far past it the gyro goes\nFrom {} one-second windows where the gyro follows the setpoint, the band holding the middle half of them: wide or few, a less sure answer{action}",
                    step.windows
                );
                let sense = match toggles {
                    true => egui::Sense::click(),
                    false => egui::Sense::hover(),
                };
                let response = ui
                    .interact(keyed.rect, keyed.id.with("toggle"), sense)
                    .on_hover_text(detail);
                if toggles && response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    match is_hidden {
                        true => hidden.remove(&AXES[i]),
                        false => hidden.insert(AXES[i]),
                    };
                }
            }
        });
    });
}
