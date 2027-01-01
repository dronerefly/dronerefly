//! The colors of what is drawn, by name: a host has its own reds and greens.

use dronerefly_model::alerts::Alert;
use dronerefly_model::{Channel, Flag, StateCategory, StateValue};

/// The colors of the lines of the charts, readable on the panels of both themes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hue {
    Blue,
    Green,
    Pink,
    Amber,
    Purple,
    Orange,
    Teal,
    Gray,
}

impl Hue {
    pub const ALL: [Hue; 8] = [
        Hue::Blue,
        Hue::Green,
        Hue::Pink,
        Hue::Amber,
        Hue::Purple,
        Hue::Orange,
        Hue::Teal,
        Hue::Gray,
    ];

    /// Its red, green and blue, on a dark theme or a light one
    pub fn rgb(self, dark: bool) -> [u8; 3] {
        // Grafana's palettes, proven on dashboards: on the dark its dark theme's main colors, its
        // semi-dark yellow as its series take it; on the light its light theme's, the same shades of
        // each name; and a cyan for the teal, which it has none of, as far from the dark's
        match (self, dark) {
            (Hue::Blue, true) => [0x57, 0x94, 0xf2],
            (Hue::Blue, false) => [0x32, 0x74, 0xd9],
            (Hue::Green, true) => [0x73, 0xbf, 0x69],
            (Hue::Green, false) => [0x56, 0xa6, 0x4b],
            (Hue::Pink, true) => [0xf2, 0x49, 0x5c],
            (Hue::Pink, false) => [0xe0, 0x2f, 0x44],
            (Hue::Amber, true) => [0xf2, 0xcc, 0x0c],
            (Hue::Amber, false) => [0xe0, 0xb4, 0x00],
            (Hue::Purple, true) => [0xb8, 0x77, 0xd9],
            (Hue::Purple, false) => [0xa3, 0x52, 0xcc],
            (Hue::Orange, true) => [0xff, 0x98, 0x30],
            (Hue::Orange, false) => [0xff, 0x78, 0x0a],
            (Hue::Teal, true) => [0x6e, 0xd0, 0xe0],
            (Hue::Teal, false) => [0x44, 0xb4, 0xc8],
            (Hue::Gray, true) => [0x8a, 0x92, 0xa1],
            (Hue::Gray, false) => [0x5f, 0x69, 0x7b],
        }
    }
}

/// The color of a state, by what it tells
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shade {
    /// Flying by hand, the position held
    Normal,
    /// The aircraft flies on its own to take off, to land or to return
    Automatic,
    /// The aircraft flies a mission or helps its pilot
    Assisted,
    Neutral,
    Success,
    Warning,
    Error,
}

impl Shade {
    pub fn of_alert(alert: Alert) -> Shade {
        match alert {
            Alert::Caution => Shade::Warning,
            Alert::Danger => Shade::Error,
        }
    }
}

/// The shade of a state's value, None for a value that isn't drawn (off, standby)
pub fn of_state(channel: Channel, value: &StateValue) -> Option<Shade> {
    use StateCategory as C;
    let on = value.category == C::On;
    match channel {
        Channel::OnGround => Some(if on { Shade::Neutral } else { Shade::Normal }),
        Channel::MotorsOn => on.then_some(Shade::Success),
        // Red as the camera on the map while it records
        Channel::CameraRecording => on.then_some(Shade::Error),
        Channel::ReturnHomeStatus => on.then_some(Shade::Automatic),
        Channel::Flag(
            Flag::CriticalBattery
            | Flag::MotorBlocked
            | Flag::PropellerFellOff
            | Flag::BarometerFailure
            | Flag::AccelerometerOverRange,
        ) => on.then_some(Shade::Error),
        Channel::MotorStartFailure | Channel::MotorFailure => on.then_some(Shade::Error),
        Channel::GnssUnused | Channel::CameraStorageState => on.then_some(Shade::Warning),
        Channel::Flag(_) => on.then_some(Shade::Warning),
        _ => match value.category {
            C::Off => None,
            C::Positioning => Some(Shade::Normal),
            C::Sport | C::Attitude | C::Manual => Some(Shade::Warning),
            C::Automatic => Some(Shade::Assisted),
            C::Takeoff | C::Landing | C::ReturnHome => Some(Shade::Automatic),
            C::On | C::Other => Some(Shade::Neutral),
        },
    }
}
