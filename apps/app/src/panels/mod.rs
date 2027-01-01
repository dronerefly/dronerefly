//! The panels of the views, and what they share: their drawings, their place in time.

pub mod analyser;
pub mod attitude;
pub mod canvas;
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

use std::cell::RefCell;
use std::rc::Rc;

use dronerefly_flight_display::details::Part;
use dronerefly_flight_display::step::{OVERS, Over};
use dronerefly_flight_display::{Chart, Units};
use dronerefly_flight_drawing::hands::{self, Hands, Input, is_on_playhead};
pub use dronerefly_flight_drawing::time::Across;
use dronerefly_model::Angle;
use dronerefly_model::Flight;
use dronerefly_session::Channels;
use nsh_core::prelude::*;

use self::analyser::Slot;
use crate::fingers::{Fingers, two_fingers};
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
            Panel::Attitude => dronerefly_flight_drawing::attitude::has_attitude(flight),
            Panel::Thrust => dronerefly_flight_drawing::thrust::has_thrust(flight),
            Panel::Sticks => dronerefly_flight_display::sticks::has_sticks(flight),
            Panel::Proximity => dronerefly_flight_drawing::proximity::has_obstacles(flight),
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

/// How much more time is shown after a turn of the wheel
pub fn wheeled(event: &WheelEvent) -> f64 {
    hands::wheeled(event.delta.points(px(20.0)).y.0, event.modifiers.ctrl)
}

/// How much more time is shown after a step of a pinch
pub fn pinched(event: &PinchEvent) -> f64 {
    hands::pinched(event.delta.0)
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
    let hands = Rc::new(RefCell::new(Hands::default()));
    let take = {
        let (player, across) = (player.clone(), across.clone());
        Rc::new(move |input: Input| {
            let (across, t) = untracked(|| (across(), player.playhead.get()));
            let acts = hands
                .borrow_mut()
                .take(input, across, t, player.flight.end());
            player.act(acts);
        })
    };
    let on_playhead = signal(false);
    let fingers = Fingers::default();
    let (alone, two) = (fingers.clone(), take.clone());
    let view = two_fingers(view, &fingers, move |from, together| {
        let (two, at) = (two.clone(), from.map(|[x, _]| x));
        two(Input::Fingers { at, together });
        Box::new(move |now| {
            let at = now.map(|[x, _]| x);
            two(Input::FingersMove { at });
        })
    });
    let (pressed, dragged, wheel, pinch, hovered, left) = (
        take.clone(),
        take.clone(),
        take.clone(),
        take.clone(),
        take.clone(),
        take,
    );
    let player = player.clone();
    view.cursor(move || match on_playhead.get() {
        true => Cursor::EwResize,
        false => Cursor::Auto,
    })
    .claim_touches(TouchClaim::on_start())
    .on_responder_grant(move |event: &ResponderEvent| {
        if !fingers.are_two() {
            let (x, at) = (event.location.x.0, event.timestamp);
            pressed(Input::Press { x, at });
        }
    })
    .on_responder_move(move |event: &ResponderEvent| {
        if !alone.are_two() {
            let x = event.location.x.0;
            dragged(Input::Drag { x });
        }
    })
    .on_wheel(move |event: &WheelEvent| {
        if !takes(event) {
            let by = event.delta.points(px(20.0));
            wheel(Input::Wheel {
                x: event.position.x.0,
                by: [by.x.0, by.y.0],
                ctrl: event.modifiers.ctrl,
            });
        }
    })
    .on_pinch(move |event: &PinchEvent| {
        let (x, by) = (event.position.x.0, event.delta.0);
        pinch(Input::Pinch { x, by });
    })
    .on_mouse_move(move |event: &MouseEvent| {
        // A drag keeps the cursor it started with, and reads the playhead
        if event.pressed_button.is_some() {
            return hovered(Input::Leave);
        }
        let x = event.position.x.0;
        hovered(Input::Hover { x });
        let on = is_on_playhead(x, across(), player.playhead.get_untracked());
        if on_playhead.get_untracked() != on {
            on_playhead.set(on);
        }
    })
    .on_mouse_leave(move |_: &MouseEvent| left(Input::Leave))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_shown_is_worked_out_again_past_a_step_of_it_only() {
        let at = |t: f64| steady((t, t + 60.0), 600.0);
        assert_eq!(at(100.0), at(99.2));
        assert_eq!(at(100.0 + 1e-9), at(100.0));
        assert_ne!(at(100.0), at(101.5));
        assert_eq!(steady((0.0, 600.0), 600.0), (0.0, 600.0));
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
