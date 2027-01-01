//! What the user has a map show.

use dronerefly_flight_display::map_value::MapValue;
use dronerefly_flight_display::track::ColorBy;
use dronerefly_map::{Language, Servers};
use dronerefly_model::{Angle, BatteryChannel, BatteryId, Channel, Direction, EventKind, Stick};
use dronerefly_session::Channels;
use serde::{Deserialize, Serialize};

/// Whose eyes the map is seen from
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Camera {
    #[default]
    Free,
    Follow,
    /// The aircraft's own camera
    Fpv,
    /// The pilot's, on the ground by the takeoff
    Pilot,
}

impl Camera {
    pub const ALL: [Camera; 4] = [Camera::Free, Camera::Follow, Camera::Fpv, Camera::Pilot];

    pub fn name(self) -> &'static str {
        match self {
            Camera::Free => "Free",
            Camera::Follow => "Follow",
            Camera::Fpv => "FPV",
            Camera::Pilot => "Pilot",
        }
    }
}

/// What the user chose of the map
#[derive(Clone, PartialEq)]
pub struct Choices {
    pub camera: Camera,
    pub display: Display,
    /// The theme's
    pub dark: bool,
    /// The same for every flight
    pub look: MapLook,
    /// Where its tiles come from. The heights of the land stay those it was made with
    pub servers: Servers,
    /// The trees of the tiles that have some
    pub trees: bool,
    /// Whom the names of the places are written for
    pub language: Language,
    pub framing: Framing,
}

/// How a host has the flight seen, where it says so
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Framing {
    /// In 3D, in radians down from the horizon
    pub tilt: Option<f32>,
    /// Of the camera that follows the aircraft, in meters
    pub distance: Option<f32>,
    /// What lies over the map, in points from its top, right, bottom and left
    pub padding: [f32; 4],
}

/// How much of the track is drawn
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PathShown {
    #[default]
    Whole,
    Flown,
    Trail,
    None,
}

impl PathShown {
    pub const ALL: [PathShown; 4] = [
        PathShown::Whole,
        PathShown::Flown,
        PathShown::Trail,
        PathShown::None,
    ];

    pub fn name(self) -> &'static str {
        match self {
            PathShown::Whole => "Whole",
            PathShown::Flown => "Flown",
            PathShown::Trail => "Trail",
            PathShown::None => "None",
        }
    }
}

/// The light of the scene
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lighting {
    /// As the sun was at the time of the flight
    #[default]
    Auto,
    /// By day or at night, as the theme
    Theme,
    Dawn,
    Day,
    Dusk,
    Night,
}

impl Lighting {
    pub const ALL: [Lighting; 6] = [
        Lighting::Auto,
        Lighting::Theme,
        Lighting::Dawn,
        Lighting::Day,
        Lighting::Dusk,
        Lighting::Night,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Lighting::Auto => "Auto",
            Lighting::Theme => "Theme",
            Lighting::Dawn => "Dawn",
            Lighting::Day => "Day",
            Lighting::Dusk => "Dusk",
            Lighting::Night => "Night",
        }
    }
}

/// What can be shown with the flight, or left out
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    Camera,
    Photos,
    Snapshots,
    Obstacles,
    Buildings,
    Traffic,
    Status,
    Battery,
    Attitude,
    Gimbal,
    Sticks,
    Legend,
}

impl Layer {
    pub const SCENE: [Layer; 6] = [
        Layer::Camera,
        Layer::Photos,
        Layer::Snapshots,
        Layer::Obstacles,
        Layer::Buildings,
        Layer::Traffic,
    ];
    pub const OVER: [Layer; 6] = [
        Layer::Status,
        Layer::Battery,
        Layer::Attitude,
        Layer::Gimbal,
        Layer::Sticks,
        Layer::Legend,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Layer::Camera => "Camera view",
            Layer::Photos => "Photos",
            Layer::Snapshots => "Snapshots",
            Layer::Obstacles => "Obstacles",
            Layer::Buildings => "Buildings",
            Layer::Traffic => "Air traffic",
            Layer::Status => "Status",
            Layer::Battery => "Battery",
            Layer::Attitude => "Attitude",
            Layer::Gimbal => "Gimbal",
            Layer::Sticks => "Sticks",
            Layer::Legend => "Legend",
        }
    }

    /// Whether the flight has it
    pub fn is_in(self, channels: Channels<'_>) -> bool {
        let event = |kind| {
            let mut events = channels.flight.events().iter();
            events.any(|event| event.kind == kind)
        };
        match self {
            Layer::Camera | Layer::Gimbal => has(channels, Channel::Gimbal(Angle::Pitch)),
            Layer::Photos => event(EventKind::Photo),
            Layer::Snapshots => event(EventKind::Snapshot),
            Layer::Obstacles => [
                Direction::Front,
                Direction::Right,
                Direction::Back,
                Direction::Left,
            ]
            .into_iter()
            .any(|side| has(channels, Channel::Obstacle(side))),
            Layer::Traffic => !channels.flight.traffic().is_empty(),
            Layer::Battery => has(channels, battery(BatteryChannel::ChargeLevel)),
            Layer::Attitude => has(channels, Channel::Attitude(Angle::Roll)),
            Layer::Sticks => has(channels, Channel::Stick(Stick::Roll)),
            Layer::Buildings | Layer::Status | Layer::Legend => true,
        }
    }
}

pub const fn battery(channel: BatteryChannel) -> Channel {
    Channel::Battery(BatteryId::Total, channel)
}

pub fn has(channels: Channels<'_>, channel: Channel) -> bool {
    channels.values(channel).is_some_and(|v| v.has_values())
}

/// Whether the flight has a figure
pub fn has_figure(channels: Channels<'_>, figure: MapValue) -> bool {
    has(channels, figure.channel_of(channels))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    pub three_d: bool,
    pub path: PathShown,
    pub color_by: ColorBy,
    /// A drawn map in place of the imagery
    pub drawn: bool,
    pub lighting: Lighting,
    /// All show but these
    pub hidden: Vec<Layer>,
    /// In their order: the first stay where there is no room for all
    pub figures: Vec<MapValue>,
}

impl Default for Display {
    fn default() -> Display {
        Display {
            three_d: false,
            path: PathShown::default(),
            color_by: ColorBy::default(),
            drawn: false,
            lighting: Lighting::default(),
            hidden: Vec::new(),
            figures: MapValue::defaults(),
        }
    }
}

impl Display {
    /// What the map of a view shows before the user changes it, by what the view is about
    pub fn of(view: &str) -> Display {
        use Layer::*;
        let all = Display::default();
        match view {
            "Flight" => Display {
                three_d: true,
                ..all
            },
            "Path" => Display {
                color_by: ColorBy::Height,
                hidden: vec![Sticks],
                ..all
            },
            "Sensors" => Display {
                color_by: ColorBy::Signal,
                hidden: vec![Attitude, Battery, Gimbal, Sticks, Camera, Photos, Snapshots],
                ..all
            },
            "Data" => Display {
                hidden: vec![Attitude, Battery, Obstacles, Gimbal, Sticks],
                figures: Vec::new(),
                ..all
            },
            _ => all,
        }
    }

    pub fn shows(&self, layer: Layer) -> bool {
        !self.hidden.contains(&layer)
    }
}

/// How every map looks
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapLook {
    /// The Earth is round, seen from afar
    pub globe: bool,
    pub windows: bool,
    pub shadows: bool,
}

impl Default for MapLook {
    fn default() -> MapLook {
        MapLook {
            globe: true,
            windows: true,
            shadows: true,
        }
    }
}
