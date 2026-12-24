//! The sticks of the remote controller at the playhead, over the bottom of the map or as a panel
//! of their own: the left one and the right one, each with the axes the pilot's mode puts there

use dronerefly_model::{Channel, FlightLog, Stick};
use egui::{vec2, Color32, Pos2, Rect, Sense, Stroke, Ui, UiBuilder};
use serde::{Deserialize, Serialize};

use crate::theme;
use crate::ui::hint::{self, Hint, Outline, Side};
use crate::ui::icons::Icon;
use crate::ui::widgets;

/// The side of the square of a stick, in points
const SIZE: f32 = 56.0;
/// The radius of the head of a stick
const HEAD: f32 = 5.0;

/// Room between the sticks of the panel
const GAP: f32 = 10.0;

/// Which axes each stick of the remote moves: the pilot's choice, the same for every flight
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StickMode {
    /// Left: yaw and pitch; right: roll and throttle
    Mode1,
    /// Left: yaw and throttle; right: roll and pitch. The most common.
    #[default]
    Mode2,
    /// Left: roll and pitch; right: yaw and throttle
    Mode3,
    /// Left: roll and throttle; right: yaw and pitch
    Mode4,
}

impl StickMode {
    pub const ALL: [StickMode; 4] = [
        StickMode::Mode1,
        StickMode::Mode2,
        StickMode::Mode3,
        StickMode::Mode4,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StickMode::Mode1 => "Mode 1",
            StickMode::Mode2 => "Mode 2",
            StickMode::Mode3 => "Mode 3",
            StickMode::Mode4 => "Mode 4",
        }
    }

    /// The axes of the left stick then of the right one, each horizontal then vertical
    pub fn axes(self) -> [[Stick; 2]; 2] {
        use Stick::*;
        match self {
            StickMode::Mode1 => [[Yaw, Pitch], [Roll, Throttle]],
            StickMode::Mode2 => [[Yaw, Throttle], [Roll, Pitch]],
            StickMode::Mode3 => [[Roll, Pitch], [Yaw, Throttle]],
            StickMode::Mode4 => [[Roll, Throttle], [Yaw, Pitch]],
        }
    }
}

fn name(stick: Stick) -> &'static str {
    match stick {
        Stick::Roll => "Roll",
        Stick::Pitch => "Pitch",
        Stick::Throttle => "Throttle",
        Stick::Yaw => "Yaw",
    }
}

/// The left stick then the right one at `t`, each its horizontal then vertical axis from -1 to
/// 1. A stick the log leaves out stays in the middle; None when the log has no sticks.
fn axes(flight: &FlightLog, t: f64, mode: StickMode) -> Option<[[f32; 2]; 2]> {
    if !has_sticks(flight) {
        return None;
    }
    let value = |stick| {
        flight
            .value_at(Channel::Stick(stick), t)
            .filter(|v| !v.is_nan())
            .map_or(0.0, |v| v.clamp(-1.0, 1.0) as f32)
    };
    Some(mode.axes().map(|stick| stick.map(value)))
}

pub fn has_sticks(flight: &FlightLog) -> bool {
    [Stick::Yaw, Stick::Throttle, Stick::Roll, Stick::Pitch]
        .iter()
        .any(|&s| {
            flight
                .series(Channel::Stick(s))
                .is_some_and(|s| s.has_values())
        })
}

/// Draws both sticks at `rect`, of [`overlay_size`], when the flight has them: their gates alone
/// over the map, on the plates' color, each `side` wide and `gap` apart
pub fn overlay(
    ui: &mut Ui,
    rect: Rect,
    flight: &FlightLog,
    t: f64,
    mode: StickMode,
    side: f32,
    gap: f32,
) {
    let Some([left, right]) = axes(flight, t, mode) else {
        return;
    };
    let [left_names, right_names] = mode.axes().map(|stick| stick.map(name));
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let well = theme::overlay();
            let percent = |v: f32| format!("{:.0}%", v * 100.0);
            for ([x, y], title, names) in [
                (left, "Left stick", left_names),
                (right, "Right stick", right_names),
            ] {
                let response = stick(ui, side, x, y, well);
                if response.hovered() {
                    let hint = Hint {
                        title,
                        values: vec![(names[0], percent(x)), (names[1], percent(y))],
                        detail: None,
                    };
                    let outline = Outline::Circle(response.rect.center(), side / 2.0 + 2.0);
                    hint::show(ui, &response, outline, Side::Above, 6.0, hint);
                }
            }
        });
    });
}

/// The size of the sticks over the map, when the flight has them
pub fn overlay_size(flight: &FlightLog, side: f32, gap: f32) -> Option<egui::Vec2> {
    has_sticks(flight).then(|| vec2(2.0 * side + gap, side))
}

/// Both sticks as a panel, as large as it allows, with their names below
#[profiling::function]
pub fn ui(ui: &mut Ui, flight: &FlightLog, t: f64, mode: StickMode) {
    let Some([left_axes, right_axes]) = axes(flight, t, mode) else {
        widgets::placeholder(ui, Icon::Sticks, "Sticks", "This log has no sticks");
        return;
    };
    let area = ui.available_rect_before_wrap();
    let label = 18.0;
    let gap = 2.0 * GAP;
    let size = ((area.width() - gap) / 2.0)
        .min(area.height() - label)
        .clamp(32.0, 220.0);
    let width = 2.0 * size + gap;
    let top = area.center().y - (size + label) / 2.0;
    let left = area.center().x - width / 2.0;
    let [left_names, right_names] = mode
        .axes()
        .map(|[x, y]| format!("{} and {}", name(x), name(y).to_lowercase()));
    let left_name = format!("Left stick: {}", left_names.to_lowercase());
    let right_name = format!("Right stick: {}", right_names.to_lowercase());
    for (index, ([x, y], name, short)) in [
        (left_axes, left_name, "Left"),
        (right_axes, right_name, "Right"),
    ]
    .into_iter()
    .enumerate()
    {
        let min = Pos2::new(left + index as f32 * (size + gap), top);
        let rect = Rect::from_min_size(min, vec2(size, size));
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            stick(ui, size, x, y, theme::sunken().gamma_multiply(0.45)).on_hover_text(name)
        });
        ui.painter().text(
            Pos2::new(rect.center().x, rect.bottom() + label / 2.0 + 2.0),
            egui::Align2::CENTER_CENTER,
            short,
            theme::body(12.0),
            theme::ink_3(),
        );
    }
    ui.allocate_rect(area, Sense::hover());
}

/// One stick: its gate, rings at half and full travel, a cross through the middle, and the
/// head where it is, `x` to the right and `y` up from -1 to 1
fn stick(ui: &mut Ui, size: f32, x: f32, y: f32, well: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let painter = ui.painter();
    let center = rect.center();
    let radius = size / 2.0;
    // Larger in a panel than over the map
    let head_radius = (HEAD * size / SIZE).clamp(HEAD, 9.0);
    let faint = Stroke::new(1.0, theme::line());

    // The gate: a dark well with a soft edge
    painter.circle(center, radius, well, faint);
    painter.circle_stroke(
        center,
        radius / 2.0,
        Stroke::new(1.0, theme::line().gamma_multiply(0.6)),
    );
    let arm = radius - 6.0;
    painter.line_segment([center - vec2(arm, 0.0), center + vec2(arm, 0.0)], faint);
    painter.line_segment([center - vec2(0.0, arm), center + vec2(0.0, arm)], faint);

    // The head, kept in the gate: full travel on both axes reaches its edge
    let reach = radius - head_radius - 3.0;
    let mut offset = vec2(x, -y);
    if offset.length() > 1.0 {
        offset = offset.normalized();
    }
    let head = center + offset * reach;
    let moved = offset.length() > 0.02;
    if moved {
        painter.line_segment(
            [center, head],
            Stroke::new(2.5, theme::accent().gamma_multiply(0.85)),
        );
    }
    painter.circle_filled(
        center,
        2.0,
        if moved {
            theme::accent()
        } else {
            theme::ink_3()
        },
    );
    painter.circle_filled(
        head + vec2(0.0, 1.0),
        head_radius + 1.5,
        Color32::from_black_alpha(140),
    );
    painter.circle(
        head,
        head_radius,
        theme::ink(),
        Stroke::new(1.5, theme::accent()),
    );
    response
}
