//! The layouts the app has ready, each the panels of one question on the flight

use dronerefly_model::{FlightLog, Profile};
use dronerefly_viewer::panels::analyser::{self, AnalyserOptions};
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
    Filters,
    Motors,
    Data,
}

impl Template {
    /// In the order of the default layouts: the whole flight first, then one question each.
    /// Where and how the aircraft flew, how its battery held, what it sensed and received, what
    /// the pilot asked and how it answered, how noisy the aircraft is and how well its flight
    /// controller follows, as Betaflight tunes the filters before the PIDs, and every frame to
    /// look for anything else.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub const ALL: [Template; 9] = [
        Template::Flight,
        Template::Trajectory,
        Template::Battery,
        Template::Sensors,
        Template::Controls,
        Template::Filters,
        Template::Tuning,
        Template::Motors,
        Template::Data,
    ];

    /// The templates of a profile, in the order of its tabs: what each kind of log is about
    pub fn of(profile: Profile) -> &'static [Template] {
        match profile {
            Profile::CameraDrone => &[
                Template::Flight,
                Template::Trajectory,
                Template::Battery,
                Template::Sensors,
                Template::Controls,
                Template::Data,
            ],
            // The filters before the PIDs, as Betaflight tunes them
            Profile::Fpv => &[
                Template::Flight,
                Template::Controls,
                Template::Filters,
                Template::Tuning,
                Template::Motors,
                Template::Data,
            ],
            Profile::Autopilot => &[
                Template::Flight,
                Template::Trajectory,
                Template::Battery,
                Template::Sensors,
                Template::Controls,
                Template::Tuning,
                Template::Motors,
                Template::Data,
            ],
            Profile::Other => &[Template::Flight, Template::Trajectory, Template::Data],
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Template::Flight => "Flight",
            Template::Trajectory => "Trajectory",
            Template::Battery => "Battery",
            Template::Sensors => "Sensors",
            Template::Controls => "Controls",
            Template::Tuning => "PID tuning",
            Template::Filters => "Filters",
            Template::Motors => "Motors and power",
            Template::Data => "Data",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Template::Flight => "The whole flight: map, states, events and details",
            Template::Trajectory => "Height, speed and distance along the path",
            Template::Battery => "Charge, voltage, current, cells and health",
            Template::Sensors => "GPS, radio link, obstacles, vibrations, estimator and compass",
            Template::Controls => "Sticks, attitude, yaw response and gimbal",
            Template::Tuning => {
                "Step response, setpoint and gyro, PID terms, the motors and the error by setpoint"
            }
            Template::Filters => {
                "Gyro by throttle before and after the filters, its PSD, the motors and the D term"
            }
            Template::Motors => "Motors, their speed, the voltage, the current and the throttle",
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
            Template::Tuning => Icon::Tuning,
            Template::Filters => Icon::Filter,
            Template::Motors => Icon::Fan,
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
            // around the aircraft and over time. An autopilot's vibrations, its estimator's
            // tests and its compass in a column of their own, which the others leave out.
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
                    Node::column(charts(&[Vibration, EkfTests, Compass]), &[]),
                ],
                &[1.3, 1.0, 1.0],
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
            // How well the flight controller follows, as Betaflight's developers lay it out: the
            // setpoint and the gyro of each axis beside its PID terms, the motors and the
            // throttle under them across the width; the step response, for P and D, and the
            // error by setpoint, for I and the feedforward, down the left side
            Template::Tuning => {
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
            Template::Filters => {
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
            Template::Motors => Node::row(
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

    /// What its map shows: everything over the whole flight in 3D, its track colored by speed; by
    /// height and without the sticks to follow the path; by the radio link with what the
    /// aircraft senses only; the least in 2D beside the frames
    pub fn map(self) -> map::MapOverlays {
        let all = map::MapOverlays::default();
        match self {
            Template::Flight => map::MapOverlays {
                three_d: true,
                ..all
            },
            Template::Battery
            | Template::Controls
            | Template::Tuning
            | Template::Filters
            | Template::Motors => all,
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

    /// Its panels for a flight: those it has something for. A map without positions gives its
    /// room to the attitude, where the template hasn't it already. With nothing left, all of
    /// them, each saying what the flight lacks.
    pub fn panels_for(self, flight: Option<&FlightLog>) -> Node {
        let whole = self.panels();
        let Some(flight) = flight else {
            return whole;
        };
        let mut panes = Vec::new();
        whole.panes(&mut panes);
        let attitude = !panes.contains(&Pane::Attitude) && Pane::Attitude.has_data(Some(flight));
        whole.clone().kept(flight, attitude).unwrap_or(whole)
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

    /// What it has and how they are put together, as [`docking::structure`] tells a tree
    ///
    /// [`docking::structure`]: crate::docking::structure
    pub fn structure(&self) -> String {
        let children = |nodes: &[Node]| {
            let parts: Vec<String> = nodes.iter().map(Node::structure).collect();
            parts.join(",")
        };
        match self {
            Node::Panel(pane) => pane.id(),
            Node::Analyser(_) => Pane::Analyser.id(),
            Node::Tabs(nodes) if nodes.len() == 1 => nodes[0].structure(),
            Node::Tabs(nodes) => format!("tabs({})", children(nodes)),
            Node::Row(nodes, _) => format!("row({})", children(nodes)),
            Node::Column(nodes, _) => format!("column({})", children(nodes)),
        }
    }

    /// The panels `flight` has something for, the map turned into the attitude if `attitude`;
    /// a group left with one goes, one left with none too
    fn kept(self, flight: &FlightLog, attitude: bool) -> Option<Node> {
        match self {
            Node::Panel(pane) if pane.has_data(Some(flight)) => Some(Node::Panel(pane)),
            Node::Panel(Pane::Map) if attitude => Some(Node::Panel(Pane::Attitude)),
            Node::Panel(_) => None,
            Node::Analyser(options) => Pane::Analyser
                .has_data(Some(flight))
                .then_some(Node::Analyser(options)),
            Node::Tabs(nodes) => {
                let mut kept: Vec<Node> = (nodes.into_iter())
                    .filter_map(|node| node.kept(flight, attitude))
                    .collect();
                match kept.len() {
                    0 => None,
                    1 => kept.pop(),
                    _ => Some(Node::Tabs(kept)),
                }
            }
            Node::Row(nodes, shares) => Node::kept_linear(nodes, &shares, flight, attitude, true),
            Node::Column(nodes, shares) => {
                Node::kept_linear(nodes, &shares, flight, attitude, false)
            }
        }
    }

    /// The children of a row, or a column, kept; one left in the same direction gives its
    /// children to it, as the tiles would join them
    fn kept_linear(
        nodes: Vec<Node>,
        shares: &[f32],
        flight: &FlightLog,
        attitude: bool,
        row: bool,
    ) -> Option<Node> {
        let share = |shares: &[f32], i: usize| shares.get(i).copied().unwrap_or(1.0);
        let mut kept = Vec::new();
        let mut kept_shares = Vec::new();
        for (i, node) in nodes.into_iter().enumerate() {
            let Some(node) = node.kept(flight, attitude) else {
                continue;
            };
            match (row, node) {
                (true, Node::Row(children, inner)) | (false, Node::Column(children, inner)) => {
                    let total: f32 = (0..children.len()).map(|j| share(&inner, j)).sum();
                    for (j, child) in children.into_iter().enumerate() {
                        kept_shares.push(share(shares, i) * share(&inner, j) / total);
                        kept.push(child);
                    }
                }
                (_, node) => {
                    kept_shares.push(share(shares, i));
                    kept.push(node);
                }
            }
        }
        match kept.len() {
            0 => None,
            1 => kept.pop(),
            _ if row => Some(Node::Row(kept, kept_shares)),
            _ => Some(Node::Column(kept, kept_shares)),
        }
    }

    /// Its panels, in order
    fn panes(&self, into: &mut Vec<Pane>) {
        match self {
            Node::Panel(pane) => into.push(*pane),
            Node::Analyser(_) => into.push(Pane::Analyser),
            Node::Row(nodes, _) | Node::Column(nodes, _) | Node::Tabs(nodes) => {
                nodes.iter().for_each(|node| node.panes(into));
            }
        }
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
    use std::collections::BTreeMap;

    use dronerefly_model::{Angle, Channel, FlightData, Frames, LogMeta, Series};

    use super::*;
    use crate::docking;

    /// A flight of two frames with these channels
    fn flight(channels: &[Channel]) -> FlightLog {
        let series: BTreeMap<Channel, Series> = (channels.iter())
            .map(|&channel| (channel, Series::F64(vec![1.0, 2.0])))
            .collect();
        let frames = Frames {
            t: vec![0.0, 1.0],
            series,
            ..Frames::default()
        };
        FlightLog::new(FlightData::from_frames(LogMeta::default(), frames))
    }

    #[test]
    fn a_template_is_drawn_as_its_panels_say() {
        let options = egui_tiles::SimplificationOptions {
            all_panes_must_have_tabs: true,
            ..Default::default()
        };
        for template in Template::ALL {
            let node = template.panels();
            let mut tree = node.tree(egui::Id::unique("template"));
            tree.simplify(&options);
            assert_eq!(
                docking::structure(&tree),
                node.structure(),
                "{}",
                template.title()
            );
        }
    }

    #[test]
    fn a_flight_without_positions_has_the_attitude_in_place_of_the_map() {
        let attitude = [Angle::Roll, Angle::Pitch, Angle::Yaw].map(Channel::Attitude);
        let fpv = flight(&attitude);
        let node = Template::Flight.panels_for(Some(&fpv));
        let mut panes = Vec::new();
        node.panes(&mut panes);
        assert!(panes.contains(&Pane::Attitude) && !panes.contains(&Pane::Map));
        // With positions, the map
        let gps = flight(&[&attitude[..], &[Channel::Latitude, Channel::Longitude]].concat());
        let mut panes = Vec::new();
        Template::Flight.panels_for(Some(&gps)).panes(&mut panes);
        assert!(panes.contains(&Pane::Map) && !panes.contains(&Pane::Attitude));
    }

    #[test]
    fn the_panels_a_flight_has_nothing_for_leave_with_their_groups() {
        // Positions and satellites, no radio link, no obstacles
        let channels = [Channel::Latitude, Channel::Longitude, Channel::Satellites];
        let node = Template::Sensors.panels_for(Some(&flight(&channels)));
        let mut panes = Vec::new();
        node.panes(&mut panes);
        assert_eq!(
            panes,
            [Pane::Map, Pane::Chart(charts::Chart::Gps)],
            "{}",
            node.structure()
        );
        // Without a flight, all of them
        let mut all = Vec::new();
        Template::Sensors.panels_for(None).panes(&mut all);
        assert!(all.len() > panes.len());
        // A drawn tree joins a row left in a row: the node does too
        let options = egui_tiles::SimplificationOptions {
            all_panes_must_have_tabs: true,
            ..Default::default()
        };
        let mut tree = node.tree(egui::Id::unique("template"));
        tree.simplify(&options);
        assert_eq!(docking::structure(&tree), node.structure());
    }
}
