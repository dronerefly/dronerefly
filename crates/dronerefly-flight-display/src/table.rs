//! The table of the frames: the columns first shown, their names, and the values as text.

use std::collections::BTreeMap;

use dronerefly_model::table::{Cell, Table};
use dronerefly_model::{
    Angle, BatteryChannel, BatteryId, Channel, Derived, Flight, Link, LogKind, MotorChannel,
    Quantity, Stick,
};

use crate::format::{clock, number};
use crate::Units;

/// The columns shown until the user chooses, those the flight has: how it flew, then its
/// battery down to each cell and their deviation, then its link. An FPV quad's are those of its
/// pilot and its flight controller
pub fn default_columns(flight: &Flight) -> Vec<Channel> {
    if LogKind::of(&flight.meta) == LogKind::Fpv {
        return fpv_columns(flight);
    }
    let battery = |channel| Channel::Battery(BatteryId::Total, channel);
    let cells = (1..=u8::MAX).map_while(|cell| {
        let channel = battery(BatteryChannel::CellVoltage(cell));
        flight.values(channel).is_some().then_some(channel)
    });
    [
        Channel::FlightMode,
        Channel::GnssSatellites,
        Channel::HeightAboveTakeoff,
        Channel::HeightAboveGroundMeasured,
        Channel::HorizontalSpeed,
        Channel::DistanceToHome,
        Channel::Derived(Derived::DistanceToTakeoff),
        Channel::Attitude(Angle::Yaw),
        Channel::Gimbal(Angle::Pitch),
        battery(BatteryChannel::ChargeLevel),
        battery(BatteryChannel::Voltage),
    ]
    .into_iter()
    .chain(cells)
    .chain([
        battery(BatteryChannel::CellImbalance),
        Channel::Signal(Link::Uplink),
    ])
    .filter(|&c| has_values(flight, c))
    .collect()
}

/// The [`default_columns`] of an FPV quad: what the pilot asks for, how the quad turns, what its
/// motors give, then its battery and its flight where it has a GPS
pub fn fpv_columns(flight: &Flight) -> Vec<Channel> {
    const AXES: [Angle; 3] = [Angle::Roll, Angle::Pitch, Angle::Yaw];
    let battery = |channel| Channel::Battery(BatteryId::Total, channel);
    let motors = (1..=u8::MAX).map(|motor| Channel::Motor(motor, MotorChannel::Output));
    let motors = motors.take_while(|&motor| flight.values(motor).is_some());
    let sticks = [Stick::Throttle, Stick::Roll, Stick::Pitch, Stick::Yaw];
    let mut columns = vec![Channel::FlightMode];
    columns.extend(sticks.map(Channel::Stick));
    columns.extend(AXES.map(Channel::Rate));
    columns.extend(AXES.map(Channel::Attitude));
    columns.extend(motors);
    columns.extend([
        battery(BatteryChannel::Voltage),
        battery(BatteryChannel::Current),
        Channel::HeightAboveTakeoff,
        Channel::HorizontalSpeed,
        Channel::DistanceToHome,
        Channel::GnssSatellites,
        Channel::Signal(Link::Uplink),
    ]);
    columns.retain(|&channel| has_values(flight, channel));
    columns
}

/// Whether a channel has something to show: a sampled one with a value, or a state one
pub fn has_values(flight: &Flight, channel: Channel) -> bool {
    flight.values(channel).is_some_and(|s| s.has_values()) || flight.states(channel).is_some()
}

/// The group of a channel in the menu of the columns, in the order of the channels
pub fn group(channel: Channel) -> &'static str {
    use Channel::*;
    match channel {
        Latitude | Longitude | HeightAboveTakeoff | AltitudeMsl | HeightAboveGroundMeasured => {
            "Position"
        }
        Velocity(_) | Airspeed | HorizontalSpeed | VerticalSpeed | DirectionOfTravel | Rate(_) => {
            "Motion"
        }
        Attitude(_) | Gimbal(_) => "Attitude",
        HomeLatitude | HomeLongitude | DistanceToHome | DistanceTraveled | ReturnHomeHeight
        | HeightLimit => "Home",
        Battery(..) => "Battery",
        Stick(_) | Signal(_) | PilotLatitude | PilotLongitude => "Remote",
        GnssSatellites
        | GnssSignalLevel
        | GnssHorizontalAccuracy
        | GnssVerticalAccuracy
        | GnssJamming
        | Rtk(_) => "Navigation",
        WindSpeed | WindDirection | Obstacle(_) | Traffic => "Surroundings",
        AttitudeSetpoint(_) | LatitudeSetpoint | LongitudeSetpoint | VelocitySetpoint(_)
        | RateSetpoint(_) | RateUnfiltered(_) | Pid(..) | Motor(..) | Servo(_)
        | Acceleration(_) => "Tuning",
        FlightMode | ReturnHomeStatus | MotorsOn | OnGround | GimbalMode | CameraRecording
        | RemoteModeSwitch | PositionSource | RtkSolution | GnssUnused | MotorStartFailure
        | MotorFailure | CameraStorageState | SignalLostAction => "States",
        Flag(_) => "Flags",
        Derived(_) => "Computed",
        _ => "Other",
    }
}

/// A column's header: the channel's name, and its unit in the user's units
pub fn header(channel: Channel, units: Units) -> String {
    let quantity = channel.info().quantity;
    let unit = match (channel, quantity) {
        // Written as a point of the compass
        (Channel::WindDirection, _) | (_, Quantity::Duration) => "",
        _ => units.channel_unit(channel),
    };
    let name = short_name(channel);
    if unit.is_empty() {
        name
    } else {
        format!("{name} ({unit})")
    }
}

/// The cells shown that are the lowest of their battery at a frame: none for a battery whose
/// cells shown are fewer than two, or all alike
pub fn lowest_cells(table: &Table, columns: &[Channel], frame: usize) -> Vec<Channel> {
    let mut batteries: BTreeMap<BatteryId, Vec<(Channel, f64)>> = BTreeMap::new();
    for &channel in columns {
        if let Channel::Battery(id, BatteryChannel::CellVoltage(_)) = channel {
            let value = raw(table, channel, frame);
            if value.is_finite() {
                batteries.entry(id).or_default().push((channel, value));
            }
        }
    }
    batteries
        .into_values()
        .filter(|cells| cells.len() > 1)
        .filter_map(|cells| {
            let low = cells.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
            let high = cells.iter().map(|c| c.1).fold(f64::NEG_INFINITY, f64::max);
            // Cells alike to the millivolt shown: none lags
            (high - low >= 0.0005).then(|| {
                cells
                    .into_iter()
                    .filter(move |c| c.1 - low < 0.0005)
                    .map(|c| c.0)
            })
        })
        .flatten()
        .collect()
}

/// A column's name, short for the table to stay narrow
pub fn short_name(channel: Channel) -> String {
    let battery = |channel| match channel {
        BatteryChannel::ChargeLevel => "Charge".to_owned(),
        BatteryChannel::Voltage => "Voltage".to_owned(),
        BatteryChannel::Current => "Current".to_owned(),
        BatteryChannel::Temperature => "Temp.".to_owned(),
        BatteryChannel::RemainingCapacity => "Capacity".to_owned(),
        BatteryChannel::CellVoltage(cell) => format!("Cell {cell}"),
        BatteryChannel::CellImbalance => "Deviation".to_owned(),
        BatteryChannel::RemainingFlightTime => "Time left".to_owned(),
        _ => Channel::Battery(BatteryId::Total, channel).label(),
    };
    match channel {
        Channel::FlightMode => "Mode".into(),
        Channel::GnssSatellites => "Sats".into(),
        Channel::HeightAboveTakeoff => "Height".into(),
        Channel::HeightAboveGroundMeasured => "VPS".into(),
        Channel::HorizontalSpeed => "Speed".into(),
        Channel::VerticalSpeed => "V. speed".into(),
        Channel::DistanceToHome => "To home".into(),
        Channel::Derived(Derived::DistanceToTakeoff) => "To takeoff".into(),
        Channel::Gimbal(angle) => format!("Gimbal {}", format!("{angle:?}").to_lowercase()),
        Channel::Signal(Link::Uplink) => "Uplink".into(),
        Channel::Signal(Link::Downlink) => "Downlink".into(),
        Channel::Latitude => "Lat.".into(),
        Channel::Longitude => "Lon.".into(),
        Channel::Battery(BatteryId::Total, channel) => battery(channel),
        // The pack first, as on the charts
        Channel::Battery(BatteryId::Pack(pack), channel) => format!("B{pack} {}", battery(channel)),
        channel => channel.label(),
    }
}

/// A sampled channel's value at a row, missing where it has none
pub fn raw(table: &Table, channel: Channel, row: usize) -> f64 {
    match table.cell(channel, row) {
        Some(Cell::Number(value)) => value,
        _ => f64::NAN,
    }
}

/// A channel's value at a row, in the user's units; none where it has none
pub fn value(table: &Table, channel: Channel, frame: usize, units: Units) -> Option<String> {
    let value = match table.cell(channel, frame)? {
        Cell::State(state) => return Some(state.label.clone()),
        Cell::Number(value) => value,
    };
    if !value.is_finite() {
        return None;
    }
    let info = channel.info();
    if channel == Channel::WindDirection {
        return Some(format!("From {}", compass(value)));
    }
    Some(match info.quantity {
        Quantity::Duration => clock(value),
        quantity => number(units.convert(quantity, value), usize::from(info.precision)),
    })
}

/// The point of the compass nearest to a direction, of eight
pub fn compass(degrees: f64) -> &'static str {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    POINTS[(degrees.rem_euclid(360.0) / 45.0).round() as usize % 8]
}

/// A time from the start of the log, to the tenth of a second: frames come several a second
pub fn time(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    let (whole, tenth) = (tenths / 10, tenths % 10);
    format!("{}.{tenth}", clock(whole as f64))
}

/// The name of a stream for people: "gps" is GPS, "ekf_tests" EKF tests, "battery2" Battery 2
pub fn stream_label(name: &str) -> String {
    // The frames of a Blackbox log its flight controller writes at each of its loops
    if name == "main" {
        return "Flight controller".to_owned();
    }
    let letters = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let number = &name[letters.len()..];
    let mut words: Vec<String> = letters.split('_').map(str::to_owned).collect();
    words.retain(|word| !word.is_empty());
    for (i, word) in words.iter_mut().enumerate() {
        if ["gps", "ekf", "rssi", "pid", "esc", "imu"].contains(&word.as_str()) {
            word.make_ascii_uppercase();
        } else if let Some(first) = word.get_mut(..1).filter(|_| i == 0) {
            first.make_ascii_uppercase();
        }
    }
    if !number.is_empty() {
        words.push(number.to_owned());
    }
    words.join(" ")
}

/// The usual records a second of times, as "50 Hz": to the tenth under 10, a slow stream isn't at 0
pub fn rate(t: &[f64]) -> Option<String> {
    let intervals = t.windows(2).map(|w| w[1] - w[0]);
    let mut intervals: Vec<f64> = intervals.filter(|interval| *interval > 0.0).collect();
    if intervals.is_empty() {
        return None;
    }
    let middle = intervals.len() / 2;
    let (_, usual, _) = intervals.select_nth_unstable_by(middle, f64::total_cmp);
    let hz = 1.0 / *usual;
    let tenths = (hz * 10.0).round() / 10.0;
    Some(match hz {
        10.0.. => format!("{hz:.0} Hz"),
        0.05.. => format!("{tenths} Hz"),
        _ => "under 0.1 Hz".to_owned(),
    })
}

/// A count with a thin space between thousands
pub fn thousands(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_has_a_name_for_people() {
        let names = [
            "main",
            "gps",
            "ekf_tests",
            "pid_roll",
            "battery2",
            "gyro_batches",
        ];
        let labels = names.map(stream_label);
        let expected = [
            "Flight controller",
            "GPS",
            "EKF tests",
            "PID roll",
            "Battery 2",
            "Gyro batches",
        ];
        assert_eq!(labels, expected);
    }

    #[test]
    fn the_rate_of_a_stream_is_that_of_most_of_its_records() {
        let every = |step: f64| -> Vec<f64> { (0..20).map(|i| f64::from(i) * step).collect() };
        let rates = [0.001, 0.0201, 0.1, 0.4, 0.999, 5.0, 60.0].map(|step| rate(&every(step)));
        let expected = [
            "1000 Hz",
            "50 Hz",
            "10 Hz",
            "2.5 Hz",
            "1 Hz",
            "0.2 Hz",
            "under 0.1 Hz",
        ];
        assert_eq!(rates, expected.map(|rate| Some(rate.to_owned())));
        // A gap in the log, and two records at the same time
        assert_eq!(
            rate(&[0.0, 0.1, 0.1, 0.2, 30.0, 30.1]).as_deref(),
            Some("10 Hz")
        );
        assert_eq!(rate(&[1.0]), None);
    }

    #[test]
    fn a_direction_of_the_wind_reads_as_a_point_of_the_compass() {
        let points = [0.0, 44.0, 90.0, 200.0, 338.0, 359.0].map(compass);
        assert_eq!(points, ["N", "NE", "E", "S", "N", "N"]);
    }

    #[test]
    fn the_default_columns_have_each_cell_then_the_deviation_and_only_what_the_flight_has() {
        use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        let flight = Flight::new(FlightData::from_frames(
            LogMeta::default(),
            FrameData {
                t: vec![0.0, 1.0],
                series: [
                    Channel::HeightAboveTakeoff,
                    battery(BatteryChannel::Voltage),
                    battery(BatteryChannel::CellVoltage(1)),
                    battery(BatteryChannel::CellVoltage(2)),
                    battery(BatteryChannel::CellImbalance),
                    Channel::Signal(Link::Uplink),
                ]
                .into_iter()
                .map(|channel| (channel, Values::F32(vec![1.0, 2.0])))
                .collect(),
                ..FrameData::default()
            },
        ));
        assert_eq!(
            default_columns(&flight),
            [
                Channel::HeightAboveTakeoff,
                battery(BatteryChannel::Voltage),
                battery(BatteryChannel::CellVoltage(1)),
                battery(BatteryChannel::CellVoltage(2)),
                battery(BatteryChannel::CellImbalance),
                Channel::Signal(Link::Uplink),
            ]
        );
    }

    #[test]
    fn an_fpv_quad_shows_its_sticks_its_gyro_and_its_motors() {
        use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

        let motor = |n| Channel::Motor(n, MotorChannel::Output);
        // In the order of the columns, without a GPS
        let expected = [
            Channel::Stick(Stick::Throttle),
            Channel::Stick(Stick::Roll),
            Channel::Rate(Angle::Roll),
            Channel::Attitude(Angle::Pitch),
            motor(1),
            motor(2),
            Channel::Battery(BatteryId::Total, BatteryChannel::Voltage),
        ];
        let mut meta = LogMeta::default();
        meta.source.format = "blackbox".to_owned();
        let series = |channel: &Channel| (*channel, Values::F32(vec![1.0, 2.0]));
        let flight = Flight::new(FlightData::from_frames(
            meta,
            FrameData {
                t: vec![0.0, 1.0],
                series: expected.iter().map(series).collect(),
                ..FrameData::default()
            },
        ));
        assert_eq!(default_columns(&flight), expected);
    }

    #[test]
    fn the_lowest_cell_of_each_battery_is_found_unless_they_are_alike() {
        use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

        let cell = |id, n| Channel::Battery(id, BatteryChannel::CellVoltage(n));
        let (one, two) = (BatteryId::Pack(1), BatteryId::Pack(2));
        let values = [
            (cell(one, 1), [3.72, 3.70]),
            (cell(one, 2), [3.70, 3.70]),
            (cell(one, 3), [3.74, 3.70]),
            (cell(two, 1), [3.80, 3.80]),
        ];
        let flight = Flight::new(FlightData::from_frames(
            LogMeta::default(),
            FrameData {
                t: vec![0.0, 1.0],
                series: values
                    .iter()
                    .map(|(channel, v)| (*channel, Values::F32(v.to_vec())))
                    .collect(),
                ..FrameData::default()
            },
        ));
        let columns = values.map(|(channel, _)| channel);
        // A row a second: the records
        let table = Table::new(&flight, &dronerefly_model::table::Rows::Rate(1.0));
        // The second pack has one cell shown: none to compare with
        assert_eq!(lowest_cells(&table, &columns, 0), [cell(one, 2)]);
        // Alike: none lags
        assert_eq!(lowest_cells(&table, &columns, 1), []);
    }

    #[test]
    fn short_names_keep_the_table_narrow() {
        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        assert_eq!(
            short_name(battery(BatteryChannel::CellVoltage(3))),
            "Cell 3"
        );
        assert_eq!(
            short_name(battery(BatteryChannel::CellImbalance)),
            "Deviation"
        );
        assert_eq!(
            short_name(Channel::Battery(
                BatteryId::Pack(2),
                BatteryChannel::Voltage
            )),
            "B2 Voltage"
        );
        assert_eq!(short_name(Channel::HeightAboveTakeoff), "Height");
    }

    #[test]
    fn times_and_counts_read_as_people_write_them() {
        assert_eq!(time(83.44), "1:23.4");
        assert_eq!(time(0.0), "0:00.0");
        assert_eq!(thousands(9512), "9,512");
        assert_eq!(thousands(512), "512");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }
}
