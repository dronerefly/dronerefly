//! What the timeline draws along the flight, which the user picks: one of its states as a strip, and
//! one of its figures as a graph.

use std::collections::BTreeMap;

use dronerefly_flight_display::states::Lane;
use dronerefly_model::{BatteryChannel, BatteryId, Channel, Derived, Link, LogKind, Stick};
use serde::{Deserialize, Serialize};

use crate::player::Player;

/// Points of the line
const POINTS: usize = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    Height,
    Speed,
    Throttle,
    Distance,
    Battery,
    Current,
    Signal,
    Vibration,
}

/// The one picked for each kind of flight
pub type Profiles = BTreeMap<LogKind, Profile>;

/// The state picked for each kind of flight, by the id of its channel
pub type Strips = BTreeMap<LogKind, String>;

/// The state to draw: the one picked for this kind of flight when this one has it, else its modes,
/// the first of the lanes
pub fn lane<'a>(player: &'a Player, picked: &Strips) -> Option<&'a Lane> {
    let lanes = &player.curves().lanes;
    let wanted = picked.get(&LogKind::of(&player.flight.meta));
    let wanted = wanted.and_then(|id| lanes.iter().find(|lane| lane.channel.id() == *id));
    wanted.or(lanes.first())
}

/// Where a value stands between the bottom and the top
#[derive(Clone, Copy)]
enum Scale {
    /// From the lowest of the flight to the highest
    Seen,
    /// From zero to the highest
    Zero,
    /// The same for each flight
    Fixed(f64, f64),
}

const PERCENT: Scale = Scale::Fixed(0.0, 100.0);

impl Profile {
    pub const ALL: [Profile; 8] = [
        Profile::Height,
        Profile::Speed,
        Profile::Throttle,
        Profile::Distance,
        Profile::Battery,
        Profile::Current,
        Profile::Signal,
        Profile::Vibration,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Profile::Height => "Height",
            Profile::Speed => "Speed",
            Profile::Throttle => "Throttle",
            Profile::Distance => "Distance",
            Profile::Battery => "Battery",
            Profile::Current => "Current",
            Profile::Signal => "Radio link",
            Profile::Vibration => "Vibration",
        }
    }

    /// Until another is picked. Without a GPS, the height of a racing quad tells little.
    fn first(kind: LogKind) -> Profile {
        match kind {
            LogKind::Fpv => Profile::Throttle,
            LogKind::CameraDrone | LogKind::Autopilot | LogKind::Other => Profile::Height,
        }
    }

    /// What it is drawn from, by what the log has: the first of them
    fn sources(self) -> Vec<(Channel, Scale)> {
        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        match self {
            Profile::Height => vec![
                (Channel::HeightAboveTakeoff, Scale::Seen),
                (Channel::AltitudeMsl, Scale::Seen),
            ],
            Profile::Speed => vec![(Channel::HorizontalSpeed, Scale::Zero)],
            // What the pilot asks, else what the autopilot gives
            Profile::Throttle => vec![
                (Channel::Stick(Stick::Throttle), Scale::Fixed(-1.0, 1.0)),
                (Channel::ThrottleOutput, PERCENT),
            ],
            Profile::Distance => vec![
                (Channel::DistanceToHome, Scale::Zero),
                (Channel::Derived(Derived::DistanceToTakeoff), Scale::Zero),
            ],
            Profile::Battery => vec![
                (battery(BatteryChannel::ChargeLevel), PERCENT),
                (battery(BatteryChannel::Voltage), Scale::Seen),
            ],
            Profile::Current => vec![(battery(BatteryChannel::Current), Scale::Zero)],
            Profile::Signal => vec![
                (Channel::Signal(Link::Uplink), PERCENT),
                (Channel::Signal(Link::Overall), PERCENT),
                (Channel::Signal(Link::Downlink), PERCENT),
            ],
            Profile::Vibration => vec![(Channel::VibrationLevel, Scale::Zero)],
        }
    }

    fn source(self, player: &Player) -> Option<(Channel, Scale)> {
        let mut sources = self.sources().into_iter();
        sources.find(|(channel, _)| player.curves().has(*channel))
    }

    /// Those this flight has
    pub fn of(player: &Player) -> Vec<Profile> {
        let all = Profile::ALL.into_iter();
        all.filter(|profile| profile.source(player).is_some())
            .collect()
    }

    /// The one to draw: the one picked for this kind of flight, else the first this flight has
    pub fn shown(player: &Player, picked: &Profiles) -> Option<Profile> {
        let kind = LogKind::of(&player.flight.meta);
        let has = Profile::of(player);
        let wanted = [picked.get(&kind).copied(), Some(Profile::first(kind))];
        let mut wanted = wanted.into_iter().flatten();
        let wanted = wanted.find(|profile| has.contains(profile));
        wanted.or(has.first().copied())
    }

    /// Along the flight, from 0 at the bottom to 1 at the top
    pub fn points(self, player: &Player) -> Vec<[f64; 2]> {
        let Some((channel, scale)) = self.source(player) else {
            return Vec::new();
        };
        let runs = player
            .curves()
            .runs(channel, 0.0, player.flight.end(), POINTS);
        let mut points: Vec<[f64; 2]> = runs.flatten().collect();
        scale.apply(&mut points);
        points
    }
}

impl Scale {
    fn apply(self, points: &mut [[f64; 2]]) {
        let values = points.iter().map(|point| point[1]);
        let high = values.clone().fold(f64::NEG_INFINITY, f64::max);
        let (low, high) = match self {
            Scale::Seen => (values.fold(f64::INFINITY, f64::min), high),
            Scale::Zero => (0.0, high),
            Scale::Fixed(low, high) => (low, high),
        };
        // What hardly changes stays flat
        let span = (high - low).max(1.0);
        for point in points {
            point[1] = ((point[1] - low) / span).clamp(0.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_stands_where_its_scale_puts_it() {
        let scaled = |scale: Scale, values: [f64; 3]| {
            let mut points = values.map(|value| [0.0, value]);
            scale.apply(&mut points);
            points.map(|point| point[1])
        };
        assert_eq!(scaled(Scale::Seen, [100.0, 150.0, 200.0]), [0.0, 0.5, 1.0]);
        assert_eq!(scaled(Scale::Zero, [100.0, 150.0, 200.0]), [0.5, 0.75, 1.0]);
        assert_eq!(scaled(PERCENT, [25.0, 50.0, 104.0]), [0.25, 0.5, 1.0]);
        assert_eq!(
            scaled(Scale::Seen, [3.0, 3.0, 3.1]),
            [0.0, 0.0, 0.10000000000000009]
        );
    }
}
