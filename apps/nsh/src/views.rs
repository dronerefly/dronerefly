//! The views ready for a flight, each a question about it: its panels, side by side.

use dronerefly_flight_display::Chart;
use dronerefly_model::{Angle, Flight, LogKind};

use crate::icons;
use crate::layout::{Node, column, folded, leaf, row};
use crate::panels::Panel::{self, Batteries, Details, Events, Map};
use crate::panels::analyser::Slot;

#[derive(Clone, PartialEq)]
pub struct Ready {
    pub name: &'static str,
    pub icon: &'static str,
    pub layout: Node,
}

/// A chart in its share of the room
fn chart(chart: Chart) -> Node {
    leaf(Panel::Chart(chart), 1.0)
}

fn fold(chart: Chart) -> Node {
    folded(Panel::Chart(chart))
}

fn charts(charts: impl IntoIterator<Item = Chart>) -> Vec<Node> {
    charts.into_iter().map(chart).collect()
}

const AXES: [Angle; 3] = [Angle::Roll, Angle::Pitch, Angle::Yaw];

fn wide(chart: Chart, weight: f32) -> Node {
    leaf(Panel::Chart(chart), weight)
}

fn analyser(slot: Slot, weight: f32) -> Node {
    leaf(Panel::Analyser(slot), weight)
}

/// The views the flight has enough for, by the kind of its log
pub fn ready(flight: &Flight) -> Vec<Ready> {
    let mut views = match LogKind::of(&flight.meta) {
        LogKind::CameraDrone => camera(),
        LogKind::Autopilot => autopilot(),
        LogKind::Fpv => fpv(),
        LogKind::Other => other(),
    };
    views.retain(|view| about(view.name, flight));
    views
}

fn view(name: &'static str, icon: &'static str, layout: Node) -> Ready {
    Ready { name, icon, layout }
}

fn main() -> Ready {
    let below = row(1.0, [leaf(Panel::States, 1.3), leaf(Events, 1.0)]);
    let beside = column(1.0, [leaf(Details, 2.6), leaf(Panel::Snapshots, 1.0)]);
    let layout = row(1.0, [column(2.3, [leaf(Map, 2.2), below]), beside]);
    view("Flight", icons::FLIGHT, layout)
}

fn path(charts_of: [Chart; 4]) -> Ready {
    let layout = row(1.0, [leaf(Map, 1.3), column(1.0, charts(charts_of))]);
    view("Path", icons::PATH, layout)
}

/// The sticks and the attitude, beside what they did
fn piloting() -> Ready {
    use Chart::*;
    let now = column(1.0, [leaf(Panel::Sticks, 1.0), leaf(Panel::Attitude, 1.0)]);
    let then = column(2.8, charts([Sticks, YawResponse, Attitude, Gimbal]));
    view("Piloting", icons::PILOTING, row(1.0, [now, then]))
}

fn pids() -> Ready {
    use Chart::*;
    let answers = column(1.0, [leaf(Panel::Step, 1.0), analyser(Slot::Error, 1.0)]);
    let axes = row(
        3.0,
        [
            column(1.0, charts(AXES.map(Tracking))),
            column(1.0, charts(AXES.map(Pid))),
        ],
    );
    let folds = [MotorSpeed, Throttle, HeightTracking, ClimbTracking].map(fold);
    let beside = [axes, chart(Motors)].into_iter().chain(folds);
    let layout = row(1.0, [answers, column(2.8, beside.collect::<Vec<_>>())]);
    view("PIDs", icons::TUNING, layout)
}

fn motors() -> Ready {
    use Chart::*;
    let work = [
        wide(Motors, 1.6),
        fold(MotorSpeed),
        fold(Throttle),
        chart(Sticks),
    ];
    let beside = [
        leaf(Panel::Attitude, 1.6),
        chart(Voltage),
        chart(Current),
        chart(Cells(1)),
    ];
    let layout = row(1.0, [column(1.6, work), column(1.0, beside)]);
    view("Motors", icons::MOTORS, layout)
}

fn data() -> Ready {
    let above = row(1.0, [leaf(Map, 1.5), leaf(Events, 1.0)]);
    let layout = column(1.0, [above, leaf(Panel::Frames, 1.2)]);
    view("Data", icons::TABLE, layout)
}

fn camera() -> Vec<Ready> {
    use Chart::*;
    let left = row(1.0, [wide(Battery, 2.0), chart(FlightTime)]);
    let power = column(1.0, charts([Voltage, Current, Temperature]));
    let cells = column(1.0, [wide(Cells(1), 2.0), chart(CellImbalance)]);
    let battery = row(
        1.0,
        [
            column(3.0, [left, row(2.0, [power, cells])]),
            leaf(Batteries, 1.1),
        ],
    );
    let around = column(1.3, [leaf(Map, 1.6), leaf(Panel::Proximity, 1.0)]);
    let sensors = [chart(Gps), fold(Rtk), chart(Signal), chart(Obstacles)];
    vec![
        main(),
        path([Height, Speed, DistanceToHome, PositionError]),
        view("Battery", icons::BATTERY, battery),
        view(
            "Sensors",
            icons::SENSORS,
            row(1.0, [around, column(1.0, sensors)]),
        ),
        piloting(),
        data(),
    ]
}

fn autopilot() -> Vec<Ready> {
    use Chart::*;
    let left = row(1.0, [wide(Battery, 2.0), chart(FlightTime)]);
    let battery = row(
        1.0,
        [
            column(1.8, [left, chart(Voltage), chart(Current)]),
            leaf(Batteries, 1.0),
        ],
    );
    let shaking = [
        chart(VibrationLevel),
        chart(Vibration),
        analyser(Slot::Vibration, 1.5),
    ];
    let sensors = [
        chart(EkfTests),
        chart(GpsAccuracy),
        fold(Gps),
        fold(GpsJamming),
        fold(Rtk),
        chart(Compass),
        chart(Signal),
        fold(Obstacles),
    ];
    let now = column(1.0, [leaf(Panel::Attitude, 1.6), leaf(Panel::Sticks, 1.0)]);
    let mut then = charts(AXES.map(AttitudeTracking));
    then.push(chart(Sticks));
    then.extend([YawResponse, Attitude, Gimbal].map(fold));
    vec![
        main(),
        path([Height, Speed, DistanceToHome, PositionError]),
        view("Battery", icons::BATTERY, battery),
        view(
            "Sensors",
            icons::SENSORS,
            row(1.0, [column(1.5, shaking), column(1.0, sensors)]),
        ),
        view(
            "Piloting",
            icons::PILOTING,
            row(1.0, [now, column(3.2, then)]),
        ),
        pids(),
        motors(),
        data(),
    ]
}

fn fpv() -> Vec<Ready> {
    use Chart::*;
    // Often without a position: what it did in place of where
    let below = row(1.3, [leaf(Panel::States, 1.3), leaf(Events, 1.0)]);
    let did = column(
        2.3,
        [
            leaf(Map, 1.6),
            wide(Tracking(Angle::Roll), 1.3),
            chart(Motors),
            chart(Throttle),
            below,
        ],
    );
    let beside = column(1.0, [leaf(Panel::Attitude, 1.0), leaf(Details, 2.0)]);
    let spectra = column(
        1.0,
        [analyser(Slot::Heat, 1.5), analyser(Slot::Spectrum, 1.0)],
    );
    let lines = [Motors]
        .into_iter()
        .chain(AXES.map(Filtering))
        .chain([DTerm]);
    let filters = row(1.0, [spectra, column(1.6, charts(lines))]);
    let data_of = column(1.0, [leaf(Events, 1.0), leaf(Panel::Frames, 1.8)]);
    vec![
        view("Flight", icons::FLIGHT, row(1.0, [did, beside])),
        piloting(),
        view("Filters", icons::FILTERS, filters),
        pids(),
        motors(),
        view("Data", icons::TABLE, data_of),
    ]
}

fn other() -> Vec<Ready> {
    use Chart::*;
    vec![
        main(),
        path([Height, Speed, DistanceToHome, Voltage]),
        data(),
    ]
}

/// Whether a view has what it is about, not only what is around it
fn about(name: &str, flight: &Flight) -> bool {
    let any = |charts: &[Chart]| charts.iter().any(|chart| chart.has_data(flight));
    match name {
        "Path" => Map.is_in(flight),
        "Battery" => any(&[Chart::Battery, Chart::Voltage]),
        "Sensors" => any(&[
            Chart::Gps,
            Chart::Vibration,
            Chart::VibrationLevel,
            Chart::EkfTests,
            Chart::Signal,
        ]),
        "Piloting" => any(&[Chart::Sticks, Chart::Attitude]),
        "PIDs" => any(&[Chart::Tracking(Angle::Roll)]),
        "Filters" => any(&[Chart::Filtering(Angle::Roll)]),
        "Motors" => any(&[Chart::Motors, Chart::MotorSpeed]),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Area;

    #[test]
    fn every_view_of_every_example_has_panels_and_none_twice() {
        for (title, file) in crate::flights::EXAMPLES {
            let flight = dronerefly_format::read(file).unwrap();
            let views = ready(&flight);
            assert!(views.len() >= 3, "{title}");
            for view in views {
                let area = Area {
                    w: 1000.0,
                    h: 800.0,
                    ..Area::default()
                };
                let has = |panel: Panel| panel.is_in(&flight);
                let (places, _) = view.layout.places(area, &has);
                assert!(!places.is_empty(), "{title}: {}", view.name);
                let mut ids: Vec<_> = places.iter().map(|p| p.panel.id()).collect();
                ids.sort_unstable();
                ids.dedup();
                assert_eq!(ids.len(), places.len(), "{}", view.name);
            }
        }
    }
}
