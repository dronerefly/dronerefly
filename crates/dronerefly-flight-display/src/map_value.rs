//! The values that may be written over the map: a short list of what matters while the flight
//! plays.

use dronerefly_flight_map::ground;
use dronerefly_model::{BatteryChannel, BatteryId, Channel, Derived};
use dronerefly_session::Channels;
use serde::{Deserialize, Serialize};

/// A value over the map
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapValue {
    Height,
    Dist,
    VSpeed,
    HSpeed,
    Vps,
    Agl,
    Altitude,
    Flown,
    Speed,
    Heading,
    Wind,
    Voltage,
}

/// What a value tells beyond its value now, in its hint
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extremes {
    Highest,
    Lowest,
    /// The fastest up and the fastest down
    UpAndDown,
    None,
}

impl MapValue {
    pub const ALL: [MapValue; 12] = [
        MapValue::Height,
        MapValue::Dist,
        MapValue::VSpeed,
        MapValue::HSpeed,
        MapValue::Vps,
        MapValue::Agl,
        MapValue::Altitude,
        MapValue::Flown,
        MapValue::Speed,
        MapValue::Heading,
        MapValue::Wind,
        MapValue::Voltage,
    ];

    /// Those shown at first
    pub fn defaults() -> Vec<MapValue> {
        MapValue::ALL[..6].to_vec()
    }

    /// Its name over its column
    pub fn name(self) -> &'static str {
        match self {
            MapValue::Height => "Height",
            MapValue::Dist => "Dist",
            MapValue::VSpeed => "V speed",
            MapValue::HSpeed => "H speed",
            MapValue::Vps => "VPS",
            MapValue::Agl => "AGL",
            MapValue::Altitude => "Alt",
            MapValue::Flown => "Flown",
            MapValue::Speed => "Speed",
            MapValue::Heading => "Heading",
            MapValue::Wind => "Wind",
            MapValue::Voltage => "Volts",
        }
    }

    /// Its name in full, in its hint and in the menu
    pub fn title(self) -> &'static str {
        match self {
            MapValue::Height => "Height",
            MapValue::Dist => "Distance to home",
            MapValue::VSpeed => "Vertical speed",
            MapValue::HSpeed => "Horizontal speed",
            MapValue::Vps => "Vision height",
            MapValue::Agl => "Height above ground",
            MapValue::Altitude => "Altitude",
            MapValue::Flown => "Distance flown",
            MapValue::Speed => "3D speed",
            MapValue::Heading => "Heading",
            MapValue::Wind => "Wind speed",
            MapValue::Voltage => "Battery voltage",
        }
    }

    /// The channel it shows of a flight: the distance is from the takeoff where the log doesn't
    /// tell the one to home
    pub fn channel_of(self, flight: Channels) -> Channel {
        let takeoff = Channel::Derived(Derived::DistanceToTakeoff);
        match self {
            MapValue::Dist if flight.has(takeoff) => takeoff,
            _ => self.channel(),
        }
    }

    fn channel(self) -> Channel {
        match self {
            MapValue::Height => Channel::HeightAboveTakeoff,
            MapValue::Dist => Channel::DistanceToHome,
            MapValue::VSpeed => Channel::VerticalSpeed,
            MapValue::HSpeed => Channel::HorizontalSpeed,
            MapValue::Vps => Channel::HeightAboveGroundMeasured,
            MapValue::Agl => ground::ABOVE_GROUND,
            MapValue::Altitude => Channel::AltitudeMsl,
            MapValue::Flown => Channel::DistanceTraveled,
            MapValue::Speed => Channel::Derived(Derived::Speed3d),
            MapValue::Heading => Channel::Attitude(dronerefly_model::Angle::Yaw),
            MapValue::Wind => Channel::WindSpeed,
            MapValue::Voltage => Channel::Battery(BatteryId::Total, BatteryChannel::Voltage),
        }
    }

    /// The digits after the point
    pub fn precision(self) -> usize {
        match self {
            MapValue::Dist | MapValue::Flown | MapValue::Heading => 0,
            MapValue::Voltage => 2,
            _ => 1,
        }
    }

    pub fn extremes(self) -> Extremes {
        match self {
            MapValue::VSpeed => Extremes::UpAndDown,
            MapValue::Voltage => Extremes::Lowest,
            MapValue::Vps | MapValue::Heading => Extremes::None,
            _ => Extremes::Highest,
        }
    }

    /// From its id
    pub fn from_id(id: &str) -> Option<MapValue> {
        serde_json::from_value(serde_json::Value::String(id.trim().to_owned())).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_written_and_read_by_its_id() {
        for value in MapValue::ALL {
            let id = serde_json::to_value(value).unwrap();
            assert_eq!(MapValue::from_id(id.as_str().unwrap()), Some(value));
        }
        assert_eq!(MapValue::from_id("v_speed"), Some(MapValue::VSpeed));
        assert_eq!(MapValue::from_id("nope"), None);
    }
}
