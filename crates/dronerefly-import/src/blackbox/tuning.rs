//! The fields of the main frames a pilot tunes with: the gyro, the setpoints, the terms of the PID
//! controllers, the motors, the servos and the accelerometer, as channels of the specification.
//!
//! - The axes of Betaflight and INAV are forward, left, up: the pitch and the yaw are turned so
//!   that the nose up and clockwise are positive, as for the attitude.
//! - The terms of the PID controllers are in percent of the full output: Betaflight's in a scale
//!   where 1000 is the full output, over 10; INAV's in microseconds of the motors' command, over
//!   the range of the motors.
//! - The motors are over the range of their protocol: DShot's 48 to 2047, else the throttle's of
//!   the header.

use dronerefly_model::{
    Angle, BodyAxis, Channel, Filter, FilterInput, FilterKind, FilterShape, MotorChannel, Term,
    Tuning,
};

use super::codes::Firmware;
use super::decode::Header;

/// Meters per second squared of one g
const G: f64 = 9.80665;
/// The highest command of DShot; its lowest, 48, is the motor stopped
const DSHOT_HIGHEST: f64 = 2047.0;
const DSHOT_LOWEST: f64 = 48.0;
/// Betaflight's debug mode of the gyro before its filters, the same number since 3.4
const GYRO_SCALED: &str = "6";

const AXES: [Angle; 3] = [Angle::Roll, Angle::Pitch, Angle::Yaw];
/// Forward, left, up turned forward, right, down
const SIGNS: [f64; 3] = [1.0, -1.0, -1.0];

/// A field kept as a channel: its index in the main frames, and how its value becomes the
/// channel's
pub(super) struct Kept {
    pub(super) channel: Channel,
    pub(super) field: usize,
    offset: f64,
    scale: f64,
    range: Option<(f64, f64)>,
}

impl Kept {
    pub(super) fn value(&self, raw: f64) -> f64 {
        let value = (raw + self.offset) * self.scale;
        match self.range {
            Some((low, high)) => value.clamp(low, high),
            None => value,
        }
    }
}

/// The fields of tuning the main frames have
pub(super) fn fields(header: &Header, firmware: Firmware) -> Vec<Kept> {
    let main = &header.main;
    let number = |name: &str| header.get(name)?.trim().parse::<f64>().ok();
    let mut kept = Vec::new();
    let mut keep = |name: String, channel, offset, scale, range| {
        if let Some(field) = main.index(&name) {
            kept.push(Kept {
                channel,
                field,
                offset,
                scale,
                range,
            });
        }
    };
    // Degrees a second of the gyro's unit
    let gyro_scale = header
        .get("gyro_scale")
        .or(header.get("gyro.scale"))
        .and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok())
        .map_or(1.0, |bits| f64::from(f32::from_bits(bits)));
    let gyro_scaled = matches!(firmware, Firmware::Betaflight(major, minor, _) if (major, minor) >= (3, 4))
        && header.get("debug_mode").map(str::trim) == Some(GYRO_SCALED);
    let setpoint = match firmware {
        Firmware::Inav(_) => "axisRate",
        _ => "setpoint",
    };
    let motors = motor_range(header);
    let pid_scale = pid_scale(firmware, motors);
    for (i, angle) in AXES.into_iter().enumerate() {
        let sign = SIGNS[i];
        keep(
            format!("gyroADC[{i}]"),
            Channel::Rate(angle),
            0.0,
            sign * gyro_scale,
            None,
        );
        keep(
            format!("{setpoint}[{i}]"),
            Channel::RateSetpoint(angle),
            0.0,
            sign,
            None,
        );
        let unfiltered = Channel::RateUnfiltered(angle);
        match main.index(&format!("gyroUnfilt[{i}]")) {
            Some(_) => keep(
                format!("gyroUnfilt[{i}]"),
                unfiltered,
                0.0,
                sign * gyro_scale,
                None,
            ),
            // In degrees a second
            None if gyro_scaled => keep(format!("debug[{i}]"), unfiltered, 0.0, sign, None),
            None => {}
        }
        for (term, name) in [
            (Term::P, "axisP"),
            (Term::I, "axisI"),
            (Term::D, "axisD"),
            (Term::F, "axisF"),
            (Term::S, "axisS"),
        ] {
            keep(
                format!("{name}[{i}]"),
                Channel::Pid(term, angle),
                0.0,
                sign * pid_scale,
                None,
            );
        }
    }
    // In g of the header
    if let Some(one_g) = number("acc_1G").filter(|g| *g > 0.0) {
        let axes = [BodyAxis::Front, BodyAxis::Right, BodyAxis::Up];
        for (i, (axis, sign)) in axes.into_iter().zip([1.0, -1.0, 1.0]).enumerate() {
            let channel = Channel::Acceleration(axis);
            keep(
                format!("accSmooth[{i}]"),
                channel,
                0.0,
                sign * G / one_g,
                None,
            );
        }
    }
    if let Some((low, high)) = motors {
        for i in 0..8u8 {
            let channel = Channel::Motor(i + 1, MotorChannel::Output);
            let range = Some((0.0, 100.0));
            keep(
                format!("motor[{i}]"),
                channel,
                -low,
                100.0 / (high - low),
                range,
            );
        }
    }
    // Electrical revolutions a minute, in hundreds, of motors of so many poles
    if let Some(poles) = number("motor_poles").filter(|poles| *poles > 0.0) {
        for i in 0..8u8 {
            let channel = Channel::Motor(i + 1, MotorChannel::Rpm);
            keep(format!("eRPM[{i}]"), channel, 0.0, 200.0 / poles, None);
        }
    }
    // Pulses of 1000 to 2000 microseconds
    for i in 0..16u8 {
        let channel = Channel::Servo(i + 1);
        keep(
            format!("servo[{i}]"),
            channel,
            -1500.0,
            1.0 / 500.0,
            Some((-1.0, 1.0)),
        );
    }
    kept
}

/// Percent of the full output of a PID term's unit
fn pid_scale(firmware: Firmware, motors: Option<(f64, f64)>) -> f64 {
    match (firmware, motors) {
        (Firmware::Inav(_), Some((low, high))) => 100.0 / (high - low),
        _ => 0.1,
    }
}

/// The limits of the sum of the PID terms, in percent, as the header sets them
pub(super) fn limits(header: &Header, firmware: Firmware) -> Option<Tuning> {
    let scale = pid_scale(firmware, motor_range(header));
    let limit = |names: [&str; 2]| {
        let value = names.iter().find_map(|name| header.get(name))?;
        let value = value.trim().parse::<f64>().ok().filter(|v| *v > 0.0)?;
        Some(value * scale)
    };
    let tuning = Tuning {
        pid_sum_limit: limit(["pidsum_limit", "pidSumLimit"]),
        pid_sum_limit_yaw: limit(["pidsum_limit_yaw", "pidSumLimitYaw"]),
        filters: filters(header),
    };
    (tuning != Tuning::default()).then_some(tuning)
}

/// The filters of the gyro and of the D term the header sets, by the names of Betaflight 4.3 and
/// later, of Betaflight before, and of INAV: those off, at 0, left out
fn filters(header: &Header) -> Vec<Filter> {
    let numbers = |names: &[&str]| -> Vec<f64> {
        let value = names.iter().find_map(|name| header.get(name));
        let parts = value.map_or(Vec::new(), |v| {
            v.split(',')
                .filter_map(|p| p.trim().parse::<f64>().ok())
                .collect()
        });
        parts
    };
    let number = |names: &[&str]| numbers(names).first().copied().filter(|v| *v > 0.0);
    let filter = |input, kind, hz| Filter {
        input,
        kind,
        hz,
        max_hz: None,
        expo: None,
        harmonics: None,
        cutoff_hz: None,
        shape: None,
    };
    // How a lowpass is made: 0 is a first order, so not left out
    let shape = |names: &[String]| {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        numbers(&names)
            .first()
            .copied()
            .and_then(FilterShape::of_setting)
    };
    let expo = number(&["dyn_lpf_curve_expo"]);
    let mut filters = Vec::new();
    for (input, prefix, old, old_types) in [
        (
            FilterInput::Gyro,
            "gyro",
            "gyro_lowpass",
            ["gyro_soft_type", "gyro_soft2_type"],
        ),
        (
            FilterInput::DTerm,
            "dterm",
            "dterm_lowpass",
            ["dterm_filter_type", "dterm_filter2_type"],
        ),
    ] {
        let first_shape = shape(&[
            format!("{prefix}_lpf1_type"),
            old_types[0].to_owned(),
            format!("{prefix}_lpf_type"),
        ]);
        let second_shape = shape(&[format!("{prefix}_lpf2_type"), old_types[1].to_owned()]);
        let mark = |filters: &mut Vec<Filter>, shape| {
            if let Some(last) = filters.last_mut() {
                last.shape = shape;
            }
        };
        // The first lowpass follows the throttle where its lowest is set, else stays put
        let dynamic = numbers(&[&format!("{prefix}_lpf1_dyn_hz"), &format!("{old}_dyn_hz")]);
        match dynamic[..] {
            [low, high, ..] if low > 0.0 && high > low => filters.push(Filter {
                max_hz: Some(high),
                expo,
                ..filter(input, FilterKind::Lowpass, low)
            }),
            _ => {
                let names = [
                    format!("{prefix}_lpf1_static_hz"),
                    format!("{old}_hz"),
                    format!("{prefix}_lpf_hz"),
                ];
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                if let Some(hz) = number(&names) {
                    filters.push(filter(input, FilterKind::Lowpass, hz));
                }
            }
        }
        if filters.last().is_some_and(|f| f.input == input) {
            mark(&mut filters, first_shape);
        }
        let second = [
            format!("{prefix}_lpf2_static_hz"),
            format!("{old}2_hz"),
            format!("{prefix}_lpf2_hz"),
        ];
        let second: Vec<&str> = second.iter().map(String::as_str).collect();
        if let Some(hz) = number(&second) {
            filters.push(filter(input, FilterKind::Lowpass, hz));
            mark(&mut filters, second_shape);
        }
        // Each notch's centre, and the low edge of its band beside it
        let cutoffs = numbers(&[&format!("{prefix}_notch_cutoff")]);
        for (k, hz) in numbers(&[&format!("{prefix}_notch_hz")])
            .into_iter()
            .enumerate()
        {
            if hz > 0.0 {
                let cutoff = cutoffs.get(k).copied().filter(|c| *c > 0.0 && *c < hz);
                filters.push(Filter {
                    cutoff_hz: cutoff,
                    ..filter(input, FilterKind::Notch, hz)
                });
            }
        }
    }
    // The yaw's own lowpass, on its PID terms
    if let Some(hz) = number(&["yaw_lowpass_hz", "yaw_lpf_hz"]) {
        filters.push(filter(FilterInput::Yaw, FilterKind::Lowpass, hz));
    }
    // The dynamic notches, on the gyro: INAV's header doesn't tell whether its own is on, and
    // a filter not sure to be there isn't drawn
    if numbers(&["dyn_notch_count"]).first() != Some(&0.0) {
        let low = number(&["dyn_notch_min_hz"]);
        if let Some(low) = low {
            filters.push(Filter {
                max_hz: number(&["dyn_notch_max_hz"]),
                ..filter(FilterInput::Gyro, FilterKind::DynamicNotch, low)
            });
        }
    }
    // On the motors' frequencies, where the ESCs tell them: Betaflight's from 4.3, then before,
    // then INAV's
    let harmonics = number(&["rpm_filter_harmonics", "gyro_rpm_notch_harmonics"]).or_else(|| {
        (number(&["rpm_gyro_filter_enabled"]).is_some())
            .then(|| number(&["rpm_gyro_harmonics"]))
            .flatten()
    });
    if let Some(harmonics) = harmonics {
        let low = number(&["rpm_filter_min_hz", "gyro_rpm_notch_min", "rpm_gyro_min_hz"]);
        filters.push(Filter {
            harmonics: Some(harmonics as u32),
            ..filter(
                FilterInput::Gyro,
                FilterKind::MotorNotch,
                low.unwrap_or(0.0),
            )
        });
    }
    filters
}

/// The commands of a motor stopped and at full, as the header gives them: DShot's whole range,
/// else the throttle's
fn motor_range(header: &Header) -> Option<(f64, f64)> {
    let pair = |name: &str| {
        let value = header.get(name)?;
        let (low, high) = value.split_once(',')?;
        Some((
            low.trim().parse::<f64>().ok()?,
            high.trim().parse::<f64>().ok()?,
        ))
    };
    let number = |name: &str| header.get(name)?.trim().parse::<f64>().ok();
    let (low, high) = match pair("motorOutput") {
        Some((_, high)) if high == DSHOT_HIGHEST => (DSHOT_LOWEST, DSHOT_HIGHEST),
        Some(range) => range,
        None => (number("minthrottle")?, number("maxthrottle")?),
    };
    (high > low).then_some((low, high))
}
