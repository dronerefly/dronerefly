//! The views of a flight: those ready, each a question about it, then the user's own. Those ready
//! are of its kind, the user's own are the same for every flight.

use std::collections::BTreeMap;

use dronerefly_flight_display::Chart;
use dronerefly_model::{Angle, Flight, LogKind};
use serde::{Deserialize, Serialize};

use crate::icons;
use crate::layout::{Node, column, folded, leaf, row};
use crate::panels::Panel::{self, Batteries, Details, Events, Map};
use crate::panels::analyser::Slot;

/// What tells a view from the others
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Which {
    Ready(&'static str),
    Own(u32),
}

impl Which {
    pub fn is_own(self) -> bool {
        matches!(self, Which::Own(_))
    }

    /// What the display of its map is kept under
    pub fn key(self) -> String {
        match self {
            Which::Ready(name) => name.to_owned(),
            Which::Own(id) => format!("own/{id}"),
        }
    }
}

/// A view of the user's own
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Own {
    /// No other view has it, whatever its kind of flight
    pub id: u32,
    pub name: String,
    pub layout: Node,
}

/// What the user made of the views ready of a kind of flight
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Arranged {
    /// The views ready whose panels were pulled or moved, by name
    ready: BTreeMap<String, Node>,
    /// The user's own, once kept for each kind of flight
    #[serde(skip_serializing)]
    own: Vec<Own>,
}

impl Arranged {
    /// The panels of a view ready, where the user put them
    pub fn layout(&self, ready: &Ready) -> Node {
        let ids = |layout: &Node| {
            let mut ids: Vec<_> = layout.panels().into_iter().map(Panel::id).collect();
            ids.sort_unstable();
            ids
        };
        // Kept by a version where it had other panels, it starts again
        let arranged = self.ready.get(ready.kept_as());
        let arranged = arranged.filter(|layout| ids(layout) == ids(&ready.layout));
        arranged.unwrap_or(&ready.layout).clone()
    }

    pub fn arrange(&mut self, ready: &Ready, layout: Node) {
        if layout == ready.layout {
            self.ready.remove(ready.kept_as());
        } else {
            self.ready.insert(ready.kept_as().to_owned(), layout);
        }
    }
}

pub type Arrangements = BTreeMap<LogKind, Arranged>;

/// Takes the views of the user's own out of the kinds of flight they were kept for
pub fn gather(all: &mut Arrangements) -> Vec<Own> {
    let own = all
        .values_mut()
        .flat_map(|kind| std::mem::take(&mut kind.own));
    own.collect()
}

#[derive(Clone, PartialEq)]
pub struct Ready {
    pub name: &'static str,
    pub icon: &'static str,
    pub layout: Node,
}

impl Ready {
    /// Under what its panels are kept as the user put them. An FPV flight has another first view
    /// without a position than with one: arranging one leaves the other.
    fn kept_as(&self) -> &'static str {
        match self.name == "Flight" && !self.layout.panels().contains(&Map) {
            true => "Flight without a map",
            false => self.name,
        }
    }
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
        LogKind::Fpv => fpv(Map.is_in(flight)),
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
        leaf(Panel::Thrust, 1.6),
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

fn fpv(is_placed: bool) -> Vec<Ready> {
    use Chart::*;
    // Often without a position: what it did in place of where
    let below = row(1.3, [leaf(Panel::States, 1.3), leaf(Events, 1.0)]);
    let did = column(
        2.3,
        [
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
        match is_placed {
            true => main(),
            false => view("Flight", icons::FLIGHT, row(1.0, [did, beside])),
        },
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
        // Its spectra too tell the noise, where the gyro is logged only after the filters
        "Filters" => {
            any(&[Chart::Filtering(Angle::Roll)]) || Panel::Analyser(Slot::Heat).is_in(flight)
        }
        "Motors" => any(&[Chart::Motors, Chart::MotorSpeed]),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Area;

    #[test]
    fn a_view_ready_is_kept_as_arranged_while_it_has_the_same_panels() {
        let view = main();
        let mut arranged = Arranged::default();
        let moved = view.layout.moved(Events, Map, crate::layout::Side::Left);
        arranged.arrange(&view, moved.clone());
        let json = serde_json::to_string(&arranged).unwrap();
        let mut arranged: Arranged = serde_json::from_str(&json).unwrap();
        assert!(arranged.layout(&view) == moved);

        let mut newer = main();
        newer.layout = newer.layout.with(Batteries);
        assert!(arranged.layout(&newer) == newer.layout);

        arranged.arrange(&view, view.layout.clone());
        assert!(arranged == Arranged::default());
    }

    #[test]
    fn the_views_of_ones_own_once_kept_by_kind_are_gathered() {
        let own = |id: u32| {
            let layout = serde_json::to_value(row(1.0, [leaf(Map, 1.0)])).unwrap();
            serde_json::json!({ "own": [{ "id": id, "name": format!("Mine {id}"), "layout": layout }] })
        };
        let kept = serde_json::json!({ "fpv": own(1), "camera_drone": own(0) });
        let mut all: Arrangements = serde_json::from_value(kept).unwrap();
        let ids: Vec<u32> = gather(&mut all).iter().map(|own| own.id).collect();
        assert_eq!(ids, [0, 1]);
        assert!(gather(&mut all).is_empty());
    }

    #[test]
    fn an_fpv_flight_with_a_position_starts_with_its_map() {
        let first = |is_placed| fpv(is_placed).swap_remove(0);
        let (placed, not) = (first(true), first(false));
        assert!(placed.layout == main().layout);
        assert!(!not.layout.panels().contains(&Map));
        // Each keeps its own arrangement
        let mut arranged = Arranged::default();
        let moved = |view: &Ready| {
            let side = crate::layout::Side::Left;
            view.layout.moved(Events, Panel::States, side)
        };
        arranged.arrange(&placed, moved(&placed));
        arranged.arrange(&not, moved(&not));
        assert!(arranged.layout(&placed) == moved(&placed));
        assert!(arranged.layout(&not) == moved(&not));
    }

    #[test]
    fn the_panels_of_every_view_are_found_by_their_ids() {
        for view in [camera(), autopilot(), fpv(true), fpv(false), other()].concat() {
            for panel in view.layout.panels() {
                assert_eq!(Panel::from_id(panel.id()), Some(panel), "{}", view.name);
            }
        }
    }

    #[test]
    fn every_view_of_every_example_has_panels_and_none_twice() {
        // Those of the guides too, which aren't in the app
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/examples");
        let files = std::fs::read_dir(folder).unwrap();
        let files = files.map(|file| file.unwrap().path());
        for file in files.filter(|file| file.extension().is_some_and(|end| end == "refly")) {
            let title = file.display();
            let flight = dronerefly_format::read(&std::fs::read(&file).unwrap()).unwrap();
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
