//! The obstacles around the aircraft at the playhead, as its sensors saw them, in two flat
//! views: from above, its nose up, an arc on each side at the distance of the nearest obstacle;
//! from the side, its nose to the right, an arc above and below it. Amber within 10 m and red
//! within 4 m; under them, whether the aircraft was braking or going around one.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use dronerefly_model::{Channel, Direction, Flag, FlightLog, Quantity, StateCategory};
use egui::{vec2, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui};

use crate::theme;
use crate::ui::icons::Icon;
use crate::ui::widgets;
use crate::units::Units;

/// Meters the radar reaches, and within which an obstacle turns amber, then red
const REACH: f64 = 10.0;
const NEAR: f64 = dronerefly_model::alerts::OBSTACLE.caution;
const CLOSE: f64 = dronerefly_model::alerts::OBSTACLE.danger;
/// Radians each side of a sensor's direction its arc spans
const SPAN: f32 = 0.6;

/// The directions seen from above, clockwise from the nose, which is up
const FROM_ABOVE: [(Direction, &str, f32); 4] = [
    (Direction::Front, "Front", 0.0),
    (Direction::Right, "Right", FRAC_PI_2),
    (Direction::Back, "Back", PI),
    (Direction::Left, "Left", 3.0 * FRAC_PI_2),
];
/// The directions seen from the side, clockwise from up, the nose to the right
const FROM_THE_SIDE: [(Direction, &str, f32); 2] = [
    (Direction::Up, "Above", 0.0),
    (Direction::Down, "Below", PI),
];

/// Whether the flight has distances to obstacles
pub fn has_obstacles(flight: &FlightLog) -> bool {
    [
        Direction::Front,
        Direction::Back,
        Direction::Left,
        Direction::Right,
        Direction::Up,
        Direction::Down,
    ]
    .into_iter()
    .any(|direction| flight.has(Channel::Obstacle(direction)))
}

#[profiling::function]
pub fn ui(ui: &mut Ui, flight: &FlightLog, t: f64, units: Units) {
    if !has_obstacles(flight) {
        widgets::placeholder(
            ui,
            Icon::Proximity,
            "Proximity",
            "This log has no obstacle sensors",
        );
        return;
    }
    let area = ui.available_rect_before_wrap();
    ui.allocate_rect(area, Sense::hover());
    let painter = ui.painter().with_clip_rect(area);
    let distance = |direction| {
        flight
            .value_at(Channel::Obstacle(direction), t)
            .filter(|d| d.is_finite() && *d > 0.0)
    };
    let written = |meters: f64| {
        format!(
            "{} {}",
            widgets::number(units.convert(Quantity::Length, meters), 1),
            units.unit(Quantity::Length)
        )
    };

    // The two views side by side when the panel is wide, else one over the other, the row of
    // flags under them
    let (row, gap) = (22.0, 12.0);
    let wide = area.width() >= area.height();
    let side = if wide {
        ((area.width() - 24.0 - gap) / 2.0).min(area.height() - row - 24.0)
    } else {
        (area.width() - 24.0).min((area.height() - row - 24.0 - gap) / 2.0)
    }
    .clamp(80.0, 360.0);
    // Centered in the panel's height: the two views and their flags between them side by side,
    // else the two views and the row of flags under them
    let content = if wide { side } else { 2.0 * side + gap + row };
    let top = area.top() + ((area.height() - content) / 2.0).max(8.0);
    let first = Pos2::new(area.center().x, top + side / 2.0);
    let (above, beside) = if wide {
        let shift = vec2((side + gap) / 2.0, 0.0);
        (first - shift, first + shift)
    } else {
        (first, first + vec2(0.0, side + gap))
    };
    // The nose's way in each, and how much of the aircraft's width shows across it: all of it
    // from above, some from the side, as if seen a little from above
    let views = [
        (above, &FROM_ABOVE[..], (0.0, 1.0)),
        (beside, &FROM_THE_SIDE[..], (FRAC_PI_2, 0.6)),
    ];
    for (center, directions, nose) in views {
        // Room for the names and distances around the circle
        let view = Flat {
            center,
            outer: side / 2.0 - 30.0,
        };
        view.draw(&painter, directions, nose, &distance, &written);
    }

    // What the aircraft did about them, in a row centered under the views
    // Side by side, at the height of the names under the views, between them; else under them
    let chip_height = theme::body(11.0).size + 6.0;
    let y = if wide {
        beside.y + side / 2.0 - 8.0 - chip_height / 2.0
    } else {
        beside.y + side / 2.0 + 12.0
    };
    let on = |flag| {
        flight
            .state_at(Channel::Flag(flag), t)
            .is_some_and(|value| value.category == StateCategory::On)
    };
    let chips: Vec<_> = [
        (Flag::ObstacleBraking, "Braking", theme::error()),
        (Flag::AvoidingObstacle, "Avoiding", theme::warning()),
    ]
    .into_iter()
    .filter(|(flag, _, _)| on(*flag))
    .map(|(_, name, color)| {
        let galley = painter.layout_no_wrap(name.to_owned(), theme::body(11.0), color);
        (galley, color)
    })
    .collect();
    let (pad, spacing) = (vec2(14.0, 6.0), 6.0);
    let width: f32 = chips
        .iter()
        .map(|(galley, _)| galley.size().x + pad.x)
        .sum::<f32>()
        + spacing * chips.len().saturating_sub(1) as f32;
    let mut x = area.center().x - width / 2.0;
    for (galley, color) in chips {
        let chip = Rect::from_min_size(Pos2::new(x, y), galley.size() + pad);
        painter.rect(
            chip,
            CornerRadius::same((chip.height() / 2.0) as u8),
            color.gamma_multiply(0.12),
            Stroke::new(1.0, color),
            egui::StrokeKind::Inside,
        );
        painter.galley(chip.min + vec2(7.0, 3.0), galley, color);
        x = chip.right() + spacing;
    }
}

/// A flat view around the aircraft: a circle at the reach of its sensors, angles clockwise
/// from up
struct Flat {
    center: Pos2,
    outer: f32,
}

impl Flat {
    /// Where a point is, toward an angle at a part `r` of the reach
    fn at(&self, angle: f32, r: f32) -> Pos2 {
        self.center + vec2(angle.sin(), -angle.cos()) * r * self.outer
    }

    /// The rings, the axes of the `directions`, the aircraft toward the `nose`'s angle, as wide
    /// as its part, and each direction's arc at the distance of its obstacle, named outside the
    /// circle
    fn draw(
        &self,
        painter: &Painter,
        directions: &[(Direction, &str, f32)],
        (nose, width): (f32, f32),
        distance: &dyn Fn(Direction) -> Option<f64>,
        written: &dyn Fn(f64) -> String,
    ) {
        let radius = |meters: f64| (meters.min(REACH) / REACH) as f32;
        let faint = |ink: f32| Stroke::new(1.0, faded(ink));

        // The rings, every 2.5 m, the outer one at the reach
        for meters in [2.5, 5.0, 7.5, REACH] {
            let strong = meters == 5.0 || meters == REACH;
            painter.circle_stroke(
                self.center,
                radius(meters) * self.outer,
                faint(if strong { 0.16 } else { 0.08 }),
            );
        }
        // The axes of the sensors
        for &(_, _, angle) in directions {
            painter.line_segment(
                [self.at(angle, radius(1.2)), self.at(angle, 1.0)],
                faint(0.08),
            );
        }
        // Faintly filled, over the lines, which are opaque, so that those under it are lit as
        // evenly as the ground around them
        painter.circle_filled(self.center, self.outer, theme::ink().gamma_multiply(0.03));
        aircraft(
            painter,
            self.center,
            nose,
            width,
            (self.outer * 0.14).clamp(10.0, 26.0),
        );

        for &(direction, name, angle) in directions {
            let out = vec2(angle.sin(), -angle.cos());
            // Outside the circle, away from its middle
            let label_at = self.at(angle, 1.0) + out * 22.0;
            let Some(meters) = distance(direction) else {
                label(painter, label_at, name, "—", theme::ink_4());
                continue;
            };
            let color = shade(meters);
            let r = radius(meters).max(radius(1.2));
            let points: Vec<Pos2> = (0..=32)
                .map(|i| self.at(angle - SPAN + 2.0 * SPAN * i as f32 / 32.0, r))
                .collect();
            let stroke = if meters <= NEAR {
                // The sector up to it, faintly, then the arc
                let mut sector = vec![self.center];
                sector.extend(points.iter().copied());
                painter.add(Shape::convex_polygon(
                    sector,
                    color.gamma_multiply(0.08),
                    Stroke::NONE,
                ));
                Stroke::new(4.0, color)
            } else {
                Stroke::new(2.0, faded(0.2))
            };
            painter.add(Shape::line(points, stroke));
            let ink = if meters <= NEAR {
                color
            } else {
                theme::ink_3()
            };
            label(painter, label_at, name, &written(meters), ink);
        }
        // The distances of the strong rings, inside each, over every line and arc, on the ground
        // of the circle that hides those under them
        let angle = nose + FRAC_PI_4 + PI;
        let inward = -vec2(angle.sin(), -angle.cos());
        let align = Align2([
            if inward.x > 0.0 {
                egui::Align::Min
            } else {
                egui::Align::Max
            },
            if inward.y > 0.0 {
                egui::Align::Min
            } else {
                egui::Align::Max
            },
        ]);
        for meters in [5.0, REACH] {
            let galley = painter.layout_no_wrap(written(meters), theme::mono(9.5), theme::ink_4());
            let at = self.at(angle, radius(meters)) + inward * 4.0;
            let rect = align.anchor_size(at, galley.size());
            painter.rect_filled(rect.expand(2.0), CornerRadius::same(2), faded(0.03));
            painter.galley(rect.min, galley, theme::ink_4());
        }
    }
}

/// The aircraft at `center`, an arrowhead of `length` toward the angle of its `nose`, a part
/// `width` of its full width across: its two faces lit apart, as a dart of some depth is, so
/// that it still reads as one when seen nearly edge on
fn aircraft(painter: &Painter, center: Pos2, nose: f32, width: f32, length: f32) {
    let ahead = vec2(nose.sin(), -nose.cos());
    let across = ahead.rot90() * width;
    let tip = center + ahead * length * 0.6;
    let notch = center - ahead * length * 0.15;
    let wing = |side: f32| center - ahead * length * 0.4 + across * side * length * 0.45;
    for (side, ink) in [(1.0, theme::ink_2()), (-1.0, theme::ink_3())] {
        painter.add(Shape::convex_polygon(
            vec![tip, wing(side), notch],
            ink,
            Stroke::NONE,
        ));
    }
}

/// A direction's name over its distance in its `ink`, centered on `at`
fn label(painter: &Painter, at: Pos2, name: &str, value: &str, ink: Color32) {
    let mut job = egui::text::LayoutJob {
        halign: egui::Align::Center,
        ..Default::default()
    };
    let format = |font_id, color| egui::TextFormat {
        font_id,
        color,
        ..Default::default()
    };
    job.append(name, 0.0, format(theme::body(10.5), theme::ink_3()));
    job.append("\n", 0.0, format(theme::body(10.5), theme::ink_3()));
    job.append(value, 0.0, format(theme::mono(10.5), ink));
    let galley = painter.layout_job(job);
    // Its lines centered: laid out around the point it is painted at, as wide each way
    painter.galley(at - vec2(0.0, galley.size().y / 2.0), galley, ink);
}

/// The ink, faint by `ink` over the ground of the panel, and opaque: see-through lines would
/// add up where they cross
fn faded(ink: f32) -> Color32 {
    let (ground, full) = (theme::bg(), theme::ink());
    let mix = |from: u8, to: u8| {
        (f32::from(from) + (f32::from(to) - f32::from(from)) * ink).round() as u8
    };
    Color32::from_rgb(
        mix(ground.r(), full.r()),
        mix(ground.g(), full.g()),
        mix(ground.b(), full.b()),
    )
}

/// Amber within 10 m, red within 4 m
fn shade(meters: f64) -> Color32 {
    if meters <= CLOSE {
        theme::error()
    } else {
        theme::warning()
    }
}
