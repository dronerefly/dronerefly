//! Writes the reference of the channels the docs show, `src/docs/channels.json`, from the model:
//! `npm run catalog` in `website/`. A numbered channel is written once, its number as `<n>`.

use dronerefly_model::{BatteryChannel, BatteryId, Channel, ChannelKind, MotorChannel};
use serde_json::{json, Value};

/// The groups of the reference, in its order
const GROUPS: [&str; 13] = [
    "Position",
    "Motion",
    "Attitude and gimbal",
    "Home and limits",
    "Battery",
    "Remote and pilot",
    "Navigation",
    "Surroundings",
    "Tuning and autopilot",
    "States",
    "Flags",
    "Records",
    "Computed",
];

/// The group of a channel in the reference
fn group(channel: Channel) -> &'static str {
    use Channel::*;
    match channel {
        Latitude | Longitude | HeightAboveTakeoff | AltitudeMsl | HeightAboveGroundMeasured => {
            "Position"
        }
        Velocity(_) | Airspeed | HorizontalSpeed | VerticalSpeed | DirectionOfTravel | Rate(_) => {
            "Motion"
        }
        Attitude(_) | Gimbal(_) => "Attitude and gimbal",
        HomeLatitude | HomeLongitude | DistanceToHome | DistanceTraveled | ReturnHomeHeight
        | HeightLimit => "Home and limits",
        Battery(..) => "Battery",
        Stick(_) | Signal(_) | PilotLatitude | PilotLongitude => "Remote and pilot",
        GnssSatellites
        | GnssSignalLevel
        | GnssHorizontalAccuracy
        | GnssVerticalAccuracy
        | GnssJamming
        | Rtk(_) => "Navigation",
        WindSpeed | WindDirection | Obstacle(_) => "Surroundings",
        Traffic | Events | Media => "Records",
        FlightMode | ReturnHomeStatus | MotorsOn | OnGround | GimbalMode | CameraRecording
        | RemoteModeSwitch | PositionSource | RtkSolution | GnssUnused | MotorStartFailure
        | MotorFailure | CameraStorageState | SignalLostAction | Phase => "States",
        Flag(_) => "Flags",
        Derived(_) => "Computed",
        _ => "Tuning and autopilot",
    }
}

fn kind(channel: Channel) -> &'static str {
    match channel.info().kind {
        ChannelKind::Sampled => "sampled",
        ChannelKind::State => "state",
        ChannelKind::Records => "records",
    }
}

fn main() {
    let numbered = [
        Channel::Battery(BatteryId::Total, BatteryChannel::CellVoltage(1)),
        Channel::Motor(1, MotorChannel::Output),
        Channel::Motor(1, MotorChannel::Rpm),
        Channel::Servo(1),
    ];
    let channels = Channel::catalog()
        .map(|channel| (channel, channel.id(), channel.label()))
        .chain(numbered.map(|channel| {
            let id = channel.id().replace("_1_", "_<n>_");
            (channel, id, channel.label().replace(" 1", " <n>"))
        }));
    let mut groups: Vec<(&str, Vec<Value>)> = GROUPS.iter().map(|&g| (g, Vec::new())).collect();
    for (channel, id, label) in channels {
        let info = channel.info();
        let entry = json!({
            "id": id,
            "label": label,
            "unit": info.unit,
            "quantity": format!("{:?}", info.quantity),
            "kind": kind(channel),
            "description": channel.description(),
        });
        let name = group(channel);
        let (_, channels) = groups
            .iter_mut()
            .find(|(group, _)| *group == name)
            .expect("every group is listed");
        channels.push(entry);
    }
    let groups: Vec<Value> = groups
        .into_iter()
        .map(|(name, channels)| json!({ "group": name, "channels": channels }))
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&groups).expect("the catalog is JSON")
    );
}
