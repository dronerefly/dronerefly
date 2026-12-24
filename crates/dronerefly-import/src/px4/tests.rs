use dronerefly_model::{Derived, MotorChannel, Term};

use super::ulog::tests::Value::{Byte, Double, Float, Int, Long};
use super::ulog::tests::{header, pair, record, subscription, topic, write};
use super::*;

const START: f64 = 100.0;

fn float(name: &str, value: f32) -> Vec<u8> {
    pair(b'P', &format!("float {name}"), &value.to_le_bytes())
}

fn int(name: &str, value: i32) -> Vec<u8> {
    pair(b'P', &format!("int32_t {name}"), &value.to_le_bytes())
}

/// A turn about the vertical, then the nose up
fn quaternion(yaw: f64, pitch: f64) -> [ulog::tests::Value; 4] {
    let (yaw, pitch) = (yaw.to_radians() / 2.0, pitch.to_radians() / 2.0);
    [
        yaw.cos() * pitch.cos(),
        -yaw.sin() * pitch.sin(),
        yaw.cos() * pitch.sin(),
        yaw.sin() * pitch.cos(),
    ]
    .map(|v| Float(v as f32))
}

fn message(level: u8, seconds: f64, text: &str) -> Vec<u8> {
    let micros = ((seconds * 1e6) as u64).to_le_bytes();
    write(b'L', &[&[level][..], &micros, text.as_bytes()].concat())
}

/// A quadcopter of the version 1.15 that takes off to 10 m heading east, returns on a failsafe
/// and lands: ten seconds, ten records a second
fn log() -> Vec<u8> {
    let mut log = header();
    log.extend(pair(b'I', "char[4] ver_sw", b"99c4"));
    log.extend(pair(b'I', "char[12] ver_sw", b"99c40407ffff"));
    log.extend(pair(
        b'I',
        "uint32_t ver_sw_release",
        &0x010f_04ffu32.to_le_bytes(),
    ));
    log.extend(int("CA_ROTOR_COUNT", 4));
    for (rotor, x, y) in [
        (0, 1.0, 1.0),
        (1, -1.0, -1.0),
        (2, 1.0, -1.0),
        (3, -1.0, 1.0),
    ] {
        log.extend(float(&format!("CA_ROTOR{rotor}_PX"), x));
        log.extend(float(&format!("CA_ROTOR{rotor}_PY"), y));
    }
    log.extend(float("RTL_RETURN_ALT", 30.0));
    log.extend(int("GF_ACTION", 2));
    log.extend(float("GF_MAX_VER_DIST", 120.0));
    log.extend(int("NAV_RCL_ACT", 2));
    log.extend(float("BAT_LOW_THR", 0.15));
    log.extend(topic(1, "vehicle_attitude", 0, "float[4] q;"));
    log.extend(topic(
        2,
        "vehicle_global_position",
        0,
        "double lat;double lon;float alt;",
    ));
    log.extend(topic(
        3,
        "vehicle_local_position",
        0,
        "float z;float vx;float vy;float vz;bool v_xy_valid;bool v_z_valid;",
    ));
    log.extend(topic(
        4,
        "home_position",
        0,
        "double lat;double lon;float alt;float z;bool valid_alt;bool valid_hpos;bool valid_lpos;",
    ));
    log.extend(topic(
        5,
        "vehicle_status",
        0,
        "uint8_t nav_state;uint8_t nav_state_user_intention;uint8_t arming_state;bool failsafe;\
         uint8_t system_type;",
    ));
    log.extend(topic(6, "vehicle_land_detected", 0, "bool landed;"));
    log.extend(topic(
        7,
        "battery_status",
        0,
        "float voltage_v;float current_a;float remaining;float discharged_mah;float temperature;\
         float[14] voltage_cell_v;uint16_t capacity;bool connected;uint8_t warning;",
    ));
    log.extend(subscription(8, "battery_status", 1));
    log.extend(topic(
        9,
        "manual_control_setpoint",
        0,
        "float roll;float pitch;float yaw;float throttle;bool valid;",
    ));
    log.extend(topic(
        10,
        "sensor_gps",
        0,
        "uint64_t time_utc_usec;uint8_t fix_type;uint8_t satellites_used;",
    ));
    log.extend(topic(11, "actuator_motors", 0, "float[12] control;"));

    // Written once, long before the log starts
    let home = [
        Double(48.0),
        Double(2.0),
        Float(100.0),
        Float(-0.5),
        Byte(1),
        Byte(1),
        Byte(1),
    ];
    log.extend(record(4, START - 40.0, &home));
    let status = |mode, armed: bool, failsafe| {
        [
            Byte(mode),
            Byte(mode),
            Byte(if armed { 2 } else { 1 }),
            Byte(failsafe),
            Byte(2),
        ]
    };
    log.extend(record(5, START - 0.2, &status(2, false, 0)));
    log.extend(record(6, START - 30.0, &[Byte(1)]));

    // 3 March 2025, 12:00:00 UTC
    let date = 1_741_003_200_000_000u64;
    for tenth in 0..=100u32 {
        let since = f64::from(tenth) * 0.1;
        let t = START + since;
        let height = if (20..80).contains(&tenth) { 10.0 } else { 0.0 };
        log.extend(record(1, t, &quaternion(90.0, 5.0)));
        let lon = 2.0 + since * 1e-4;
        let position = [Double(48.0), Double(lon), Float(100.0 + height)];
        log.extend(record(2, t, &position));
        let velocity = [
            Float(-0.5 - height),
            Float(0.0),
            Float(7.4),
            Float(-1.0),
            Byte(1),
            Byte(u8::from(tenth != 50)),
        ];
        log.extend(record(3, t, &velocity));
        for (number, connected) in [(7, 1), (8, 0)] {
            let mut battery = vec![
                Float(16.0),
                Float(if tenth == 50 { -1.0 } else { 20.0 }),
                Float(0.75),
                Float(1250.0),
                Float(f32::NAN),
            ];
            battery.extend((0..14).map(|cell| Float(if cell < 4 { 4.0 } else { 0.0 })));
            battery.extend([
                Byte((5000 % 256) as u8),
                Byte((5000 / 256) as u8),
                Byte(connected),
                Byte(u8::from(tenth >= 60)),
            ]);
            log.extend(record(number, t, &battery));
        }
        let sticks = [Float(0.5), Float(1.0), Float(-0.25), Float(-1.0), Byte(1)];
        log.extend(record(9, t, &sticks));
        let gps = [
            Long(date + (since * 1e6).round() as u64),
            Byte(if tenth < 10 { 2 } else { 3 }),
            Byte(14),
        ];
        log.extend(record(10, t, &gps));
        let motors = (0..12).map(|motor| match (motor, tenth) {
            (0..4, 10..) => Float(0.4),
            _ => Float(f32::NAN),
        });
        log.extend(record(11, t, &motors.collect::<Vec<_>>()));
        match tenth {
            10 => log.extend(record(5, t, &status(2, true, 0))),
            20 => log.extend(record(6, t, &[Byte(0)])),
            60 => log.extend(record(5, t, &status(5, true, 1))),
            80 => log.extend(record(6, t, &[Byte(1)])),
            90 => log.extend(record(5, t, &status(5, false, 1))),
            _ => {}
        }
    }
    log.extend(message(b'6', START + 2.0, "[commander] Takeoff detected\t"));
    log.extend(message(b'6', START + 2.1, "[commander] Takeoff detected\t"));
    log.extend(message(b'2', START + 6.0, "[commander] Critical battery"));
    log.extend(message(b'7', START + 6.0, "[x] For debugging"));
    log
}

fn import(bytes: &[u8]) -> FlightLog {
    Px4Importer
        .import(bytes, &ImportContext::default())
        .unwrap()
}

#[track_caller]
fn near(flight: &FlightLog, channel: Channel, t: f64, expected: f64) {
    let value = flight.value_at(channel, t);
    assert!(
        value.is_some_and(|value| (value - expected).abs() < 1e-3),
        "{channel:?} at {t}: {value:?}, not {expected}"
    );
}

fn labels(flight: &FlightLog, channel: Channel) -> Vec<(f64, String)> {
    let states = flight.states(channel).unwrap();
    let changes = states.t.iter().zip(&states.changes);
    changes
        .map(|(t, value)| (*t, states.values[usize::from(*value)].label.clone()))
        .collect()
}

#[test]
fn the_position_the_attitude_and_the_speeds_are_in_the_units_and_signs_of_the_model() {
    let flight = import(&log());
    assert_eq!(flight.end(), 10.0);
    assert_eq!(
        flight.start.unwrap().to_rfc3339(),
        "2025-03-03T12:00:00+00:00"
    );
    near(&flight, Channel::Latitude, 5.0, 48.0);
    near(&flight, Channel::Longitude, 5.0, 2.0005);
    near(&flight, Channel::AltitudeMsl, 5.0, 110.0);
    near(&flight, Channel::HeightAboveTakeoff, 5.0, 10.0);
    near(&flight, Channel::HomeLatitude, 0.0, 48.0);
    near(&flight, Channel::ReturnHomeHeight, 5.0, 30.0);
    near(&flight, Channel::HeightLimit, 5.0, 120.0);
    near(&flight, Channel::Attitude(Angle::Yaw), 5.0, 90.0);
    near(&flight, Channel::Attitude(Angle::Pitch), 5.0, 5.0);
    near(&flight, Channel::Attitude(Angle::Roll), 5.0, 0.0);
    near(&flight, Channel::Velocity(Axis::East), 5.0, 7.4);
    near(&flight, Channel::VerticalSpeed, 4.9, 1.0);
    let climb = flight.series(Channel::VerticalSpeed).unwrap();
    assert!(climb.get(50).is_nan(), "said not to be valid");
}

#[test]
fn the_aircraft_is_the_one_the_log_tells() {
    let flight = import(&log());
    let aircraft = &flight.meta.aircraft;
    assert_eq!(aircraft.model.as_deref(), Some("Quadcopter"));
    assert_eq!(aircraft.firmware.as_deref(), Some("PX4 v1.15.4 (99c40407)"));
    assert_eq!(aircraft.airframe, Some(Airframe::Quad));
    assert_eq!(flight.rotors().unwrap().len(), 4);
    // Its third rotor behind: not numbered as the frame in X
    let mut other = log();
    other.extend(float("CA_ROTOR2_PX", -1.0));
    assert_eq!(import(&other).meta.aircraft.airframe, None);
}

#[test]
fn the_states_hold_from_before_the_log() {
    let flight = import(&log());
    let on = |t: f64, label: &str| (t, label.to_owned());
    assert_eq!(
        labels(&flight, Channel::FlightMode),
        [on(0.0, "Position"), on(6.0, "Return")]
    );
    assert_eq!(
        labels(&flight, Channel::MotorsOn),
        [on(0.0, "Off"), on(1.0, "On"), on(9.0, "Off")]
    );
    assert_eq!(
        labels(&flight, Channel::OnGround),
        [
            on(0.0, "On ground"),
            on(2.0, "In air"),
            on(8.0, "On ground")
        ]
    );
    assert_eq!(
        labels(&flight, Channel::GnssUnused),
        [on(0.0, "2D fix only"), on(1.0, "None")]
    );
    assert_eq!(
        labels(&flight, Channel::Flag(Flag::LowBattery)),
        [on(0.0, "Off"), on(6.0, "On")]
    );
    assert!(flight
        .states(Channel::Flag(Flag::CriticalBattery))
        .is_none());
    assert_eq!(flight.summary.takeoffs, Some(1));
}

#[test]
fn the_battery_is_the_one_connected_without_made_up_cells() {
    let flight = import(&log());
    let battery = |channel| Channel::Battery(BatteryId::Total, channel);
    near(&flight, battery(BatteryChannel::Voltage), 5.0, 16.0);
    near(&flight, battery(BatteryChannel::Current), 4.0, 20.0);
    near(&flight, battery(BatteryChannel::ChargeLevel), 5.0, 75.0);
    near(
        &flight,
        battery(BatteryChannel::RemainingCapacity),
        5.0,
        3750.0,
    );
    near(&flight, battery(BatteryChannel::LowThreshold), 5.0, 15.0);
    let current = flight.series(battery(BatteryChannel::Current)).unwrap();
    assert!(current.get(50).is_nan(), "-1 is unknown");
    assert!(!flight.has(battery(BatteryChannel::Temperature)));
    assert!(!flight.has(battery(BatteryChannel::CellVoltage(1))));
    let second = Channel::Battery(BatteryId::Pack(2), BatteryChannel::Voltage);
    assert!(!flight.has(second));
}

#[test]
fn the_sticks_and_the_motors_are_in_their_ranges() {
    let flight = import(&log());
    near(&flight, Channel::Stick(Stick::Roll), 5.0, 0.5);
    near(&flight, Channel::Stick(Stick::Pitch), 5.0, 1.0);
    near(&flight, Channel::Stick(Stick::Throttle), 5.0, -1.0);
    near(&flight, Channel::Stick(Stick::Yaw), 5.0, -0.25);
    let motor = |motor| Channel::Motor(motor, MotorChannel::Output);
    near(&flight, motor(1), 5.0, 40.0);
    near(&flight, motor(1), 0.5, 0.0);
    assert!(!flight.has(motor(5)));
}

#[test]
fn the_messages_are_said_once_and_a_failsafe_tells_what_the_aircraft_did() {
    let flight = import(&log());
    let recorded = flight.events().iter();
    let recorded: Vec<_> = recorded
        .filter(|event| event.origin == EventOrigin::Recorded)
        .map(|event| {
            (
                event.kind,
                event.severity,
                event.message.as_deref().unwrap(),
            )
        })
        .collect();
    assert_eq!(recorded.len(), 3);
    let takeoff = (EventKind::Message, Severity::Info, "Takeoff detected");
    let battery = (EventKind::Message, Severity::Critical, "Critical battery");
    let failsafe = (
        EventKind::AutomaticAction,
        Severity::Warning,
        "Return on failsafe",
    );
    for event in [takeoff, battery, failsafe] {
        assert!(recorded.contains(&event), "{event:?} in {recorded:?}");
    }
}

/// The first versions: integers for the GPS, the sticks by their axis, pulses for the motors
#[test]
fn the_first_versions_of_the_topics_are_read_too() {
    let mut log = header();
    log.extend(int("SYS_AUTOSTART", 4001));
    log.extend(int("MAV_TYPE", 2));
    log.extend(int("PWM_MIN", 1100));
    log.extend(int("PWM_MAX", 1900));
    log.extend(topic(1, "vehicle_attitude", 0, "float[4] q;"));
    log.extend(topic(
        2,
        "vehicle_gps_position",
        0,
        "uint64_t time_utc_usec;int32_t lat;int32_t lon;int32_t alt;float vel_d_m_s;\
         uint8_t fix_type;bool vel_ned_valid;uint8_t satellites_used;",
    ));
    log.extend(topic(
        3,
        "manual_control_setpoint",
        0,
        "float x;float y;float z;float r;",
    ));
    log.extend(topic(
        4,
        "actuator_outputs",
        0,
        "uint32_t noutputs;float[16] output;",
    ));
    log.extend(topic(
        5,
        "vehicle_status",
        0,
        "uint8_t nav_state;uint8_t arming_state;",
    ));
    log.extend(topic(6, "actuator_controls_0", 0, "float[8] control;"));
    log.extend(record(5, START, &[Byte(16), Byte(2)]));
    for tenth in 0..=50u32 {
        let t = START + f64::from(tenth) * 0.1;
        log.extend(record(1, t, &quaternion(-90.0, 0.0)));
        let up = if tenth < 20 { 0 } else { 5_000 };
        let gps = [
            Long(0),
            Int(480_000_000),
            Int(20_000_000),
            Int(100_000 + up),
            Float(-2.0),
            Byte(if tenth == 0 { 0 } else { 3 }),
            Byte(1),
            Byte(9),
        ];
        log.extend(record(2, t, &gps));
        let sticks = [Float(1.0), Float(-0.5), Float(0.75), Float(0.0)];
        log.extend(record(3, t, &sticks));
        let pulse = if tenth < 20 { 900.0 } else { 1500.0 };
        let outputs = (0..16).map(|output| Float(if output < 4 { pulse } else { 900.0 }));
        let outputs: Vec<_> = [Int(8)].into_iter().chain(outputs).collect();
        log.extend(record(4, t, &outputs));
        let controls = [0.1, -0.2, 0.0, 0.6, 0.0, 0.0, 0.0, 0.0].map(Float);
        log.extend(record(6, t, &controls));
    }
    let flight = import(&log);
    assert_eq!(flight.start, None);
    near(&flight, Channel::Latitude, 3.0, 48.0);
    near(&flight, Channel::AltitudeMsl, 3.0, 105.0);
    // Above where it was first known: no home point is recorded
    near(&flight, Channel::HeightAboveTakeoff, 3.0, 5.0);
    near(&flight, Channel::VerticalSpeed, 3.0, 2.0);
    near(&flight, Channel::Attitude(Angle::Yaw), 3.0, 270.0);
    near(&flight, Channel::Stick(Stick::Pitch), 3.0, 1.0);
    near(&flight, Channel::Stick(Stick::Roll), 3.0, -0.5);
    near(&flight, Channel::Stick(Stick::Throttle), 3.0, 0.5);
    near(&flight, Channel::Motor(4, MotorChannel::Output), 3.0, 50.0);
    near(&flight, Channel::Motor(4, MotorChannel::Output), 1.0, 0.0);
    near(&flight, Channel::PidSum(Angle::Pitch), 3.0, -20.0);
    near(&flight, Channel::ThrottleOutput, 3.0, 60.0);
    assert_eq!(labels(&flight, Channel::FlightMode)[0].1, "Rattitude");
    assert_eq!(flight.meta.aircraft.airframe, Some(Airframe::Quad));
}

#[test]
fn a_flight_without_a_position_has_its_height_and_what_tunes_it() {
    let mut log = header();
    log.extend(topic(1, "vehicle_attitude", 0, "float[4] q;"));
    log.extend(topic(
        2,
        "vehicle_local_position",
        0,
        "float z;bool z_valid;",
    ));
    log.extend(topic(
        3,
        "vehicle_local_position_setpoint",
        0,
        "float z;float vz;",
    ));
    log.extend(topic(4, "vehicle_angular_velocity", 0, "float[3] xyz;"));
    log.extend(topic(
        5,
        "vehicle_rates_setpoint",
        0,
        "float roll;float pitch;float yaw;",
    ));
    log.extend(topic(6, "vehicle_torque_setpoint", 0, "float[3] xyz;"));
    log.extend(topic(
        7,
        "rate_ctrl_status",
        0,
        "float rollspeed_integ;float pitchspeed_integ;float yawspeed_integ;",
    ));
    log.extend(topic(
        8,
        "sensor_gyro_fifo",
        0,
        "uint64_t timestamp_sample;float dt;float scale;uint8_t samples;\
         int16_t[32] x;int16_t[32] y;int16_t[32] z;",
    ));
    log.extend(topic(
        9,
        "vehicle_imu_status",
        0,
        "uint32_t[3] accel_clipping;float[3] var_accel;",
    ));
    log.extend(topic(
        10,
        "vehicle_magnetometer",
        0,
        "float[3] magnetometer_ga;",
    ));
    log.extend(write(
        b'F',
        b"esc_report:uint64_t timestamp;int32_t esc_rpm;uint8_t actuator_function;",
    ));
    log.extend(topic(11, "esc_status", 0, "esc_report[8] esc;"));
    log.extend(topic(
        12,
        "distance_sensor",
        0,
        "float min_distance;float max_distance;float current_distance;uint8_t orientation;",
    ));
    let radians = |degrees: f64| Float(degrees.to_radians() as f32);
    for i in 0..=100u32 {
        let t = START + f64::from(i) * 0.01;
        log.extend(record(1, t, &quaternion(0.0, 0.0)));
        let z = if i < 50 { -0.2 } else { -1.7 };
        log.extend(record(2, t, &[Float(z), Byte(1)]));
        log.extend(record(3, t, &[Float(-2.2), Float(-0.5)]));
        log.extend(record(
            4,
            t,
            &[radians(10.0), radians(-20.0), radians(30.0)],
        ));
        log.extend(record(
            5,
            t,
            &[radians(11.0), radians(-21.0), radians(31.0)],
        ));
        log.extend(record(6, t, &[Float(0.1), Float(0.2), Float(-0.3)]));
        log.extend(record(7, t, &[Float(0.01), Float(0.02), Float(0.03)]));
        // Four records, a millisecond apart, the last one at the time of the batch
        let mut batch = vec![
            Long((t * 1e6).round() as u64),
            Float(1000.0),
            Float(0.001),
            Byte(4),
        ];
        for _axis in 0..3 {
            for n in 0..32u8 {
                batch.extend([Byte(if n < 4 { n * 10 } else { 99 }), Byte(0)]);
            }
        }
        log.extend(record(8, t, &batch));
        let imu = [Int(1), Int(2), Int(3), Float(4.0), Float(9.0), Float(16.0)];
        log.extend(record(9, t, &imu));
        log.extend(record(10, t, &[Float(0.3), Float(0.0), Float(-0.4)]));
        // The second controller drives the first motor, turning the other way
        let mut escs = Vec::new();
        for esc in 0..8 {
            escs.push(Long(0));
            escs.push(Int(if esc == 1 { -9000 } else { 0 }));
            escs.push(Byte(if esc == 1 { 101 } else { 0 }));
        }
        log.extend(record(11, t, &escs));
        let distance = if i == 50 { 60.0 } else { 1.5 };
        log.extend(record(
            12,
            t,
            &[Float(0.1), Float(50.0), Float(distance), Byte(25)],
        ));
    }
    let flight = import(&log);
    near(&flight, Channel::HeightAboveTakeoff, 0.9, 1.5);
    near(&flight, Channel::HeightSetpoint, 0.9, 2.0);
    near(&flight, Channel::VerticalSpeedSetpoint, 0.9, 0.5);
    near(&flight, Channel::Rate(Angle::Pitch), 0.5, -20.0);
    near(&flight, Channel::RateSetpoint(Angle::Yaw), 0.5, 31.0);
    near(&flight, Channel::PidSum(Angle::Yaw), 0.5, -30.0);
    near(&flight, Channel::Pid(Term::I, Angle::Pitch), 0.5, 2.0);
    near(&flight, Channel::Vibration(BodyAxis::Right), 0.5, 3.0);
    near(&flight, Channel::Clipping, 0.5, 6.0);
    near(&flight, Channel::MagneticField, 0.5, 500.0);
    near(&flight, Channel::Motor(1, MotorChannel::Rpm), 0.5, 9000.0);
    assert!(!flight.has(Channel::Motor(2, MotorChannel::Rpm)));
    let ground = flight.series(Channel::HeightAboveGroundMeasured).unwrap();
    assert!(ground.get(49) == 1.5 && ground.get(50).is_nan());
    let gyro = Channel::RateUnfiltered(Angle::Roll);
    near(&flight, gyro, 0.5, 0.03_f64.to_degrees());
    near(&flight, gyro, 0.499, 0.02_f64.to_degrees());
}

#[test]
fn an_aircraft_around_is_followed_by_its_address() {
    let mut log = log();
    let fields = "uint32_t icao_address;double lat;double lon;float altitude;float heading;\
                  float hor_velocity;uint16_t flags;";
    log.extend(topic(20, "transponder_report", 0, fields));
    let report = |t: f64, flags: u8| {
        let values = [
            Int(0x4b_1902),
            Double(48.01),
            Double(2.01),
            Float(400.0),
            Float(-std::f32::consts::FRAC_PI_2),
            Float(60.0),
            Byte(flags),
            Byte(0),
        ];
        record(20, START + t, &values)
    };
    log.extend(report(3.0, 1 | 2 | 4));
    // Without a position
    log.extend(report(4.0, 2));
    let flight = import(&log);
    let reports = flight.traffic();
    assert_eq!(reports.len(), 1);
    let aircraft = &reports[0].records[0];
    assert_eq!(aircraft.id, "4b1902");
    assert_eq!(aircraft.altitude_msl, Some(400.0));
    assert!((aircraft.heading.unwrap() - 270.0).abs() < 1e-3);
    assert_eq!(aircraft.horizontal_speed, None);
}

#[test]
fn a_log_is_told_by_its_first_bytes_and_an_encrypted_one_says_so() {
    let sniff = |head: &[u8]| Px4Importer.sniff("log.bin", head);
    assert_eq!(sniff(&header()), Confidence::Sure);
    assert_eq!(sniff(b"ULogEnc\x01"), Confidence::Sure);
    assert_eq!(sniff(b"ULog"), Confidence::No);
    let import = |bytes: &[u8]| {
        let error = Px4Importer.import(bytes, &ImportContext::default());
        error.unwrap_err().to_string()
    };
    assert!(import(b"ULogEnc\x01").contains("encrypted"));
    assert!(import(&header()).contains("no records"));
}

#[test]
fn a_message_is_told_without_its_module_nor_its_colors() {
    let said = |text| said_text(text);
    let ready = "[commander] \u{1b}[32mReady for takeoff!\u{1b}[0m";
    assert_eq!(said(ready), "Ready for takeoff!");
    assert_eq!(said("[logger] [logger] ./log/a.ulg"), "./log/a.ulg");
    assert_eq!(
        said("RTL: land at destination\t"),
        "RTL: land at destination"
    );
}

/// The GPS's altitude drifts by meters where the autopilot doesn't work a position out
#[test]
fn the_height_is_the_autopilots_where_only_the_gps_has_a_position() {
    let mut log = header();
    log.extend(topic(1, "vehicle_attitude", 0, "float[4] q;"));
    log.extend(topic(
        2,
        "vehicle_local_position",
        0,
        "float z;bool z_valid;",
    ));
    let gps = "double latitude_deg;double longitude_deg;double altitude_msl_m;uint8_t fix_type;";
    log.extend(topic(3, "sensor_gps", 0, gps));
    for i in 0..=100u32 {
        let t = START + f64::from(i) * 0.1;
        log.extend(record(1, t, &quaternion(0.0, 0.0)));
        log.extend(record(2, t, &[Float(-1.0), Byte(1)]));
        let drift = 60.0 - f64::from(i) * 0.05;
        let gps = [Double(48.0), Double(2.0), Double(drift), Byte(3)];
        log.extend(record(3, t, &gps));
    }
    let flight = import(&log);
    near(&flight, Channel::Latitude, 9.0, 48.0);
    near(&flight, Channel::AltitudeMsl, 9.0, 55.5);
    near(&flight, Channel::HeightAboveTakeoff, 9.0, 0.0);
}

#[test]
fn the_height_is_above_the_takeoff_wherever_the_autopilot_moves_its_home_point() {
    let mut log = header();
    log.extend(topic(1, "vehicle_attitude", 0, "float[4] q;"));
    log.extend(topic(
        2,
        "vehicle_global_position",
        0,
        "double lat;double lon;float alt;",
    ));
    log.extend(topic(
        3,
        "home_position",
        0,
        "float alt;float z;bool valid_alt;bool valid_lpos;",
    ));
    log.extend(topic(4, "vehicle_land_detected", 0, "bool landed;"));
    log.extend(topic(
        5,
        "vehicle_local_position_setpoint",
        0,
        "float z;float vz;",
    ));
    let landed = [
        (-1.0, 1),
        (5.0, 0),
        (30.0, 1),
        (32.0, 0),
        (33.0, 1),
        (50.0, 0),
    ];
    // Before the takeoff, with it, in the air, at the landing, and with the next takeoff
    let homes = [
        (-1.0, 99.0),
        (5.5, 100.0),
        (15.0, 103.0),
        (33.5, 94.0),
        (50.5, 95.0),
    ];
    for tenth in 0..=600u32 {
        let since = f64::from(tenth) * 0.1;
        let t = START + since;
        let due = |at: f64| since == 0.0 && at < 0.0 || (at - since).abs() < 0.05;
        for (_, down) in landed.iter().filter(|(at, _)| due(*at)) {
            log.extend(record(4, t, &[Byte(*down)]));
        }
        for (_, alt) in homes.iter().filter(|(at, _)| due(*at)) {
            let home = [Float(*alt), Float(100.0 - *alt), Byte(1), Byte(1)];
            log.extend(record(3, t, &home));
        }
        log.extend(record(1, t, &[1.0, 0.0, 0.0, 0.0].map(Float)));
        log.extend(record(2, t, &[Double(48.0), Double(2.0), Float(110.0)]));
        log.extend(record(5, t, &[Float(-10.0), Float(0.0)]));
    }
    let flight = import(&log);
    // What it asks for from the same level
    near(&flight, Channel::HeightSetpoint, 20.0, 10.0);
    near(&flight, Channel::HeightSetpoint, 55.0, 15.0);
    near(&flight, Channel::HeightAboveTakeoff, 1.0, 10.0);
    near(&flight, Channel::HeightAboveTakeoff, 10.0, 10.0);
    near(&flight, Channel::HeightAboveTakeoff, 20.0, 10.0);
    near(&flight, Channel::HeightAboveTakeoff, 40.0, 10.0);
    near(&flight, Channel::HeightAboveTakeoff, 55.0, 15.0);
}

#[test]
fn the_angles_asked_for_are_read_and_a_current_left_at_0_is_not() {
    // As the quaternion of the recent logs, or as the angles of the oldest
    for recent in [true, false] {
        let mut log = header();
        log.extend(topic(1, "vehicle_attitude", 0, "float[4] q;"));
        let fields = match recent {
            true => "float[4] q_d;",
            false => "float roll_body;float pitch_body;float yaw_body;",
        };
        log.extend(topic(2, "vehicle_attitude_setpoint", 0, fields));
        log.extend(topic(
            3,
            "battery_status",
            0,
            "float voltage_v;float current_a;float remaining;float discharged_mah;float capacity;\
             bool connected;",
        ));
        for i in 0..=20u32 {
            let t = START + f64::from(i) * 0.1;
            log.extend(record(1, t, &quaternion(-80.0, 5.0)));
            let asked = match recent {
                true => Vec::from(quaternion(-90.0, 10.0)),
                false => Vec::from([0.0f64, 10.0, -90.0].map(|v| Float(v.to_radians() as f32))),
            };
            log.extend(record(2, t, &asked));
            let battery = [16.0, 0.0, 0.5, 0.0, 5000.0].map(Float);
            let battery: Vec<_> = battery.into_iter().chain([Byte(1)]).collect();
            log.extend(record(3, t, &battery));
        }
        let flight = import(&log);
        near(&flight, Channel::Attitude(Angle::Pitch), 1.0, 5.0);
        near(&flight, Channel::AttitudeSetpoint(Angle::Pitch), 1.0, 10.0);
        near(&flight, Channel::AttitudeSetpoint(Angle::Yaw), 1.0, 270.0);
        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        near(&flight, battery(BatteryChannel::Voltage), 1.0, 16.0);
        assert!(!flight.has(battery(BatteryChannel::Current)));
        assert!(!flight.has(battery(BatteryChannel::RemainingCapacity)));
    }
}

#[test]
fn the_vibration_level_is_of_the_accelerometer_used_and_in_its_recent_unit() {
    for recent in [true, false] {
        let mut log = header();
        log.extend(topic(1, "vehicle_attitude", 0, "float[4] q;"));
        // The older logs have it in another unit, without the variance
        let fields = match recent {
            true => "uint32_t accel_device_id;float accel_vibration_metric;float[3] var_accel;",
            false => "uint32_t accel_device_id;float accel_vibration_metric;",
        };
        log.extend(topic(2, "vehicle_imu_status", 0, fields));
        log.extend(topic(3, "vehicle_imu_status", 1, fields));
        log.extend(topic(
            4,
            "sensors_status_imu",
            0,
            "uint32_t accel_device_id_primary;",
        ));
        for i in 0..=20u32 {
            let t = START + f64::from(i) * 0.1;
            log.extend(record(1, t, &quaternion(0.0, 0.0)));
            for (id, device, level) in [(2, 100, 20.0), (3, 200, 3.0)] {
                let mut status = vec![Int(device), Float(level)];
                if recent {
                    status.extend([4.0, 4.0, 4.0].map(Float));
                }
                log.extend(record(id, t, &status));
            }
            log.extend(record(4, t, &[Int(200)]));
        }
        let flight = import(&log);
        match recent {
            true => near(&flight, Channel::VibrationLevel, 1.0, 3.0),
            false => assert!(!flight.has(Channel::VibrationLevel)),
        }
    }
}

#[test]
fn the_position_and_speed_asked_for_the_gps_and_the_airspeed_are_read() {
    let mut log = header();
    log.extend(topic(1, "vehicle_attitude", 0, "float[4] q;"));
    log.extend(topic(
        2,
        "vehicle_local_position",
        0,
        "double ref_lat;double ref_lon;float z;bool z_valid;bool xy_global;",
    ));
    log.extend(topic(
        3,
        "vehicle_local_position_setpoint",
        0,
        "float x;float y;float z;float vx;float vy;float vz;",
    ));
    log.extend(topic(
        4,
        "vehicle_global_position",
        0,
        "double lat;double lon;float alt;",
    ));
    log.extend(topic(
        5,
        "sensor_gps",
        0,
        "float eph;float epv;int32_t jamming_indicator;uint8_t satellites_used;",
    ));
    log.extend(topic(
        6,
        "airspeed_validated",
        0,
        "float calibrated_airspeed_m_s;int8_t airspeed_source;",
    ));
    for i in 0..=20u32 {
        let t = START + f64::from(i) * 0.1;
        log.extend(record(1, t, &quaternion(0.0, 0.0)));
        let origin = [Double(60.0), Double(2.0), Float(-5.0), Byte(1), Byte(1)];
        log.extend(record(2, t, &origin));
        // As a plane flies, at the end: a point of its route, without a speed
        let speed = if i < 15 { 3.0 } else { f32::NAN };
        let asked = [30.0, 40.0, -5.0, speed, -4.0, 0.0].map(Float);
        log.extend(record(3, t, &asked));
        log.extend(record(4, t, &[Double(60.0), Double(2.0), Float(100.0)]));
        // Without a fix at first, then with one
        let off = if i < 5 { 4.29e6 } else { 0.5 };
        log.extend(record(5, t, &[Float(off), Float(off), Int(51), Byte(12)]));
        // Worked out from the wind at first, then measured
        let source = if i < 5 { 0 } else { 1 };
        log.extend(record(6, t, &[Float(15.0), Byte(source)]));
    }
    let flight = import(&log);
    let error = Channel::Derived(Derived::PositionError);
    let speed = Channel::Derived(Derived::HorizontalSpeedSetpoint);
    let asked = |channel| flight.value_at(channel, 1.0).unwrap();
    assert!((asked(error) - 50.0).abs() < 0.01, "{}", asked(error));
    assert!(asked(Channel::LongitudeSetpoint) > 2.0);
    let route = flight.value_at(error, 1.8);
    assert!(route.is_none_or(f64::is_nan), "{route:?}");
    near(&flight, speed, 1.0, 5.0);
    near(&flight, Channel::VelocitySetpoint(Axis::East), 1.0, -4.0);
    near(&flight, Channel::GnssHorizontalAccuracy, 1.0, 0.5);
    near(&flight, Channel::GnssJamming, 1.0, 20.0);
    near(&flight, Channel::Airspeed, 1.0, 15.0);
    for channel in [Channel::GnssVerticalAccuracy, Channel::Airspeed] {
        let early = flight.value_at(channel, 0.2);
        assert!(early.is_none_or(f64::is_nan), "{channel:?}: {early:?}");
    }
}
