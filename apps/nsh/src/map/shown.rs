//! What the user has the map of each view show: the same for every flight, kept from one start to
//! the next.

use dronerefly_flight_display::map_value::MapValue;
use dronerefly_flight_display::track::ColorBy;
use dronerefly_model::{Angle, BatteryChannel, BatteryId, Channel, Direction, EventKind, Stick};
use nsh_core::prelude::*;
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

/// What starts the key of a view of the user's own, which lasts as long as the app
pub const OWN: &str = "own/";

/// What the map of the view shown has, apart from those of the other views
#[derive(Clone, Copy)]
pub struct Displayed {
    /// The key of the view
    pub view: Signal<String>,
}

impl Displayed {
    /// Something of it, tracked
    pub fn shown<T>(self, read: impl FnOnce(&Display) -> T) -> T {
        self.view.with(|view| {
            settings()
                .displays
                .with(|displays| match displays.get(view) {
                    Some(display) => read(display),
                    None => read(&Display::of(view)),
                })
        })
    }

    pub fn show(self, change: impl FnOnce(&mut Display)) {
        let view = self.view.get_untracked();
        settings().displays.update(|displays| {
            let new = || Display::of(&view);
            change(displays.entry(view.clone()).or_insert_with(new));
        });
    }

    /// Has a view start with what another shows
    pub fn copy(from: &str, to: &str) {
        settings().displays.update(|displays| {
            if let Some(display) = displays.get(from).cloned() {
                displays.insert(to.to_owned(), display);
            } else {
                displays.insert(to.to_owned(), Display::of(from));
            }
        });
    }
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
