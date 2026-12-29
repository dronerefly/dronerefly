//! The views ready for a flight, each a question about it: its panels, side by side.

use dronerefly_flight_display::Chart;
use dronerefly_model::{Angle, Flight};

use crate::icons;
use crate::layout::{Node, column, folded, leaf, row};
use crate::panels::Panel::{self, Batteries, Details, Events, Map};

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

/// The views the flight has enough for
pub fn ready(flight: &Flight) -> Vec<Ready> {
    use Chart::*;
    const AXES: [Angle; 3] = [Angle::Roll, Angle::Pitch, Angle::Yaw];
    let has_map = Map.is_in(flight);
    let below = || row(1.0, [leaf(Panel::States, 1.3), leaf(Events, 1.0)]);
    // Without a position, as the logs of an FPV aircraft: what it did in place of where
    let main = match has_map {
        true => column(2.3, [leaf(Map, 2.2), below()]),
        false => column(
            2.3,
            [
                chart(Tracking(Angle::Roll)),
                chart(Motors),
                chart(Height),
                below(),
            ],
        ),
    };
    let mut sensors = charts([Vibration, VibrationLevel, EkfTests, GpsAccuracy, Gps]);
    sensors.push(fold(GpsJamming));
    sensors.push(fold(Rtk));
    sensors.extend(charts([Compass, Signal, Obstacles]));
    let mut tracked = charts(AXES.map(AttitudeTracking));
    tracked.extend(charts([Sticks, YawResponse, Attitude, Gimbal]));
    let filters = [Motors]
        .into_iter()
        .chain(AXES.map(Filtering))
        .chain([DTerm]);
    let view = |name, icon, layout| Ready { name, icon, layout };
    let mut views = vec![
        view(
            "Flight",
            icons::FLIGHT,
            row(1.0, [main, leaf(Details, 1.0)]),
        ),
        view(
            "Path",
            icons::PATH,
            row(
                1.0,
                [
                    leaf(Map, 1.3),
                    column(1.0, charts([Height, Speed, DistanceToHome, PositionError])),
                ],
            ),
        ),
        view(
            "Battery",
            icons::BATTERY,
            row(
                1.0,
                [
                    column(
                        3.0,
                        [
                            row(1.0, [leaf(Panel::Chart(Battery), 2.0), chart(FlightTime)]),
                            row(
                                2.0,
                                [
                                    column(1.0, charts([Voltage, Current, Temperature])),
                                    column(
                                        1.0,
                                        [leaf(Panel::Chart(Cells(1)), 2.0), chart(CellImbalance)],
                                    ),
                                ],
                            ),
                        ],
                    ),
                    leaf(Batteries, 1.1),
                ],
            ),
        ),
        view(
            "Sensors",
            icons::SENSORS,
            row(1.0, [leaf(Map, 1.3), column(1.0, sensors)]),
        ),
        view("Piloting", icons::PILOTING, column(1.0, tracked)),
        view(
            "PIDs",
            icons::TUNING,
            column(
                1.0,
                [
                    row(
                        3.0,
                        [
                            column(1.0, charts(AXES.map(Tracking))),
                            column(1.0, charts(AXES.map(Pid))),
                        ],
                    ),
                    chart(Motors),
                ],
            ),
        ),
        view("Filters", icons::PATH, column(1.0, charts(filters))),
        view(
            "Motors",
            icons::MOTORS,
            column(1.0, charts([Motors, MotorSpeed, Throttle, Sticks])),
        ),
    ];
    views.retain(|view| about(view.name, flight));
    views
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
        for entry in crate::flights::all() {
            let views = ready(&entry.flight);
            assert!(views.len() >= 3, "{}", entry.title);
            for view in views {
                let area = Area {
                    w: 1000.0,
                    h: 800.0,
                    ..Area::default()
                };
                let has = |panel: Panel| panel.is_in(&entry.flight);
                let (places, _) = view.layout.places(area, &has);
                assert!(!places.is_empty(), "{}: {}", entry.title, view.name);
                let mut ids: Vec<_> = places.iter().map(|p| p.panel.id()).collect();
                ids.sort_unstable();
                ids.dedup();
                assert_eq!(ids.len(), places.len(), "{}", view.name);
            }
        }
    }
}
