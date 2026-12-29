//! The sticks of the remote controller: where each stands, by the mode of its pilot.

use dronerefly_model::{Channel, Flight, Stick};
use serde::{Deserialize, Serialize};

/// Which axes each stick of the remote moves: the pilot's choice, the same for every flight
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StickMode {
    /// Left: yaw and pitch; right: roll and throttle
    Mode1,
    /// Left: yaw and throttle; right: roll and pitch. The most common.
    #[default]
    Mode2,
    /// Left: roll and pitch; right: yaw and throttle
    Mode3,
    /// Left: roll and throttle; right: yaw and pitch
    Mode4,
}

impl StickMode {
    pub const ALL: [StickMode; 4] = [
        StickMode::Mode1,
        StickMode::Mode2,
        StickMode::Mode3,
        StickMode::Mode4,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StickMode::Mode1 => "Mode 1",
            StickMode::Mode2 => "Mode 2",
            StickMode::Mode3 => "Mode 3",
            StickMode::Mode4 => "Mode 4",
        }
    }

    /// The axes of the left stick then of the right one, each horizontal then vertical
    pub fn axes(self) -> [[Stick; 2]; 2] {
        use Stick::*;
        match self {
            StickMode::Mode1 => [[Yaw, Pitch], [Roll, Throttle]],
            StickMode::Mode2 => [[Yaw, Throttle], [Roll, Pitch]],
            StickMode::Mode3 => [[Roll, Pitch], [Yaw, Throttle]],
            StickMode::Mode4 => [[Roll, Throttle], [Yaw, Pitch]],
        }
    }
}

pub fn name(stick: Stick) -> &'static str {
    match stick {
        Stick::Roll => "Roll",
        Stick::Pitch => "Pitch",
        Stick::Throttle => "Throttle",
        Stick::Yaw => "Yaw",
    }
}

/// The left stick then the right one at `t`, each its horizontal then vertical axis, from -1
/// to 1. An axis the log leaves out stays in the middle, and a stick is None while the log has
/// no value for one of its axes, as at the start; None when the log has no sticks.
pub fn axes(flight: &Flight, t: f64, mode: StickMode) -> Option<[Option<[f32; 2]>; 2]> {
    if !has_sticks(flight) {
        return None;
    }
    let value = |stick| {
        let channel = Channel::Stick(stick);
        if !flight.values(channel).is_some_and(|v| v.has_values()) {
            return Some(0.0);
        }
        flight
            .value_at(channel, t)
            .filter(|v| !v.is_nan())
            .map(|v| v.clamp(-1.0, 1.0) as f32)
    };
    Some(mode.axes().map(|[x, y]| Some([value(x)?, value(y)?])))
}

pub fn has_sticks(flight: &Flight) -> bool {
    [Stick::Yaw, Stick::Throttle, Stick::Roll, Stick::Pitch]
        .iter()
        .any(|&s| {
            flight
                .values(Channel::Stick(s))
                .is_some_and(|s| s.has_values())
        })
}

#[cfg(test)]
mod tests {
    use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

    use super::*;

    #[test]
    fn a_stick_has_no_place_until_the_log_has_its_values() {
        let nan = f32::NAN;
        // No yaw in the log: it stays in the middle
        let series = [
            (Stick::Throttle, vec![nan, 0.5, 0.5]),
            (Stick::Roll, vec![nan, nan, -1.0]),
            (Stick::Pitch, vec![0.0, 0.0, 0.0]),
        ]
        .map(|(stick, values)| (Channel::Stick(stick), Values::F32(values)));
        let frames = FrameData {
            t: vec![0.0, 0.1, 0.2],
            series: series.into_iter().collect(),
            ..FrameData::default()
        };
        let flight = Flight::new(FlightData::from_frames(LogMeta::default(), frames));
        let at = |t| axes(&flight, t, StickMode::Mode2).unwrap();
        assert_eq!(at(0.0), [None, None]);
        assert_eq!(at(0.1), [Some([0.0, 0.5]), None]);
        assert_eq!(at(0.2), [Some([0.0, 0.5]), Some([-1.0, 0.0])]);
    }
}
