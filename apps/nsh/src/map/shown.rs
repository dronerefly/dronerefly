//! What the user has the maps show: the same for every flight, kept from one start to the next.

use dronerefly_flight_display::map_value::MapValue;
use dronerefly_flight_display::track::ColorBy;
use dronerefly_model::{Angle, BatteryChannel, BatteryId, Channel, Direction, EventKind, Stick};
use serde::{Deserialize, Serialize};

use crate::icons;
use crate::player::Player;
use crate::settings::settings;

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
            Layer::Camera => "Camera",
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

    pub fn icon(self) -> &'static str {
        match self {
            Layer::Camera => icons::CAMERA,
            Layer::Photos => icons::PICTURE,
            Layer::Snapshots => icons::PICTURES,
            Layer::Obstacles => icons::OBSTACLES,
            Layer::Buildings => icons::BUILDING,
            Layer::Traffic => icons::PLANE,
            Layer::Status => icons::STATUS,
            Layer::Battery => icons::BATTERY,
            Layer::Attitude => icons::ATTITUDE,
            Layer::Gimbal => icons::GIMBAL,
            Layer::Sticks => icons::PILOTING,
            Layer::Legend => icons::LEGEND,
        }
    }

    /// Whether the flight has it
    pub fn is_in(self, player: &Player) -> bool {
        let event = |kind| {
            let mut events = player.flight.events().iter();
            events.any(|event| event.kind == kind)
        };
        match self {
            Layer::Camera | Layer::Gimbal => has(player, Channel::Gimbal(Angle::Pitch)),
            Layer::Photos => event(EventKind::Photo),
            Layer::Snapshots => event(EventKind::Snapshot),
            Layer::Obstacles => [
                Direction::Front,
                Direction::Right,
                Direction::Back,
                Direction::Left,
            ]
            .into_iter()
            .any(|side| has(player, Channel::Obstacle(side))),
            Layer::Traffic => !player.flight.traffic().is_empty(),
            Layer::Battery => has(player, battery(BatteryChannel::ChargeLevel)),
            Layer::Attitude => has(player, Channel::Attitude(Angle::Roll)),
            Layer::Sticks => has(player, Channel::Stick(Stick::Roll)),
            Layer::Buildings | Layer::Status | Layer::Legend => true,
        }
    }
}

pub const fn battery(channel: BatteryChannel) -> Channel {
    Channel::Battery(BatteryId::Total, channel)
}

pub fn has(player: &Player, channel: Channel) -> bool {
    player
        .channels()
        .values(channel)
        .is_some_and(|v| v.has_values())
}

/// Whether the flight has a figure
pub fn has_figure(player: &Player, figure: MapValue) -> bool {
    has(player, figure.channel_of(player.channels()))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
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
    pub fn shows(&self, layer: Layer) -> bool {
        !self.hidden.contains(&layer)
    }
}

/// Something of the display, tracked
pub fn shown<T>(read: impl FnOnce(&Display) -> T) -> T {
    settings().display.with(read)
}

/// Changes the display of every map
pub fn show(change: impl FnOnce(&mut Display)) {
    settings().display.update(change);
}

/// Takes an item off a list, or adds it
pub fn toggle<T: PartialEq>(items: &mut Vec<T>, item: T) {
    match items.iter().position(|other| *other == item) {
        Some(at) => {
            items.remove(at);
        }
        None => items.push(item),
    }
}
