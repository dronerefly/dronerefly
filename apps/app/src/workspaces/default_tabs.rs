//! The tabs the app has ready, each the panels of one question on the flight

use dronerefly_flight_views::panels::analyser::{self, AnalyserOptions};
use dronerefly_flight_views::panels::{charts, map, Pane, View};
use dronerefly_flight_views::ui::icons::Icon;
use dronerefly_model::{BodyAxis, Channel, LogKind};
use egui_tiles::{Container, Tile, TileId, Tiles, Tree};
use serde::{Deserialize, Serialize};

/// A tab the app has ready. Saved by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultTab {
    Flight,
    /// The whole flight of a log that may have no position: the attitude is in a tab behind the
    /// map, and in its place without one
    FlightByAttitude,
    Trajectory,
    Battery,
    Sensors,
    /// What an autopilot senses: how much it shakes, over time and by frequency, before the rest
    SensorsByVibration,
    Controls,
    /// The controls of an aircraft an autopilot flies: the angles it asks for and those reached
    /// first, the sticks, often still, after them
    ControlsByAttitude,
    Tuning,
    Filters,
    Motors,
    Data,
}

impl DefaultTab {
    /// In the order of the tabs: the whole flight first, then one question each.
    /// Where and how the aircraft flew, how its battery held, what it sensed and received, what
    /// the pilot asked and how it answered, how noisy the aircraft is and how well its flight
    /// controller follows, as Betaflight tunes the filters before the PIDs, and every frame to
    /// look for anything else.
    pub const ALL: [DefaultTab; 12] = [
        DefaultTab::Flight,
        DefaultTab::FlightByAttitude,
        DefaultTab::Trajectory,
        DefaultTab::Battery,
        DefaultTab::Sensors,
        DefaultTab::SensorsByVibration,
        DefaultTab::Controls,
        DefaultTab::ControlsByAttitude,
        DefaultTab::Filters,
        DefaultTab::Tuning,
        DefaultTab::Motors,
        DefaultTab::Data,
    ];

    /// The tabs of the workspace for a kind of log, in their order: what such a log is about
    pub fn of(kind: LogKind) -> &'static [DefaultTab] {
        match kind {
            LogKind::CameraDrone => &[
                DefaultTab::Flight,
                DefaultTab::Trajectory,
                DefaultTab::Battery,
                DefaultTab::Sensors,
                DefaultTab::Controls,
                DefaultTab::Data,
            ],
            // The filters before the PIDs, as Betaflight tunes them
            LogKind::Fpv => &[
                DefaultTab::FlightByAttitude,
                DefaultTab::Controls,
                DefaultTab::Filters,
                DefaultTab::Tuning,
                DefaultTab::Motors,
                DefaultTab::Data,
            ],
            LogKind::Autopilot => &[
                DefaultTab::FlightByAttitude,
                DefaultTab::Trajectory,
                DefaultTab::Battery,
                DefaultTab::SensorsByVibration,
                DefaultTab::ControlsByAttitude,
                DefaultTab::Tuning,
                DefaultTab::Motors,
                DefaultTab::Data,
            ],
            LogKind::Other => &[DefaultTab::Flight, DefaultTab::Trajectory, DefaultTab::Data],
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            DefaultTab::Flight | DefaultTab::FlightByAttitude => "Flight",
            DefaultTab::Trajectory => "Trajectory",
            DefaultTab::Battery => "Battery",
            DefaultTab::Sensors | DefaultTab::SensorsByVibration => "Sensors",
            DefaultTab::Controls | DefaultTab::ControlsByAttitude => "Controls",
            DefaultTab::Tuning => "PID tuning",
            DefaultTab::Filters => "Filters",
            DefaultTab::Motors => "Motors and power",
            DefaultTab::Data => "Data",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            DefaultTab::Flight | DefaultTab::FlightByAttitude => {
                "The whole flight: map, states, events and details"
            }
            DefaultTab::Trajectory => "Height, speed and distance along the path",
            DefaultTab::Battery => "Charge, voltage, current, cells and health",
            DefaultTab::Sensors => "GPS, radio link, obstacles, vibrations, estimator and compass",
            DefaultTab::SensorsByVibration => {
                "Vibrations and their spectrum, estimator, GPS, compass and radio link"
            }
            DefaultTab::Controls => "Sticks, attitude, yaw response and gimbal",
            DefaultTab::ControlsByAttitude => {
                "The angles asked for and reached, the sticks, the yaw response and the gimbal"
            }
            DefaultTab::Tuning => {
                "Step response, setpoint and gyro, PID terms, the motors and the error by setpoint"
            }
            DefaultTab::Filters => {
                "Gyro by throttle before and after the filters, its PSD, the motors and the D term"
            }
            DefaultTab::Motors => "Motors, their speed, the voltage, the current and the throttle",
            DefaultTab::Data => "Every frame in a table, with the map and the events",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            DefaultTab::Flight | DefaultTab::FlightByAttitude => Icon::Flight,
            DefaultTab::Trajectory => Icon::Route,
            DefaultTab::Battery => Icon::Battery,
            DefaultTab::Sensors | DefaultTab::SensorsByVibration => Icon::Navigation,
            DefaultTab::Controls | DefaultTab::ControlsByAttitude => Icon::Sticks,
            DefaultTab::Tuning => Icon::Tuning,
            DefaultTab::Filters => Icon::Filter,
            DefaultTab::Motors => Icon::Fan,
            DefaultTab::Data => Icon::Table,
        }
    }

    /// Its panels. Every panel of the catalog
    /// is in one of them, but the cells of a second pack, which the cells' panel switches to.
    pub fn panels(self) -> Node {
        use charts::Chart::*;
        let chart = |chart| Node::Panel(Pane::Chart(chart));
        let charts = |list: &[charts::Chart]| list.iter().map(|&c| chart(c)).collect();
        match self {
            // The whole flight: the map, large, above the states and the events side by side,
            // both in view; the details down the right side, over the images of the logs that
            // have some. The values at the playhead are
            // over the map; the charts are in the tabs of their subjects.
            DefaultTab::Flight | DefaultTab::FlightByAttitude => Node::row(
                vec![
                    Node::column(
                        vec![
                            match self {
                                DefaultTab::FlightByAttitude => Node::Tabs(vec![
                                    Node::Panel(Pane::Map),
                                    Node::Panel(Pane::Attitude),
                                ]),
                                _ => Node::Panel(Pane::Map),
                            },
                            Node::row(vec![chart(States), Node::Panel(Pane::Events)], &[1.8, 1.0]),
                        ],
                        &[2.5, 1.0],
                    ),
                    Node::column(
                        vec![Node::Panel(Pane::Details), Node::Panel(Pane::Snapshots)],
                        &[2.0, 1.0],
                    ),
                ],
                &[3.0, 1.0],
            ),
            // Where the aircraft went and how: the map, its track colored by height, beside
            // the height, the speed, the distance and, where an autopilot flies it, how far it is
            // from where it is asked to be, one above the other, on one time axis
            DefaultTab::Trajectory => Node::row(
                vec![
                    Node::Panel(Pane::Map),
                    Node::column(charts(&[Height, Speed, DistanceToHome, PositionError]), &[]),
                ],
                &[1.3, 1.0],
            ),
            // The charge and what is left to fly across the top; under them the pack's values
            // down the left, its cells down the right with their deviation; what the battery
            // is and how it held, as figures, down the right side
            DefaultTab::Battery => Node::row(
                vec![
                    Node::column(
                        vec![
                            Node::row(vec![chart(Battery), chart(FlightTime)], &[2.0, 1.0]),
                            Node::row(
                                vec![
                                    Node::column(charts(&[Voltage, Current, Temperature]), &[]),
                                    Node::column(charts(&[Cells(1), CellImbalance]), &[2.0, 1.0]),
                                ],
                                &[],
                            ),
                        ],
                        &[1.0, 2.0],
                    ),
                    Node::Panel(Pane::BatteryDetails),
                ],
                &[3.4, 1.0],
            ),
            // What the aircraft sensed and received: where on the map, its track colored by
            // the radio link; the satellites (the RTK precision in a tab behind them, for the
            // aircraft that have it) and the radio link beside it; the obstacles under them,
            // around the aircraft and over time
            DefaultTab::Sensors => Node::row(
                vec![
                    Node::column(
                        vec![Node::Panel(Pane::Map), Node::Panel(Pane::Proximity)],
                        &[1.6, 1.0],
                    ),
                    Node::column(
                        vec![
                            Node::Tabs(charts(&[Gps, Rtk])),
                            chart(Signal),
                            chart(Obstacles),
                        ],
                        &[],
                    ),
                ],
                &[1.3, 1.0],
            ),
            // How an autopilot's sensors fare, the vibrations first as they trouble the others:
            // large, how much the aircraft shakes over the limits, along each axis, then at which
            // frequencies through the whole flight; beside them its estimator's tests, the
            // GPS, how accurate it is first, the compass and the radio link, the obstacles in a
            // tab
            DefaultTab::SensorsByVibration => Node::row(
                vec![
                    Node::column(
                        vec![
                            chart(VibrationLevel),
                            chart(Vibration),
                            Node::Analyser(Box::new(AnalyserOptions {
                                kind: analyser::Kind::DensityByTime,
                                channels: [(
                                    analyser::Kind::DensityByTime,
                                    Channel::Acceleration(BodyAxis::Up).id(),
                                )]
                                .into(),
                                // An aircraft that shakes much goes past the gyro's scale
                                max_db: 20.0,
                                ..AnalyserOptions::default()
                            })),
                        ],
                        &[1.0, 1.0, 1.5],
                    ),
                    Node::column(
                        vec![
                            chart(EkfTests),
                            Node::Tabs(charts(&[GpsAccuracy, Gps, GpsJamming, Rtk])),
                            chart(Compass),
                            Node::Tabs(charts(&[Signal, Obstacles])),
                        ],
                        &[],
                    ),
                ],
                &[1.5, 1.0],
            ),
            // What the pilot asked and how the aircraft answered: the sticks and the attitude
            // at the playhead down the left side; over time, wide, the sticks, the yaw's
            // answer to its stick, the attitude and the gimbal
            DefaultTab::Controls => Node::row(
                vec![
                    Node::column(
                        vec![Node::Panel(Pane::Sticks), Node::Panel(Pane::Attitude)],
                        &[],
                    ),
                    Node::column(charts(&[Sticks, YawResponse, Attitude, Gimbal]), &[]),
                ],
                &[1.0, 2.8],
            ),
            // What the autopilot asked and how the aircraft answered: over time, large, the angle
            // of each axis over the one asked for; under them the sticks, the yaw's answer to
            // its stick, the attitude and the gimbal, in tabs; the attitude and the sticks at the
            // playhead down the left side
            DefaultTab::ControlsByAttitude => {
                use dronerefly_model::Angle::{Pitch, Roll, Yaw};
                Node::row(
                    vec![
                        Node::column(
                            vec![Node::Panel(Pane::Attitude), Node::Panel(Pane::Sticks)],
                            &[1.6, 1.0],
                        ),
                        Node::column(
                            vec![
                                chart(AttitudeTracking(Roll)),
                                chart(AttitudeTracking(Pitch)),
                                chart(AttitudeTracking(Yaw)),
                                Node::Tabs(charts(&[Sticks, YawResponse, Attitude, Gimbal])),
                            ],
                            &[],
                        ),
                    ],
                    &[1.0, 3.2],
                )
            }
            // How well the flight controller follows, as Betaflight's developers lay it out: the
            // setpoint and the gyro of each axis beside its PID terms, the motors and the
            // throttle under them across the width; the step response, for P and D, and the
            // error by setpoint, for I and the feedforward, down the left side
            DefaultTab::Tuning => {
                use dronerefly_model::Angle::{Pitch, Roll, Yaw};
                Node::row(
                    vec![
                        Node::column(
                            vec![
                                Node::Panel(Pane::StepResponse),
                                Node::analyser(analyser::Kind::ErrorBySetpoint, false),
                            ],
                            &[],
                        ),
                        Node::column(
                            vec![
                                Node::row(
                                    vec![
                                        Node::column(
                                            charts(&[
                                                Tracking(Roll),
                                                Tracking(Pitch),
                                                Tracking(Yaw),
                                            ]),
                                            &[],
                                        ),
                                        Node::column(
                                            charts(&[Pid(Roll), Pid(Pitch), Pid(Yaw)]),
                                            &[],
                                        ),
                                    ],
                                    &[],
                                ),
                                // The autopilot's hold of the height and its throttle beside
                                // the motors, in tabs
                                Node::Tabs(charts(&[
                                    Motors,
                                    MotorSpeed,
                                    Throttle,
                                    HeightTracking,
                                    ClimbTracking,
                                ])),
                            ],
                            &[3.0, 1.0],
                        ),
                    ],
                    &[1.0, 3.2],
                )
            }
            // How noisy it is and how much the filters take away: the gyro by throttle before
            // and after them side by side, large, and its power spectral density before and
            // after them with the filters over it down the left side; the motors and the
            // throttle first, as their lines tell how much noise is left, then the gyro of each
            // axis before and after its filters, and the D term, which takes the rest to them
            DefaultTab::Filters => {
                use dronerefly_model::Angle::{Pitch, Roll, Yaw};
                Node::row(
                    vec![
                        Node::column(
                            vec![
                                Node::analyser(analyser::Kind::FrequencyByThrottle, true),
                                Node::Analyser(Box::new(AnalyserOptions {
                                    kind: analyser::Kind::Density,
                                    // The gyro before its filters over the one after, where
                                    // the log has it
                                    compared: vec![
                                        dronerefly_model::Channel::RateUnfiltered(Roll).id()
                                    ],
                                    overlay: analyser::Overlay::Auto,
                                    ..AnalyserOptions::default()
                                })),
                            ],
                            &[1.5, 1.0],
                        ),
                        Node::column(
                            charts(&[
                                Motors,
                                Filtering(Roll),
                                Filtering(Pitch),
                                Filtering(Yaw),
                                DTerm,
                            ]),
                            &[],
                        ),
                    ],
                    &[1.0, 1.6],
                )
            }
            // What the motors were asked and what the battery gave: the motors, their speed in
            // a tab, over the sticks; the aircraft with what each motor is asked at the
            // playhead, then the voltage, the current and the cells down the right side
            DefaultTab::Motors => Node::row(
                vec![
                    Node::column(
                        vec![
                            Node::Tabs(charts(&[Motors, MotorSpeed, Throttle])),
                            chart(Sticks),
                        ],
                        &[1.6, 1.0],
                    ),
                    Node::column(
                        vec![
                            Node::Panel(Pane::Attitude),
                            chart(Voltage),
                            chart(Current),
                            chart(Cells(1)),
                        ],
                        &[1.6, 1.0, 1.0, 1.0],
                    ),
                ],
                &[1.6, 1.0],
            ),
            // The frames as rows across the whole width, for their columns; where the aircraft
            // is and what happened above them
            DefaultTab::Data => Node::column(
                vec![
                    Node::row(
                        vec![Node::Panel(Pane::Map), Node::Panel(Pane::Events)],
                        &[2.4, 1.0],
                    ),
                    Node::Panel(Pane::Frames),
                ],
                &[1.0, 1.0],
            ),
        }
    }

    /// What its map shows: everything over the whole flight in 3D, its track colored by speed; by
    /// height and without the sticks to follow the path; by the radio link with what the
    /// aircraft senses only; the least in 2D beside the frames
    pub fn map(self) -> map::MapOverlays {
        let all = map::MapOverlays::default();
        match self {
            DefaultTab::Flight | DefaultTab::FlightByAttitude => map::MapOverlays {
                three_d: true,
                ..all
            },
            DefaultTab::Battery
            | DefaultTab::SensorsByVibration
            | DefaultTab::Controls
            | DefaultTab::ControlsByAttitude
            | DefaultTab::Tuning
            | DefaultTab::Filters
            | DefaultTab::Motors => all,
            DefaultTab::Trajectory => map::MapOverlays {
                colors: map::ColorBy::Height,
                sticks: false,
                ..all
            },
            DefaultTab::Sensors => map::MapOverlays {
                colors: map::ColorBy::Signal,
                attitude: false,
                battery: false,
                gimbal: false,
                sticks: false,
                camera: false,
                photos: false,
                snapshots: false,
                ..all
            },
            DefaultTab::Data => map::MapOverlays {
                telemetry: false,
                attitude: false,
                battery: false,
                obstacles: false,
                gimbal: false,
                sticks: false,
                ..all
            },
        }
    }

    /// The tree of tiles, under `id`
    pub fn tree(self, id: egui::Id) -> Tree<View> {
        self.panels().tree(id)
    }
}

/// Panels and how they share their room
#[derive(Clone)]
pub enum Node {
    Panel(Pane),
    /// A spectrum analyser set so from the start
    Analyser(Box<AnalyserOptions>),
    /// Side by side, each taking its share of the width: equal shares without
    Row(Vec<Node>, Vec<f32>),
    /// One above the other, each taking its share of the height
    Column(Vec<Node>, Vec<f32>),
    /// Tabs, the first one open
    Tabs(Vec<Node>),
}

impl Node {
    /// A spectrum analyser of this kind, the maps before the filters and after when
    /// `before_after`, with the filters of their channel alone over them
    fn analyser(kind: analyser::Kind, before_after: bool) -> Node {
        let overlay = match before_after {
            true => analyser::Overlay::Auto,
            false => analyser::Overlay::default(),
        };
        Node::Analyser(Box::new(AnalyserOptions {
            kind,
            before_after,
            overlay,
            ..AnalyserOptions::default()
        }))
    }

    pub fn row(nodes: Vec<Node>, shares: &[f32]) -> Node {
        Node::Row(nodes, shares.to_vec())
    }

    pub fn column(nodes: Vec<Node>, shares: &[f32]) -> Node {
        Node::Column(nodes, shares.to_vec())
    }

    /// Its tree of tiles, under `id`
    pub fn tree(&self, id: egui::Id) -> Tree<View> {
        let mut tiles = Tiles::default();
        let root = self.insert(&mut tiles);
        Tree::new(id, root, tiles)
    }

    /// Its children first, then itself
    fn insert(&self, tiles: &mut Tiles<View>) -> TileId {
        fn children(tiles: &mut Tiles<View>, nodes: &[Node]) -> Vec<TileId> {
            nodes.iter().map(|node| node.insert(tiles)).collect()
        }
        let (tile, children, shares) = match self {
            Node::Panel(pane) => return tiles.insert_pane(View::new(*pane)),
            Node::Analyser(options) => {
                let mut view = View::new(Pane::Analyser);
                view.analyser = Some((**options).clone());
                return tiles.insert_pane(view);
            }
            Node::Tabs(tabs) => {
                let tabs = children(tiles, tabs);
                return tiles.insert_tab_tile(tabs);
            }
            Node::Row(nodes, shares) => {
                let ids = children(tiles, nodes);
                (tiles.insert_horizontal_tile(ids.clone()), ids, shares)
            }
            Node::Column(nodes, shares) => {
                let ids = children(tiles, nodes);
                (tiles.insert_vertical_tile(ids.clone()), ids, shares)
            }
        };
        if let Some(Tile::Container(Container::Linear(linear))) = tiles.get_mut(tile) {
            for (child, share) in children.into_iter().zip(shares) {
                linear.shares.set_share(child, *share);
            }
        }
        tile
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::panel_tree;

    #[test]
    fn a_tab_keeps_its_arrangement_once_drawn() {
        for tab in DefaultTab::ALL {
            let mut tree = tab.tree(egui::Id::unique("tab"));
            let arrangement = |tree: &Tree<View>| panel_tree::arrangement(tree, &|v| v.pane.id());
            let before = arrangement(&tree);
            panel_tree::simplify(&mut tree);
            assert_eq!(arrangement(&tree), before, "{}", tab.title());
        }
    }

    #[test]
    fn a_kind_of_log_has_each_title_once() {
        for kind in LogKind::ALL {
            let titles: Vec<&str> = DefaultTab::of(kind).iter().map(|t| t.title()).collect();
            let mut once = titles.clone();
            once.sort_unstable();
            once.dedup();
            assert_eq!(once.len(), titles.len(), "{kind:?}");
        }
    }
}
