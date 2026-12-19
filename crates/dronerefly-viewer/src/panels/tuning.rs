//! The panels of the tuning worked out over the time the charts show: the gyro's noise by
//! frequency, its noise by throttle, and how it answers a step of its setpoint. Each is worked
//! out again when that time moves by more than a fiftieth of itself, and kept meanwhile.

use std::collections::HashMap;
use std::sync::Arc;

use dronerefly_model::tuning::{Signal, Spectrum, StepResponse, ThrottleNoise, THROTTLE_BINS};
use dronerefly_model::{Angle, Channel, FlightLog};
use egui::{Color32, Pos2, Rect, Stroke, Ui, Vec2};
use egui_plot::{AxisHints, HLine, HoverPosition, Legend, Line, Plot, PlotPoints};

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
    Spectrum {
        filtered: Option<(Signal, Spectrum)>,
        unfiltered: Option<(Signal, Spectrum)>,
    },
    Noise(Option<(ThrottleNoise, bool)>),
    /// The answer of each axis, and the gyro's rate
    Steps(Vec<Option<StepResponse>>, Option<f64>),
}

type Key = (usize, Pane, Angle, i64, i64);

/// The panels' choices and what they worked out
#[derive(Default)]
pub struct TuningView {
    axes: HashMap<ViewId, Angle>,
    worked: HashMap<ViewId, (Key, Worked)>,
}

/// Whether the flight has what the panel needs
pub(crate) fn has_data(pane: Pane, flight: &FlightLog) -> bool {
    match pane {
        Pane::StepResponse => AXES
            .iter()
            .any(|&a| flight.has(Channel::RateSetpoint(a)) && flight.has(Channel::Rate(a))),
        _ => AXES.iter().any(|&a| flight.has(Channel::Rate(a))),
    }
}

pub(crate) fn ui(
    ui: &mut Ui,
    view: &mut TuningView,
    id: ViewId,
    pane: Pane,
    flight: &Arc<FlightLog>,
    (from, to): (f64, f64),
) {
    if !has_data(pane, flight) {
        let detail = match pane {
            Pane::StepResponse => "This log has no setpoint and gyro",
            _ => "This log has no gyro",
        };
        widgets::placeholder(ui, Icon::Chart, pane.title(), detail);
        return;
    }
    ui.spacing_mut().item_spacing.y = 4.0;
    let axis = if pane == Pane::Spectrum {
        let axis = *view.axes.entry(id).or_insert(Angle::Roll);
        let selected = AXES.iter().position(|a| *a == axis).unwrap_or(0);
        if let Some(i) = widgets::segmented_sized(ui, &AXIS_NAMES, selected, 11.0, CHOICE_HEIGHT) {
            view.axes.insert(id, AXES[i]);
        }
        view.axes[&id]
    } else {
        Angle::Roll
    };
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
            let worked = work(pane, flight, axis, from, to);
            view.worked.insert(id, (key, worked.clone()));
            worked
        }
    };
    match worked {
        Worked::Spectrum {
            filtered,
            unfiltered,
        } => spectrum(ui, flight, axis, filtered, unfiltered),
        Worked::Noise(noise) => throttle_noise(ui, noise),
        Worked::Steps(steps, rate) => step_response(ui, &steps, rate),
    }
}

fn work(pane: Pane, flight: &FlightLog, axis: Angle, from: f64, to: f64) -> Worked {
    let spectrum = |channel| {
        let signal = Signal::of(flight, channel, from, to)?;
        let spectrum = Spectrum::of(&signal)?;
        Some((signal, spectrum))
    };
    match pane {
        Pane::Spectrum => Worked::Spectrum {
            filtered: spectrum(Channel::Rate(axis)),
            unfiltered: spectrum(Channel::RateUnfiltered(axis)),
        },
        Pane::ThrottleNoise => {
            // Before the filters where the log has it: the noise they are set against
            let unfiltered = AXES.map(Channel::RateUnfiltered);
            let before = flight.has(unfiltered[0]);
            let channels = match before {
                true => unfiltered,
                false => AXES.map(Channel::Rate),
            };
            let channels: Vec<Channel> = channels.into_iter().filter(|c| flight.has(*c)).collect();
            Worked::Noise(ThrottleNoise::of(flight, &channels, from, to).map(|n| (n, before)))
        }
        _ => {
            let rate =
                Signal::of(flight, Channel::Rate(Angle::Roll), from, to).map(|signal| signal.rate);
            let slow = rate.is_some_and(|rate| rate < SLOW);
            let steps = AXES
                .iter()
                .map(|&axis| (!slow).then(|| StepResponse::of(flight, axis, from, to))?)
                .collect();
            Worked::Steps(steps, rate)
        }
    }
}

/// A line under the panel, small
fn note(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::body(11.0))
            .color(theme::ink_3()),
    );
}

/// The height a note takes, on as many lines as it needs at the panel's width
fn note_height(ui: &Ui, text: &str) -> f32 {
    let galley = ui.painter().layout(
        text.to_owned(),
        theme::body(11.0),
        theme::ink_3(),
        ui.available_width(),
    );
    galley.size().y + ui.spacing().item_spacing.y
}

fn spectrum(
    ui: &mut Ui,
    flight: &FlightLog,
    axis: Angle,
    filtered: Option<(Signal, Spectrum)>,
    unfiltered: Option<(Signal, Spectrum)>,
) {
    let Some((signal, _)) = filtered.as_ref().or(unfiltered.as_ref()) else {
        note(ui, "Too few records in the time shown");
        return;
    };
    let mut notes = vec![format!("{:.0} records a second", signal.rate)];
    let thinned = flight
        .stream(Channel::Rate(axis))
        .and_then(|stream| stream.original_rate);
    if let Some(rate) = thinned {
        notes.push(format!(
            "logged at {rate:.0} a second, thinned to fit in memory: nothing above {:.0} Hz",
            signal.rate / 2.0
        ));
    }
    if signal.irregular {
        notes.push("records unevenly spaced: frequencies less sure".into());
    }
    if signal.cut {
        notes.push("worked out between the gaps".into());
    }
    let text = notes.join(" · ");
    let note_height = note_height(ui, &text);
    let height = (ui.available_height() - note_height).max(40.0);
    Plot::new(("spectrum", ui.scope_id()))
        .height(height)
        .legend(Legend::default().position(egui_plot::Corner::RightTop))
        .allow_zoom([true, false])
        .allow_drag([true, false])
        .allow_scroll(false)
        .show_background(false)
        .grid_color(theme::line())
        .custom_x_axes(vec![
            AxisHints::new_x().formatter(|mark, _| format!("{:.0} Hz", mark.value))
        ])
        .custom_y_axes(vec![AxisHints::new_y()
            .formatter(|mark, _| format!("{:.0} dB", mark.value))
            .min_thickness(44.0)])
        .label_formatter(|hover| match hover {
            HoverPosition::NearDataPoint {
                plot_name,
                position,
                ..
            } => Some(format!(
                "{plot_name}\n{:.0} Hz, {:.1} dB",
                position.x, position.y
            )),
            HoverPosition::Elsewhere { .. } => None,
        })
        .show(ui, |plot| {
            for (spectrum, hue, name) in [
                (&unfiltered, Hue::Gray, "Unfiltered"),
                (&filtered, Hue::Blue, "Filtered"),
            ] {
                if let Some((_, spectrum)) = spectrum {
                    let points: Vec<[f64; 2]> = spectrum
                        .frequencies
                        .iter()
                        .zip(&spectrum.power)
                        .skip(1)
                        .map(|(f, p)| [*f, *p])
                        .collect();
                    plot.line(
                        Line::new(name, PlotPoints::new(points))
                            .color(theme::hue(hue))
                            .width(1.5),
                    );
                }
            }
        });
    note(ui, &text);
}

/// From quiet to loud: the background, then blue, amber and red
fn heat(value: f64) -> Color32 {
    let stops = [
        theme::bg(),
        theme::hue(Hue::Blue),
        theme::hue(Hue::Amber),
        theme::error(),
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

fn throttle_noise(ui: &mut Ui, noise: Option<(ThrottleNoise, bool)>) {
    let Some((noise, before)) = noise else {
        note(ui, "Too few records with the throttle in the time shown");
        return;
    };
    let what = match before {
        true => "Gyro before its filters",
        false => "Gyro after its filters, the log has none before",
    };
    let range = noise.throttle_range().map_or(String::new(), |(low, high)| {
        format!(" · throttle {low:.0} to {high:.0} %")
    });
    let text = format!("{what}{range}");
    let note_height = note_height(ui, &text);
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(
            ui.available_width(),
            (ui.available_height() - note_height).max(40.0),
        ),
        egui::Sense::hover(),
    );
    let font = theme::body(10.0);
    let left = 34.0;
    let bottom = 16.0;
    let area = Rect::from_min_max(
        rect.min + Vec2::new(left, 0.0),
        rect.max - Vec2::new(0.0, bottom),
    );
    let painter = ui.painter_at(rect);
    let values = noise.noise.iter().flatten().filter(|v| v.is_finite());
    let (low, high) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
        (lo.min(*v), hi.max(*v))
    });
    let bins = noise.frequencies.len();
    let top = *noise.frequencies.last().unwrap_or(&1.0);
    let mut mesh = egui::Mesh::default();
    let (w, h) = (
        area.width() / bins as f32,
        area.height() / THROTTLE_BINS as f32,
    );
    for (row, values) in noise.noise.iter().enumerate() {
        // Full throttle at the top
        let y = area.bottom() - (row + 1) as f32 * h;
        for (bin, value) in values.iter().enumerate() {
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
    painter.rect_stroke(
        area,
        0.0,
        Stroke::new(1.0, theme::line()),
        egui::StrokeKind::Inside,
    );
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
    // A mark every round number of hertz, five or so across
    let every = [10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0]
        .into_iter()
        .find(|every| top / every <= 6.0)
        .unwrap_or(1000.0);
    let marks = (top / every).floor() as usize;
    for k in 0..=marks {
        let frequency = every * k as f64;
        let x = area.left() + area.width() * (frequency / top) as f32;
        let align = match k {
            0 => egui::Align2::LEFT_TOP,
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
    note(ui, &text);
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
        note(ui, &why);
        return;
    }
    let figures: Vec<String> = AXES
        .iter()
        .zip(steps)
        .zip(AXIS_NAMES)
        .filter_map(|((_, step), name)| {
            let step = step.as_ref()?;
            let delay = step
                .delay()
                .map_or("—".into(), |d| format!("{:.0} ms", d * 1000.0));
            let overshoot = (step.peak().1 - 1.0) * 100.0;
            Some(format!(
                "{name} {delay} {overshoot:+.0}% ({} windows)",
                step.windows
            ))
        })
        .collect();
    let text = format!("Delay, overshoot: {}", figures.join(" · "));
    let note_height = note_height(ui, &text);
    let height = (ui.available_height() - note_height).max(40.0);
    Plot::new(("step response", ui.scope_id()))
        .height(height)
        .legend(Legend::default().position(egui_plot::Corner::RightBottom))
        .allow_zoom(false)
        .allow_drag(false)
        .allow_scroll(false)
        .show_background(false)
        .grid_color(theme::line())
        .include_y(0.0)
        .include_y(1.5)
        .custom_x_axes(vec![
            AxisHints::new_x().formatter(|mark, _| format!("{:.0} ms", mark.value * 1000.0))
        ])
        .custom_y_axes(vec![AxisHints::new_y().min_thickness(32.0)])
        .label_formatter(|hover| match hover {
            HoverPosition::NearDataPoint {
                plot_name,
                position,
                ..
            } => Some(format!(
                "{plot_name}\n{:.0} ms, {:.2}",
                position.x * 1000.0,
                position.y
            )),
            HoverPosition::Elsewhere { .. } => None,
        })
        .show(ui, |plot| {
            plot.hline(
                HLine::new("", 1.0)
                    .color(theme::ink_4())
                    .style(egui_plot::LineStyle::dashed_loose())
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
                            .width(1.5),
                    );
                }
            }
        });
    note(ui, &text);
}
