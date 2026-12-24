use dronerefly_model::Flag;

use super::*;

/// 2024-06-01 10:00 UTC
const START: u64 = 1_717_236_000_000;

/// How a log is written
#[derive(Clone, Copy)]
struct Kind {
    version: u32,
    /// With positions
    located: bool,
    /// The sign of the vertical speed when it climbs
    climb: f32,
    /// The pitch of the gimbal
    gimbal: f32,
    /// The speeds along north and east, for one that flies to the east
    speed: [f32; 2],
}

const KIND: Kind = Kind {
    version: 3,
    located: true,
    climb: -2.0,
    gimbal: -60.0,
    speed: [0.0, 10.0],
};

fn floats(file: &mut Vec<u8>, values: &[f32]) {
    values.iter().for_each(|v| file.extend(v.to_le_bytes()));
}

fn ints(file: &mut Vec<u8>, values: &[u32]) {
    values.iter().for_each(|v| file.extend(v.to_le_bytes()));
}

fn text(file: &mut Vec<u8>, text: &str, size: usize) {
    file.extend(text.as_bytes());
    file.resize(file.len() + size - text.len(), 0);
}

fn header(version: u32) -> Vec<u8> {
    let mut file = MAGIC.to_vec();
    ints(&mut file, &[version]);
    file.extend(157u16.to_le_bytes());
    text(&mut file, "AIRCRAFT01", 18);
    text(&mut file, "BATTERY01", 32);
    text(&mut file, "Somewhere", 64);
    file.push(7);
    floats(&mut file, &[90.0]);
    ints(&mut file, &[9]);
    floats(&mut file, &[18.0]);
    ints(&mut file, &[3]);
    file.extend(START.to_le_bytes());
    ints(&mut file, &[3_600_000]);
    floats(&mut file, &[45.0, 6.0]);
    for count in [1u16, 1, 4] {
        file.extend(count.to_le_bytes());
    }
    file.extend(b"[{}]");
    assert_eq!(file.len(), 14 + 157 + 4);
    file
}

/// The record of a time in tenths of a second: every fifth one is full
fn record(kind: Kind, tenth: u32) -> Vec<u8> {
    let full = tenth.is_multiple_of(5);
    let seconds = tenth as f32 / 10.0;
    let mut file = vec![u8::from(!full) + if kind.located { 0 } else { 2 }];
    ints(&mut file, &[tenth * 100]);
    if kind.located {
        // Those of the last full record, 10 m/s to the east at 45° N
        let east = f64::from(tenth / 5) * 5.0 / (111_195.0 * 45f64.to_radians().cos());
        floats(&mut file, &[45.0, (6.0 + east) as f32]);
    }
    floats(&mut file, &[2.0 * seconds]);
    floats(&mut file, &[kind.speed[0], kind.speed[1], kind.climb]);
    floats(&mut file, &[kind.gimbal, 1.0, -90.0]);
    floats(&mut file, &[0.1, -0.2, -std::f32::consts::FRAC_PI_2]);
    for stick in [1024u16, 2048, 1024, 512] {
        file.extend(stick.to_le_bytes());
    }
    file.extend([0; 14]);
    // The obstacles, which the versions have in different places: not zeros, to tell them from the
    // values around
    let obstacles = [0x41; 32];
    if kind.version == 3 {
        file.extend(obstacles);
    }
    if !full {
        file.extend([0; 8]);
        if kind.version == 2 {
            file.extend(obstacles);
        }
        return file;
    }
    let mode = match tenth {
        0 => 1,
        5 => 3,
        80.. => 8,
        _ => 5,
    };
    file.extend([mode, 0]);
    if kind.located {
        file.push(4);
    }
    file.extend([90, 1]);
    if kind.located {
        floats(&mut file, &[45.0, 6.0, 10.0 * seconds, 0.0]);
    }
    // The GPS is used but at 7 s, the battery low from 8 s, near an airport at 4 s
    let warnings = match tenth {
        40 => 0x110,
        70 => 0,
        80.. => 0x11,
        _ => 0x10,
    };
    // Not ready on the ground; the gimbal at its limit at 6 s
    let motors = if tenth == 0 { 9 << 8 } else { 0 };
    let gimbal = if tenth == 60 { 6 } else { u32::MAX };
    ints(&mut file, &[warnings, motors, gimbal, 1200 - tenth / 10]);
    if kind.located {
        file.extend([0; 4]);
        file.push(17);
    }
    // The battery tells nothing in the first record
    let told = if tenth == 0 { 0.0 } else { 1.0 };
    ints(&mut file, &[42, 7100]);
    floats(&mut file, &[5000.0 * told, 12_000.0 * told, -8000.0 * told]);
    file.push(70 * told as u8);
    floats(&mut file, &[if tenth == 5 { 3000.0 } else { 30.0 }]);
    file.push(if tenth == 5 { 4 } else { 0 });
    ints(&mut file, &[42]);
    file.push(3);
    floats(
        &mut file,
        &[4000.0, 4010.0, 3990.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    );
    if kind.version < 3 {
        file.extend([0; 24]);
    }
    if kind.version == 2 {
        file.extend(obstacles);
    }
    if kind.version > 1 {
        file.extend([0; 12]);
        floats(&mut file, &[120.0, 30.0]);
        file.extend([0, 25, 1]);
        file.extend([0; 10]);
    }
    if kind.version == 3 {
        file.extend([0; 24]);
    }
    file
}

fn media(kind: u8, name: &str, ms: u64) -> Vec<u8> {
    let mut file = vec![kind];
    text(&mut file, name, 64);
    file.extend((START + ms).to_le_bytes());
    file.extend([0; 8]);
    if kind == 15 {
        ints(&mut file, &[3]);
    }
    file
}

/// 9 seconds, 10 records a second
fn log(kind: Kind) -> Vec<u8> {
    let mut file = header(kind.version);
    for tenth in 0..=90 {
        file.extend(record(kind, tenth));
        match tenth {
            42 => file.extend(media(14, "P1.JPG", 4100)),
            // Written once it ends, with the date of its start
            60 => file.extend(media(15, "V1.MP4", 3000)),
            // The date of another clock
            70 => file.extend(media(14, "P2.JPG", 7_200_000)),
            _ => {}
        }
    }
    file
}

fn import(bytes: &[u8]) -> Result<Flight, ImportError> {
    AutelImporter.import(bytes, &ImportContext::default())
}

fn at(flight: &Flight, channel: Channel, t: f64) -> f64 {
    flight.value_at(channel, t).unwrap()
}

#[track_caller]
fn close(value: f64, expected: f64) {
    assert!((value - expected).abs() < 0.01, "{value} for {expected}");
}

#[test]
fn the_records_have_the_sizes_of_their_version() {
    let sizes = |version, located| {
        let kind = Kind {
            version,
            located,
            ..KIND
        };
        [0, 1].map(|tenth| record(kind, tenth).len() - 1)
    };
    assert_eq!(sizes(1, true), [203, 82]);
    assert_eq!(sizes(1, false), [173, 74]);
    for version in [2, 3] {
        assert_eq!(sizes(version, true), [268, 114]);
        assert_eq!(sizes(version, false), [238, 106]);
    }
}

#[test]
fn every_version_reads_to_its_end() {
    for version in 1..=3 {
        for located in [true, false] {
            let kind = Kind {
                version,
                located,
                ..KIND
            };
            let flight = import(&log(kind)).unwrap();

            assert_eq!(flight.main_timeline().unwrap().len(), 91);
            assert_eq!(flight.end(), 9.0);
            assert_eq!(flight.has(Channel::Latitude), located);
            assert_eq!(flight.has(Channel::HomeLatitude), located);
            let limit = flight.value_at(Channel::HeightLimit, 5.0);
            assert_eq!(limit, (version > 1).then_some(120.0));
            assert_eq!(flight.has(Channel::GnssSatellites), located);
            let mode = flight.state_at(Channel::FlightMode, 5.0).unwrap();
            assert_eq!(mode.label, "GPS");
            let voltage = Channel::Battery(BatteryId::Total, BatteryChannel::Voltage);
            assert_eq!(at(&flight, voltage, 5.0), 12.0);
            assert_eq!(at(&flight, Channel::Signal(Link::Overall), 5.0), 90.0);
        }
    }
}

#[test]
fn the_values_are_in_the_units_and_the_signs_of_the_model() {
    let flight = import(&log(KIND)).unwrap();
    let at = |channel, t| at(&flight, channel, t);
    let battery = |channel| Channel::Battery(BatteryId::Total, channel);

    close(at(Channel::HeightAboveTakeoff, 5.0), 10.0);
    close(at(Channel::VerticalSpeed, 5.0), 2.0);
    close(at(Channel::HorizontalSpeed, 5.0), 10.0);
    close(at(Channel::Velocity(Axis::East), 5.0), 10.0);
    close(at(Channel::Attitude(Angle::Pitch), 5.0), 5.73);
    close(at(Channel::Attitude(Angle::Roll), 5.0), -11.46);
    close(at(Channel::Attitude(Angle::Yaw), 5.0), 270.0);
    close(at(Channel::Gimbal(Angle::Pitch), 5.0), -60.0);
    close(at(Channel::Gimbal(Angle::Yaw), 5.0), 270.0);
    close(at(Channel::Stick(Stick::Throttle), 5.0), 1.0);
    close(at(Channel::Stick(Stick::Pitch), 5.0), 0.5);
    close(at(Channel::Stick(Stick::Yaw), 5.0), 0.0);
    close(at(Channel::DistanceToHome, 5.0), 50.0);
    close(at(Channel::ReturnHomeHeight, 5.0), 30.0);
    close(at(Channel::GnssSatellites, 5.0), 17.0);
    close(at(Channel::GnssSignalLevel, 5.0), 4.0);
    close(at(battery(BatteryChannel::ChargeLevel), 5.0), 70.0);
    close(at(battery(BatteryChannel::Current), 5.0), 8.0);
    close(at(battery(BatteryChannel::RemainingCapacity), 5.0), 5000.0);
    close(at(battery(BatteryChannel::CellVoltage(2)), 5.0), 4.01);
    close(at(battery(BatteryChannel::LowThreshold), 5.0), 25.0);
    close(
        at(battery(BatteryChannel::RemainingFlightTime), 5.0),
        1195.0,
    );
    assert!(!flight.has(battery(BatteryChannel::CriticalThreshold)));
    assert!(!flight.has(battery(BatteryChannel::CellVoltage(4))));
}

#[test]
fn the_positions_are_those_of_the_full_records() {
    let flight = import(&log(KIND)).unwrap();
    let (timeline, _) = flight.sampled(Channel::Latitude).unwrap();

    assert_eq!(timeline.len(), 19);
    // Halfway between two of them, where the records in between repeat the first
    let [before, between, after] = [5.0, 5.25, 5.5].map(|t| at(&flight, Channel::Longitude, t));
    assert!(before < between && between < after);
}

#[test]
fn the_battery_tells_nothing_before_its_first_message() {
    let flight = import(&log(KIND)).unwrap();
    let values = |channel| {
        let channel = Channel::Battery(BatteryId::Total, channel);
        flight.values(channel).unwrap()
    };
    assert!(values(BatteryChannel::ChargeLevel).get(0).is_nan());
    assert_eq!(values(BatteryChannel::ChargeLevel).get(1), 70.0);
    // Nor a temperature no battery has
    assert!(values(BatteryChannel::Temperature).get(1).is_nan());
    assert_eq!(values(BatteryChannel::Temperature).get(2), 30.0);
}

#[test]
fn the_flight_tells_which_way_its_values_are() {
    let flight = import(&log(Kind {
        climb: 2.0,
        gimbal: 60.0,
        speed: [10.0, 0.0],
        ..KIND
    }))
    .unwrap();

    close(at(&flight, Channel::VerticalSpeed, 5.0), 2.0);
    close(at(&flight, Channel::Gimbal(Angle::Pitch), 5.0), -60.0);
    // It flies to the east: that speed is to the front, not to the north
    close(at(&flight, Channel::HorizontalSpeed, 5.0), 10.0);
    assert!(flight.is_computed(Channel::Velocity(Axis::North)));
    assert!(at(&flight, Channel::Velocity(Axis::East), 5.0) > 8.0);
}

#[test]
fn the_aircraft_its_states_and_its_media_are_told() {
    let flight = import(&log(KIND)).unwrap();
    let meta = &flight.meta;

    assert_eq!(meta.source.format_version.as_deref(), Some("3"));
    assert_eq!(meta.aircraft.manufacturer.as_deref(), Some("Autel"));
    assert_eq!(meta.aircraft.model.as_deref(), Some("EVO II V3"));
    assert_eq!(meta.aircraft.serial.as_deref(), Some("AIRCRAFT01"));
    assert_eq!(meta.address.as_deref(), Some("Somewhere"));
    let battery = &meta.batteries[0];
    assert_eq!(battery.serial.as_deref(), Some("BATTERY01"));
    assert_eq!(battery.cell_count, Some(3));
    assert_eq!(battery.cycle_count, Some(42));
    assert_eq!(battery.full_capacity, Some(7100));
    let start = flight.start.unwrap();
    assert_eq!(start.to_rfc3339(), "2024-06-01T10:00:00+00:00");

    let state = |channel, t| flight.state_at(channel, t).unwrap().label.clone();
    assert_eq!(state(Channel::OnGround, 0.0), "On ground");
    assert_eq!(state(Channel::MotorsOn, 0.0), "On");
    assert_eq!(state(Channel::FlightMode, 0.5), "Takeoff");
    assert_eq!(state(Channel::OnGround, 5.0), "In air");
    assert_eq!(state(Channel::FlightMode, 8.0), "Go home: low battery");
    let films = [2.9, 3.0, 5.9, 6.0].map(|t| state(Channel::CameraRecording, t));
    assert_eq!(films, ["Off", "On", "On", "Off"]);
    let photos: Vec<_> = flight
        .events()
        .iter()
        .filter(|event| event.kind == EventKind::Photo)
        .map(|event| (event.t, event.message.as_deref()))
        .collect();
    assert_eq!(photos, [(4.1, Some("P1.JPG"))]);
}

#[test]
fn the_time_zone_is_the_logs_only_without_a_position() {
    let offset = |located| {
        let log = log(Kind { located, ..KIND });
        import(&log).unwrap().meta.utc_offset
    };
    assert_eq!(offset(true), None);
    assert_eq!(offset(false), Some(3600));

    assert_eq!(utc_offset(-7), Some(-25_200));
    assert_eq!(utc_offset(20_700_000), Some(20_700));
    assert_eq!(utc_offset(0), None);
    assert_eq!(utc_offset(1234), None);
}

#[test]
fn a_log_cut_or_damaged_keeps_what_comes_before() {
    let log = log(KIND);
    let cut = import(&log[..log.len() - 10]).unwrap();
    assert_eq!(cut.main_timeline().unwrap().len(), 90);

    let mut damaged = header(3);
    (0..20).for_each(|tenth| damaged.extend(record(KIND, tenth)));
    damaged.extend([99; 500]);
    assert_eq!(import(&damaged).unwrap().main_timeline().unwrap().len(), 20);
}

#[test]
fn what_holds_no_flight_is_an_error() {
    assert!(import(b"AUTEL_FR").is_err());
    assert!(import(&header(3)).is_err());
    assert!(import(&header(4)).is_err());
    for end in 0..header(3).len() {
        assert!(import(&header(3)[..end]).is_err());
    }
}

#[test]
fn its_files_are_known_from_their_first_bytes() {
    let sniff = |head: &[u8]| AutelImporter.sniff("autel_2024-06-01.bin", head);
    assert_eq!(sniff(&header(2)), Confidence::Sure);
    assert_eq!(sniff(b"\xa3\x95\x80"), Confidence::No);
}

#[test]
fn the_warnings_are_told_when_they_start() {
    let flight = import(&log(KIND)).unwrap();

    let messages: Vec<_> = flight
        .events()
        .iter()
        .filter(|event| event.kind == EventKind::Message)
        .map(|event| (event.t, event.message.as_deref().unwrap()))
        .collect();
    assert_eq!(
        messages,
        [
            (0.0, "Can't take off: inertial sensors warming up"),
            (0.5, "Battery too cold"),
            (4.0, "Near an airport"),
            (6.0, "Gimbal at its limit"),
        ]
    );
    let state = |channel, t| flight.state_at(channel, t).unwrap().label.clone();
    let low = Channel::Flag(Flag::LowBattery);
    assert_eq!([7.5, 8.0].map(|t| state(low, t)), ["Off", "On"]);
    let unused = [6.5, 7.0, 7.5].map(|t| state(Channel::GnssUnused, t));
    assert_eq!(unused, ["Off", "On", "Off"]);
}

/// A flight where each movement follows one axis: the raw axis of each, and which way it counts
fn flown(
    throttle: (usize, f64),
    yaw: (usize, f64),
    pitch: (usize, f64),
    roll: (usize, f64),
) -> [f64; 4] {
    let mut heading = 0.0;
    let (mut north, mut east, mut climb) = (Vec::new(), Vec::new(), Vec::new());
    let motions: Vec<_> = (0..400)
        .map(|i| {
            let t = f64::from(i) / 10.0;
            // Each at its own pace, to tell them apart
            let [up, turn, front, right] = [0.7, 1.1, 1.7, 2.3].map(|pace: f64| (t * pace).sin());
            heading += turn * 0.1;
            let (sin, cos) = f64::sin_cos(heading);
            north.push(10.0 * (front * cos - right * sin));
            east.push(10.0 * (front * sin + right * cos));
            climb.push(3.0 * up);
            let mut sticks = [1024; 4];
            for ((axis, sign), value) in
                [(throttle, up), (yaw, turn), (pitch, front), (roll, right)]
            {
                sticks[axis] = (1024.0 + sign * 1000.0 * value) as u16;
            }
            Motion {
                t,
                height: 0.0,
                speed: [0.0; 3],
                gimbal: [0.0; 3],
                attitude: [0.0, 0.0, heading],
                sticks,
            }
        })
        .collect();
    let expected = [2.3, 1.7, 0.7, 1.1]
        .map(|pace: f64| (0..400).map(move |i| (f64::from(i) / 10.0 * pace).sin()));
    let mut matches = [0.0; 4];
    let sticks = sticks(&motions, Some(&climb), Some(north), Some(east));
    for (i, ((_, values), expected)) in sticks.iter().zip(expected).enumerate() {
        matches[i] = correlation(values, &expected.collect::<Vec<_>>());
    }
    matches
}

#[test]
fn the_sticks_do_what_the_aircraft_does() {
    // Modes 2 and 1, with the right stick counting down as the logs are known to, or up
    for right in [-1.0, 1.0] {
        let mode_2 = flown((1, 1.0), (0, 1.0), (3, right), (2, right));
        assert!(mode_2.iter().all(|r| *r > 0.99), "{mode_2:?}");
    }
    let mode_1 = flown((3, -1.0), (0, 1.0), (1, 1.0), (2, -1.0));
    assert!(mode_1.iter().all(|r| *r > 0.99), "{mode_1:?}");
}

#[test]
fn a_log_whose_header_was_never_written_opens() {
    let mut log = log(KIND);
    // The app fills it once the flight ends: but for its size, nothing is there
    let header = header(3).len();
    log.drain(header - 4..header);
    log[14..header - 4].fill(0);

    let flight = import(&log).unwrap();

    assert_eq!(flight.main_timeline().unwrap().len(), 91);
    assert_eq!(flight.start, None);
    assert_eq!(flight.meta.aircraft.serial, None);
    assert_eq!(flight.meta.aircraft.model, None);
}

#[test]
fn warnings_the_satellites_deny_are_left_out() {
    let mut read = Log::read(&log(KIND)).unwrap();
    assert!(warnings_hold(&read.statuses));

    for status in &mut read.statuses {
        status.warnings &= !codes::GNSS;
    }
    assert!(!warnings_hold(&read.statuses));

    for status in &mut read.statuses {
        status.warnings |= codes::GNSS;
        status.satellites = f64::NAN;
    }
    assert!(!warnings_hold(&read.statuses));
}

#[test]
fn a_disturbed_compass_is_an_error_once_the_heading_suffers() {
    let (_, compass) = codes::FLAGS[4];
    let errors: Vec<u32> = (0..16)
        .filter(|state| compass(state << 12 | 0x10))
        .collect();
    assert_eq!(errors, [2, 3, 15]);
}
