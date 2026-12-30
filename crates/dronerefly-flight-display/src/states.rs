//! The states of a flight as lanes, one per state, their values as spans, and its flight modes.

use dronerefly_model::{Channel, Flag, Flight, StateCategory};

use crate::hue::{of_state, Shade};

/// The states shown, in this order, then the flags that were on at least once
const CHANNELS: [Channel; 13] = [
    Channel::FlightMode,
    Channel::ReturnHomeStatus,
    Channel::OnGround,
    Channel::MotorsOn,
    Channel::RemoteModeSwitch,
    Channel::GimbalMode,
    Channel::CameraRecording,
    Channel::PositionSource,
    Channel::RtkSolution,
    Channel::GnssUnused,
    Channel::MotorStartFailure,
    Channel::MotorFailure,
    Channel::CameraStorageState,
];

#[derive(Clone)]
pub struct Lane {
    pub channel: Channel,
    pub name: &'static str,
    pub spans: Vec<Span>,
}

#[derive(Clone)]
pub struct Span {
    pub from: f64,
    pub to: f64,
    pub label: String,
    pub shade: Shade,
}

/// The lanes of a flight: the states that have at least one value drawn
pub fn lanes(flight: &Flight) -> Vec<Lane> {
    let flags = flight
        .channels()
        .filter(|channel| matches!(channel, Channel::Flag(_)));
    CHANNELS
        .into_iter()
        .chain(flags)
        .filter_map(|channel| {
            let states = flight.states(channel)?;
            let spans: Vec<Span> = states
                .runs(flight.end())
                .filter_map(|(from, to, value)| {
                    let shade = of_state(channel, value)?;
                    Some(Span {
                        from,
                        to,
                        label: value.label.clone(),
                        shade,
                    })
                })
                .collect();
            (!spans.is_empty()).then(|| Lane {
                channel,
                name: name(channel),
                spans,
            })
        })
        .collect()
}

/// A flight mode behind the lines of a chart
#[derive(Clone)]
pub struct Mode {
    pub from: f64,
    pub to: f64,
    pub label: String,
    /// None for the modes that hold the position, the usual way to fly by hand, so that the
    /// others stand out
    pub shade: Option<Shade>,
}

/// The modes of a flight, to tell behind its charts: none when it has only one
pub fn modes(flight: &Flight) -> Vec<Mode> {
    let channel = Channel::FlightMode;
    let Some(states) = flight.states(channel).filter(|states| states.varies()) else {
        return Vec::new();
    };
    states
        .runs(flight.end())
        .map(|(from, to, value)| Mode {
            from,
            to,
            label: value.label.clone(),
            shade: of_state(channel, value)
                .filter(|_| value.category != StateCategory::Positioning),
        })
        .collect()
}

/// The mode at a time
pub fn mode_at(modes: &[Mode], t: f64) -> Option<&Mode> {
    modes.iter().rev().find(|mode| mode.from <= t)
}

/// The name of a lane, above its bar
fn name(channel: Channel) -> &'static str {
    match channel {
        Channel::FlightMode => "Flight mode",
        Channel::ReturnHomeStatus => "Return home",
        Channel::OnGround => "Flight",
        Channel::MotorsOn => "Motors",
        Channel::RemoteModeSwitch => "Mode switch",
        Channel::GimbalMode => "Gimbal",
        Channel::CameraRecording => "Camera",
        Channel::PositionSource => "Position",
        Channel::RtkSolution => "RTK",
        Channel::GnssUnused => "GPS not used",
        Channel::MotorStartFailure => "Motor start",
        Channel::MotorFailure => "Motor failure",
        Channel::CameraStorageState => "SD card",
        Channel::Flag(flag) => match flag {
            Flag::CompassError => "Compass error",
            Flag::Vibrating => "Vibrating",
            Flag::OutOfLimit => "Out of limit",
            Flag::MotorBlocked => "Motor blocked",
            Flag::InsufficientThrust => "Insufficient thrust",
            Flag::LowBattery => "Low battery",
            Flag::CriticalBattery => "Critical battery",
            Flag::AvoidingObstacle => "Avoid. obstacle",
            Flag::ObstacleBraking => "Braking",
            Flag::NearDistanceLimit => "Near dist. limit",
            Flag::NearHeightLimit => "Near height limit",
            Flag::AtDistanceLimit => "At dist. limit",
            Flag::AscentLimited => "Ascent limited",
            Flag::LandingConfirmation => "Confirm landing",
            Flag::AccelerometerOverRange => "Accel. over range",
            Flag::BarometerFailure => "Barometer failure",
            Flag::PropellerFellOff => "Propeller off",
            Flag::GimbalStuck => "Gimbal stuck",
        },
        _ => "",
    }
}

/// The span under a time in a lane
pub fn span_at(lane: &Lane, t: f64) -> Option<&Span> {
    lane.spans.iter().find(|s| (s.from..s.to).contains(&t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modes_are_told_behind_the_charts_when_there_are_several() {
        use dronerefly_model::{FlightData, StateValue, States};
        let flight = |modes: [(&str, StateCategory); 3]| {
            let mut data = FlightData::default();
            let values = modes.map(|(label, category)| StateValue::new(label, category));
            data.push_state(
                Channel::FlightMode,
                States::from_frames(&[0.0, 10.0, 20.0], values),
            );
            Flight::new(data)
        };
        let position = ("Position", StateCategory::Positioning);
        let several = modes(&flight([
            position,
            ("Mission", StateCategory::Automatic),
            ("Return", StateCategory::ReturnHome),
        ]));
        let told: Vec<_> = several
            .iter()
            .map(|mode| (mode.from, mode.label.as_str(), mode.shade.is_some()))
            .collect();
        // Flying by hand with the position held has no color
        assert_eq!(
            told,
            [
                (0.0, "Position", false),
                (10.0, "Mission", true),
                (20.0, "Return", true)
            ]
        );
        let at = |t| mode_at(&several, t).map(|mode| mode.label.as_str());
        assert_eq!(
            (at(-1.0), at(12.0), at(20.0)),
            (None, Some("Mission"), Some("Return"))
        );
        assert!(modes(&flight([position; 3])).is_empty());
    }
}
