//! The panels of the views, and what they share: their drawings, their place in time.

pub mod analyser;
pub mod attitude;
pub mod chart;
pub mod details;
pub mod events;
pub mod frames;
pub mod plot;
pub mod proximity;
pub mod snapshots;
pub mod states;
pub mod step;
pub mod sticks;
pub mod thrust;

use std::rc::Rc;

use dronerefly_flight_display::details::Part;
use dronerefly_flight_display::step::{OVERS, Over};
use dronerefly_flight_display::{Chart, Units};
use dronerefly_model::Angle;
use dronerefly_model::Flight;
use dronerefly_session::Channels;
use nsh_core::prelude::*;

use self::analyser::Slot;
use crate::fingers::{Fingers, Held, two_fingers};
use crate::icons;
use crate::menu::{Lead, Row};
use crate::player::Player;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Panel {
    Map,
    States,
    Events,
    Details,
    Batteries,
    Attitude,
    Thrust,
    Sticks,
    Proximity,
    Step,
    Snapshots,
    Frames,
    Analyser(Slot),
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
            Panel::Attitude => "Attitude",
            Panel::Thrust => "Motor thrust",
            Panel::Sticks => "Sticks",
            Panel::Proximity => "Proximity",
            Panel::Step => "Step response",
            Panel::Snapshots => "Snapshots",
            Panel::Frames => "Frames",
            Panel::Analyser(slot) => slot.kind().label(),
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
            Panel::Attitude => "aircraft",
            Panel::Thrust => "thrust",
            Panel::Sticks => "remote",
            Panel::Proximity => "proximity",
            Panel::Step => "step",
            Panel::Snapshots => "snapshots",
            Panel::Frames => "frames",
            Panel::Analyser(slot) => slot.id(),
            Panel::Chart(chart) => chart.id(),
        }
    }

    pub fn from_id(id: &str) -> Option<Panel> {
        let mut panels = catalog().into_iter().flat_map(|(_, _, panels)| panels);
        panels.find(|panel| panel.id() == id)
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
                    Units::METRIC,
                    true,
                    Part::Batteries,
                );
                !shown.sections.is_empty()
            }
            Panel::Attitude => attitude::has_attitude(flight),
            Panel::Thrust => thrust::has_thrust(flight),
            Panel::Sticks => dronerefly_flight_display::sticks::has_sticks(flight),
            Panel::Proximity => proximity::has_obstacles(flight),
            Panel::Step => dronerefly_flight_display::step::has_data(flight),
            Panel::Snapshots => !flight.media().is_empty(),
            Panel::Frames => flight.channels().any(|c| flight.sampled(c).is_some()),
            Panel::Analyser(slot) => slot.is_in(flight),
            Panel::Chart(chart) => chart.has_data(flight),
        }
    }
}

/// Every panel there is, by what it is about, with its icon
pub fn catalog() -> Vec<(&'static str, &'static str, Vec<Panel>)> {
    use Chart::*;
    const AXES: [Angle; 3] = [Angle::Roll, Angle::Pitch, Angle::Yaw];
    let charts = |charts: &[Chart]| charts.iter().map(|c| Panel::Chart(*c)).collect::<Vec<_>>();
    let mut flight = charts(&[
        Height,
        Speed,
        DistanceToHome,
        PositionError,
        Attitude,
        Gimbal,
    ]);
    flight.push(Panel::States);
    let mut battery = charts(&[
        Battery,
        FlightTime,
        Voltage,
        Current,
        Temperature,
        Cells(1),
        CellImbalance,
    ]);
    battery.push(Panel::Batteries);
    let mut piloting = charts(&AXES.map(AttitudeTracking));
    piloting.extend(charts(&[Sticks, YawResponse]));
    let sensors = charts(&[
        Signal,
        Gps,
        GpsAccuracy,
        GpsJamming,
        Rtk,
        Obstacles,
        VibrationLevel,
        Vibration,
        EkfTests,
        Compass,
    ]);
    let mut tuning = charts(&AXES.map(Tracking));
    tuning.extend(charts(&AXES.map(Pid)));
    tuning.extend(charts(&AXES.map(Filtering)));
    tuning.extend(charts(&[
        DTerm,
        Motors,
        MotorSpeed,
        Throttle,
        HeightTracking,
        ClimbTracking,
    ]));
    let mut analyses = vec![Slot::Spectrum, Slot::Heat, Slot::Vibration, Slot::Error]
        .into_iter()
        .map(Panel::Analyser)
        .collect::<Vec<_>>();
    analyses.push(Panel::Step);
    let views = vec![
        Panel::Map,
        Panel::Attitude,
        Panel::Thrust,
        Panel::Sticks,
        Panel::Proximity,
        Panel::Events,
        Panel::Snapshots,
        Panel::Details,
        Panel::Frames,
    ];
    vec![
        ("Views", icons::VIEW, views),
        ("Flight", icons::FLIGHT, flight),
        ("Battery", icons::BATTERY, battery),
        ("Piloting", icons::PILOTING, piloting),
        ("Sensors", icons::SENSORS, sensors),
        ("Tuning", icons::TUNING, tuning),
        ("Analyses", icons::FILTERS, analyses),
    ]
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

/// The time an analysis is of. The one shown is taken by steps of a fiftieth of it: it moves with
/// the playhead, and all would be worked out again at each frame.
pub fn time_over(over: Over, player: &Player) -> (f64, f64) {
    let end = player.flight.end();
    match over {
        Over::Flight => (0.0, end),
        Over::Shown => steady(player.range.get(), end),
    }
}

fn steady((from, to): (f64, f64), end: f64) -> (f64, f64) {
    let step = ((to - from) * 20.0).round().max(1.0) / 1000.0;
    let near = |t: f64| ((t / step).round() * step).min(end);
    (near(from), near(to))
}

/// The times an analysis can be of, in a menu
pub fn overs(over: Signal<Over>) -> Lead {
    Lead {
        name: "Time analysed",
        now: Rc::new(move || {
            let known = OVERS.iter().find(|(of, _)| *of == over.get());
            known.map_or("", |(_, name)| *name).to_owned()
        }),
        rows: Rc::new(move || {
            let rows = OVERS
                .into_iter()
                .map(|(of, name)| Row::choice(name, over.get() == of, move || over.set(of)));
            rows.collect()
        }),
    }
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

/// How much more time is shown after a turn of the wheel
pub fn wheeled(event: &WheelEvent) -> f64 {
    let by = event.delta.points(px(20.0)).y.0;
    match pinch_in(by, event.modifiers.ctrl) {
        Some(scale) => 1.0 / f64::from(scale),
        None => (f64::from(by) * 0.0022).exp(),
    }
}

/// How much bigger a pinch on a touchpad makes things, when it comes as a wheel turned `by` points:
/// most browsers tell it so, with Control and by small steps. None for a wheel.
pub fn pinch_in(by: f32, ctrl: bool) -> Option<f32> {
    /// Points of the least notch of a wheel
    const NOTCH: f32 = 50.0;
    let is_pinch = cfg!(any(target_arch = "wasm32", test)) && ctrl && by.abs() < NOTCH;
    is_pinch.then(|| (-by * 0.01).exp())
}

/// How much more time is shown after a step of a pinch
pub fn pinched(event: &PinchEvent) -> f64 {
    1.0 / (1.0 + f64::from(event.delta.0)).max(0.1)
}

/// How the pointer moves in time over a panel: a drag moves the playhead, the wheel or a pinch
/// shows less time or more, a double click all of it
pub fn moves_time(
    view: View,
    player: &std::rc::Rc<crate::player::Player>,
    across: impl Fn() -> Across + Clone + 'static,
) -> View {
    moves_time_or(view, player, across, |_| false)
}

/// The same, for a view that may have another use for the wheel, told by `takes`
pub fn moves_time_or(
    view: View,
    player: &std::rc::Rc<crate::player::Player>,
    across: impl Fn() -> Across + Clone + 'static,
    takes: impl Fn(&WheelEvent) -> bool + 'static,
) -> View {
    /// Milliseconds between the two presses of a double click, at most
    const DOUBLE: f64 = 300.0;
    /// From the playhead, to be on it
    const NEAR: f32 = 5.0;
    let (grabbed, dragged, wheel, pinch, hovered, left) = (
        player.clone(),
        player.clone(),
        player.clone(),
        player.clone(),
        player.clone(),
        player.clone(),
    );
    let (at_grab, at_drag, at_wheel, at_pinch, at_hover) = (
        across.clone(),
        across.clone(),
        across.clone(),
        across.clone(),
        across,
    );
    let pressed = std::cell::Cell::new(f64::NEG_INFINITY);
    let on_playhead = signal(false);
    let fingers = Fingers::default();
    let (alone, held, at_fingers) = (fingers.clone(), player.clone(), at_grab.clone());
    // Where the playhead was before the last press
    let left_at = std::rc::Rc::new(std::cell::Cell::new(0.0));
    let was = left_at.clone();
    let view = two_fingers(view, &fingers, move |from, together| {
        // The first finger wasn't there to choose a time
        if together {
            held.seek(was.get());
        }
        let (across, player) = (untracked(&at_fingers), held.clone());
        let sides = [across.left, across.right];
        let held = Held::new(from, sides, (across.from, across.to));
        Box::new(move |now| {
            let (from, to) = held.shows(now);
            player.show(from, to);
        })
    });
    view.cursor(move || match on_playhead.get() {
        true => Cursor::EwResize,
        false => Cursor::Auto,
    })
    .claim_touches(TouchClaim::on_start())
    .on_responder_grant(move |event: &ResponderEvent| {
        if fingers.are_two() {
            return;
        }
        let last = pressed.replace(event.timestamp);
        if event.timestamp - last < DOUBLE {
            grabbed.show(0.0, grabbed.flight.end());
        }
        left_at.set(grabbed.playhead.get_untracked());
        grabbed.seek(at_grab().t(event.location.x.0));
    })
    .on_responder_move(move |event: &ResponderEvent| {
        if alone.are_two() {
            return;
        }
        dragged.seek(at_drag().t(event.location.x.0));
    })
    .on_wheel(move |event: &WheelEvent| {
        if takes(event) {
            return;
        }
        let by = event.delta.points(px(20.0));
        let across = at_wheel();
        if by.x.0.abs() > by.y.0.abs() {
            let width = f64::from((across.right - across.left).max(1.0));
            let by = f64::from(by.x.0) * (across.to - across.from) / width;
            wheel.show(across.from + by, across.to + by);
        } else {
            wheel.zoom(wheeled(event), across.t(event.position.x.0));
        }
    })
    .on_pinch(move |event: &PinchEvent| {
        pinch.zoom(pinched(event), at_pinch().t(event.position.x.0));
    })
    .on_mouse_move(move |event: &MouseEvent| {
        let across = at_hover();
        let x = event.position.x.0;
        let over = event.pressed_button.is_none() && x >= across.left && x <= across.right;
        hovered.pointed.set(over.then(|| across.t(x)));
        // A drag keeps the one it started with
        if event.pressed_button.is_none() {
            let t = hovered.playhead.get_untracked();
            let on = over && (across.x(t) - x).abs() < NEAR;
            if on_playhead.get_untracked() != on {
                on_playhead.set(on);
            }
        }
    })
    .on_mouse_leave(move |_: &MouseEvent| left.pointed.set(None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingers_apart_show_less_time_and_together_more() {
        let by = |delta| {
            let mut event = PinchEvent::default();
            event.delta = percentage(delta);
            pinched(&event)
        };
        assert!(by(0.1) < 1.0);
        assert!(by(-0.1) > 1.0);
        assert!((by(0.0) - 1.0).abs() < 1e-9);
        // Never to nothing nor the other way
        assert!(by(-2.0) > 0.0 && by(-2.0).is_finite());
    }

    #[test]
    fn a_pinch_that_comes_as_a_wheel_is_told_from_one() {
        assert_eq!(pinch_in(5.0, false), None);
        // A notch of a wheel, with Control held
        assert_eq!(pinch_in(100.0, true), None);
        assert!(pinch_in(-5.0, true).unwrap() > 1.0);
        assert!(pinch_in(5.0, true).unwrap() < 1.0);
    }

    #[test]
    fn the_time_shown_is_worked_out_again_past_a_step_of_it_only() {
        let at = |t: f64| steady((t, t + 60.0), 600.0);
        assert_eq!(at(100.0), at(99.2));
        assert_eq!(at(100.0 + 1e-9), at(100.0));
        assert_ne!(at(100.0), at(101.5));
        assert_eq!(steady((0.0, 600.0), 600.0), (0.0, 600.0));
    }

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

    #[test]
    fn no_panel_is_twice_in_the_catalog_nor_shares_its_id() {
        let mut ids: Vec<_> = catalog()
            .into_iter()
            .flat_map(|(_, _, panels)| panels)
            .map(Panel::id)
            .collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);
    }
}
