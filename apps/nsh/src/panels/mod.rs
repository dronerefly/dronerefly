//! The panels of the views, and what they share: their drawings, their place in time.

pub mod chart;
pub mod details;
pub mod events;
pub mod states;

use dronerefly_flight_display::details::Part;
use dronerefly_flight_display::{Chart, Units};
use dronerefly_model::Flight;
use dronerefly_session::Channels;
use nsh_core::prelude::*;

/// Until they can be chosen
pub const UNITS: Units = Units::Metric;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Panel {
    Map,
    States,
    Events,
    Details,
    Batteries,
    Chart(Chart),
}

impl Panel {
    pub fn title(self) -> &'static str {
        match self {
            Panel::Map => "Map",
            Panel::States => "Flight states",
            Panel::Events => "Events",
            Panel::Details => "Details",
            Panel::Batteries => "Battery details",
            Panel::Chart(chart) => chart.title(),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Panel::Map => "map",
            Panel::States => "states",
            Panel::Events => "events",
            Panel::Details => "details",
            Panel::Batteries => "batteries",
            Panel::Chart(chart) => chart.id(),
        }
    }

    /// Whether the flight has something to show in it
    pub fn is_in(self, flight: &Flight) -> bool {
        match self {
            Panel::Map => !flight.track().is_empty(),
            Panel::States => Chart::States.has_data(flight),
            Panel::Events => !flight.events().is_empty(),
            Panel::Details => true,
            Panel::Batteries => {
                let channels = Channels {
                    flight,
                    ground: None,
                };
                let shown = dronerefly_flight_display::details::details(
                    channels,
                    UNITS,
                    true,
                    Part::Batteries,
                );
                !shown.sections.is_empty()
            }
            Panel::Chart(chart) => chart.has_data(flight),
        }
    }
}

/// A canvas as large as the room it has, painted for its width and its height
pub fn painted(paint: impl Fn(f32, f32) -> Painter + 'static) -> View {
    let size = signal((0.0_f32, 0.0_f32));
    view()
        .absolute()
        .inset_0()
        .on_layout(move |b: &Bounds<Points>| size.set((b.size.width.0, b.size.height.0)))
        .child(
            canvas(move || match size.get() {
                (w, h) if w >= 1.0 && h >= 1.0 => paint(w, h),
                _ => Painter::new(),
            })
            .size_full(),
        )
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Points> {
    bounds(point(px(x), px(y)), size(px(w.max(0.0)), px(h.max(0.0))))
}

/// A line of a canvas, from a point to another
pub fn segment(painter: Painter, from: [f32; 2], to: [f32; 2]) -> Painter {
    painter
        .begin_path()
        .move_to(from[0], from[1])
        .line_to(to[0], to[1])
        .stroke()
}

/// Times across a width
#[derive(Clone, Copy)]
pub struct Across {
    pub left: f32,
    pub right: f32,
    pub from: f64,
    pub to: f64,
}

impl Across {
    pub fn x(&self, t: f64) -> f32 {
        let share = (t - self.from) / (self.to - self.from).max(1e-9);
        self.left + (self.right - self.left) * share as f32
    }

    pub fn t(&self, x: f32) -> f64 {
        let share = (x - self.left) / (self.right - self.left).max(1.0);
        self.from + (self.to - self.from) * f64::from(share)
    }

    /// The round times to write, far enough from each other
    pub fn ticks(&self) -> Vec<f64> {
        const STEPS: [f64; 13] = [
            1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1200.0, 1800.0, 3600.0,
        ];
        /// Points for a time
        const ROOM: f32 = 80.0;
        let most = f64::from(((self.right - self.left) / ROOM).max(1.0));
        let step = STEPS
            .into_iter()
            .find(|step| (self.to - self.from) / step <= most)
            .unwrap_or(STEPS[STEPS.len() - 1]);
        let first = (self.from / step).ceil() as i64;
        let last = (self.to / step).floor() as i64;
        (first..=last).map(|i| i as f64 * step).collect()
    }
}

/// How the pointer moves in time over a panel: a drag moves the playhead, the wheel shows less
/// time or more, a double click all of it
pub fn moves_time(
    view: View,
    player: &std::rc::Rc<crate::player::Player>,
    across: impl Fn() -> Across + Clone + 'static,
) -> View {
    /// Milliseconds between the two presses of a double click, at most
    const DOUBLE: f64 = 300.0;
    let (grabbed, dragged, wheel, hovered, left) = (
        player.clone(),
        player.clone(),
        player.clone(),
        player.clone(),
        player.clone(),
    );
    let (at_grab, at_drag, at_wheel, at_hover) =
        (across.clone(), across.clone(), across.clone(), across);
    let pressed = std::cell::Cell::new(f64::NEG_INFINITY);
    view.claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |event: &ResponderEvent| {
            let last = pressed.replace(event.timestamp);
            if event.timestamp - last < DOUBLE {
                grabbed.show(0.0, grabbed.flight.end());
            }
            grabbed.seek(at_grab().t(event.location.x.0));
        })
        .on_responder_move(move |event: &ResponderEvent| {
            dragged.seek(at_drag().t(event.location.x.0));
        })
        .on_wheel(move |event: &WheelEvent| {
            let by = event.delta.points(px(20.0));
            let across = at_wheel();
            if by.x.0.abs() > by.y.0.abs() {
                let width = f64::from((across.right - across.left).max(1.0));
                let by = f64::from(by.x.0) * (across.to - across.from) / width;
                wheel.show(across.from + by, across.to + by);
            } else {
                let factor = (f64::from(by.y.0) * 0.0022).exp();
                wheel.zoom(factor, across.t(event.position.x.0));
            }
        })
        .on_mouse_move(move |event: &MouseEvent| {
            let across = at_hover();
            let x = event.position.x.0;
            let over = event.pressed_button.is_none() && x >= across.left && x <= across.right;
            hovered.pointed.set(over.then(|| across.t(x)));
        })
        .on_mouse_leave(move |_: &MouseEvent| left.pointed.set(None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_times_written_are_round_and_apart() {
        let across = Across {
            left: 0.0,
            right: 400.0,
            from: 12.0,
            to: 190.0,
        };
        assert_eq!(across.ticks(), [60.0, 120.0, 180.0]);
        assert_eq!(across.x(across.t(130.0)).round(), 130.0);
    }
}
