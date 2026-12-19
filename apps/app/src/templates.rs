//! The layouts the app has ready, each the panels of one question on the flight

use dronerefly_viewer::panels::{charts, map, Pane, View};
use dronerefly_viewer::ui::icons::Icon;
use egui_tiles::{Container, Tile, TileId, Tiles, Tree};
use serde::{Deserialize, Serialize};

/// A layout the app has ready
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Template {
    Flight,
    Trajectory,
    Battery,
    Sensors,
    Controls,
    Tuning,
    Data,
}

impl Template {
    /// In the order of the default layouts: the whole flight first, then one question each.
    /// Where and how the aircraft flew, how its battery held, what it sensed and received, what
    /// the pilot asked and how it answered, how well the flight controller follows and how
    /// noisy it is, and every frame to look for anything else.
    pub const ALL: [Template; 7] = [
        Template::Flight,
        Template::Trajectory,
        Template::Battery,
        Template::Sensors,
        Template::Controls,
        Template::Tuning,
        Template::Data,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Template::Flight => "Flight",
            Template::Trajectory => "Trajectory",
            Template::Battery => "Battery",
            Template::Sensors => "Sensors",
            Template::Controls => "Controls",
            Template::Tuning => "PID tuning",
            Template::Data => "Data",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Template::Flight => "The whole flight: map, states, events and details",
            Template::Trajectory => "Height, speed and distance along the path",
            Template::Battery => "Charge, voltage, current, cells and health",
            Template::Sensors => "GPS, radio link and obstacles",
            Template::Controls => "Sticks, attitude, yaw response and gimbal",
            Template::Tuning => "Setpoint and gyro, PID terms, motors, noise and step response",
            Template::Data => "Every frame in a table, with the map and the events",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Template::Flight => Icon::Flight,
            Template::Trajectory => Icon::Route,
            Template::Battery => Icon::Battery,
            Template::Sensors => Icon::Navigation,
            Template::Controls => Icon::Sticks,
            Template::Tuning => Icon::Step,
            Template::Data => Icon::Table,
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
            // both in view; the details down the right side. The values at the playhead are
            // over the map; the charts are in the layouts of their subjects.
            Template::Flight => Node::row(
                vec![
                    Node::column(
                        vec![
                            Node::Panel(Pane::Map),
                            Node::row(vec![chart(States), Node::Panel(Pane::Events)], &[1.8, 1.0]),
                        ],
                        &[2.5, 1.0],
                    ),
                    Node::Panel(Pane::Details),
                ],
                &[3.0, 1.0],
            ),
            // Where the aircraft went and how: the map, its track colored by height, beside
            // the height, the speed and the distance one above the other, on one time axis
            Template::Trajectory => Node::row(
                vec![
                    Node::Panel(Pane::Map),
                    Node::column(charts(&[Height, Speed, DistanceToHome]), &[]),
                ],
                &[1.3, 1.0],
            ),
            // The charge and what is left to fly across the top; under them the pack's values
            // down the left, its cells down the right with their deviation; what the battery
            // is and how it held, as figures, down the right side
            Template::Battery => Node::row(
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
            Template::Sensors => Node::row(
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
            // What the pilot asked and how the aircraft answered: the sticks and the attitude
            // at the playhead down the left side; over time, wide, the sticks, the yaw's
            // answer to its stick, the attitude and the gimbal
            Template::Controls => Node::row(
                vec![
                    Node::column(
                        vec![Node::Panel(Pane::Sticks), Node::Panel(Pane::Attitude)],
                        &[],
                    ),
                    Node::column(charts(&[Sticks, YawResponse, Attitude, Gimbal]), &[]),
                ],
                &[1.0, 2.8],
            ),
            // How well the flight controller follows and how noisy it is: the sticks, the step
            // response and the spectrum down the left side; over time, the setpoint and the gyro
            // of each axis beside its PID terms, the motors under them, their speed in a tab;
            // the noise by throttle under the PID terms
            Template::Tuning => {
                use dronerefly_model::Angle::{Pitch, Roll, Yaw};
                Node::row(
                    vec![
                        Node::column(
                            vec![
                                Node::Panel(Pane::Sticks),
                                Node::Panel(Pane::StepResponse),
                                Node::Panel(Pane::Spectrum),
                            ],
                            &[],
                        ),
                        Node::column(
                            vec![
                                chart(Tracking(Roll)),
                                chart(Tracking(Pitch)),
                                chart(Tracking(Yaw)),
                                Node::Tabs(charts(&[Motors, MotorSpeed])),
                            ],
                            &[],
                        ),
                        Node::column(
                            vec![
                                chart(Pid(Roll)),
                                chart(Pid(Pitch)),
                                chart(Pid(Yaw)),
                                Node::Panel(Pane::ThrottleNoise),
                            ],
                            &[],
                        ),
                    ],
                    &[1.0, 1.6, 1.6],
                )
            }
            // The frames as rows across the whole width, for their columns; where the aircraft
            // is and what happened above them
            Template::Data => Node::column(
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

    /// What its map shows: everything over the whole flight, its track colored by speed; by
    /// height and without the sticks to follow the path; by the radio link with what the
    /// aircraft senses only; the least in 2D beside the frames
    pub fn map(self) -> map::MapOverlays {
        let all = map::MapOverlays::default();
        match self {
            Template::Flight | Template::Battery | Template::Controls | Template::Tuning => all,
            Template::Trajectory => map::MapOverlays {
                colors: map::ColorBy::Height,
                sticks: false,
                ..all
            },
            Template::Sensors => map::MapOverlays {
                colors: map::ColorBy::Signal,
                attitude: false,
                battery: false,
                gimbal: false,
                sticks: false,
                camera: false,
                photos: false,
                ..all
            },
            Template::Data => map::MapOverlays {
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
pub enum Node {
    Panel(Pane),
    /// Side by side, each taking its share of the width: equal shares without
    Row(Vec<Node>, Vec<f32>),
    /// One above the other, each taking its share of the height
    Column(Vec<Node>, Vec<f32>),
    /// Tabs, the first one open
    Tabs(Vec<Node>),
}

impl Node {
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
