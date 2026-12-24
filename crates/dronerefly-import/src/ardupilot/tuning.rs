//! The records a pilot tunes with: the rates of the gyro and those asked for (`RATE`), the terms
//! of the multicopter's PID controllers (`PIDR`, `PIDP`, `PIDY`, or a quadplane's `PIQ*`), the
//! outputs to the motors and the servos (`RCOU`), the speed of the motors (`ESC`) and the
//! accelerometer (`IMU`), each a stream at its own times.
//!
//! - The autopilot's axes are forward, right, down, as the specification's: roll right, nose up
//!   and clockwise are positive already.
//! - The gyro is the first IMU's, in radians a second, where it is logged more often than
//!   `RATE`, which is often logged ten times a second only: what the rates asked for are
//!   compared with, in the step response and the spectrum. `RATE`'s otherwise.
//! - The PID terms are fractions of the full output: in percent, times 100. Those of a plane's
//!   fixed-wing controllers are in another scale, and not read.
//! - Which output drives which motor is set by `SERVOn_FUNCTION`; a tricopter's motor 7 is the
//!   servo that turns its tail.
//! - A servo that never moves over the flight drives nothing.
//! - The height and the climb the autopilot asks for and the throttle it gives (`CTUN`): the
//!   heights in meters above home, the climbs in centimeters a second, the throttles from 0 to
//!   1. The throttle it allows (`MOTB`), from 0 to 1.
//! - The position and the speed it asks for (`PSCN`, `PSCE`): meters from the origin of its
//!   estimator (`ORGN`), and the speed its controller follows, a correction of the position in it.
//! - The batch sampler (`ISBH`, `ISBD`) logs the first gyro before its filters in bursts, a
//!   thousand records or more a second: the gyro unfiltered, for the spectrum. A header gives
//!   each burst's sensor, its first record's time, its rate and the divisor of its integers; its
//!   data follow, 32 records each. Bursts logged after the filters (`INS_LOG_BAT_OPT` 2) are
//!   left out.

use std::collections::BTreeMap;

use dronerefly_model::{Angle, Axis, BodyAxis, Channel, MotorChannel, Stream, Term};

use super::codes::Vehicle;
use super::{all, first, instance, number, Channels, Messages, Reading};
use crate::tracks::{offset, until_pauses};

pub(super) const PID: [&str; 5] = ["TimeUS", "P", "I", "D", "FF"];
pub(super) const OUTPUTS: [&str; 15] = [
    "TimeUS", "C1", "C2", "C3", "C4", "C5", "C6", "C7", "C8", "C9", "C10", "C11", "C12", "C13",
    "C14",
];

/// The functions of an output that drive motors 1 to 8, then 9 to 12
const MOTORS: [(f64, u8); 2] = [(33.0, 1), (82.0, 9)];
const MOTORS_EACH: [f64; 2] = [8.0, 4.0];
/// The frame class of a tricopter, whose "motor 7" is its tail's servo
const TRICOPTER: f64 = 7.0;
const TAIL_SERVO: f64 = 39.0;
/// The functions of an output that drive the throttle of a plane: neither a servo nor a motor
/// of a multicopter
const THROTTLES: [f64; 3] = [70.0, 73.0, 74.0];

impl Reading<'_> {
    pub(super) fn tuning(&self) -> Vec<Stream> {
        let mut streams = Vec::new();
        let imu = self.records("IMU", first);
        let rates = self.records("RATE", all);
        let count = |records: &Option<super::Records>| {
            records.as_ref().map_or(0, |r| r.field("TimeUS").len())
        };
        let gyro = imu
            .as_ref()
            .is_some_and(|imu| imu.field("GyrX").iter().any(|v| !v.is_nan()))
            && count(&imu) > count(&rates);
        if let Some(rates) = rates {
            let mut channels = Channels::default();
            for (angle, axis) in [(Angle::Roll, "R"), (Angle::Pitch, "P"), (Angle::Yaw, "Y")] {
                if !gyro {
                    channels.add(Channel::Rate(angle), rates.field(axis));
                }
                let setpoint = rates.field(&format!("{axis}Des"));
                channels.add(Channel::RateSetpoint(angle), setpoint);
            }
            streams.extend(channels.stream("rates", &rates));
        }

        let multicopter = match self.vehicle {
            Some(Vehicle::Copter) => Some("PID"),
            Some(Vehicle::Plane) => Some("PIQ"),
            _ => None,
        };
        for (angle, axis) in [(Angle::Roll, "R"), (Angle::Pitch, "P"), (Angle::Yaw, "Y")] {
            let name = multicopter.map(|prefix| format!("{prefix}{axis}"));
            let Some(records) = name.as_deref().and_then(|name| self.records(name, all)) else {
                continue;
            };
            let mut channels = Channels::default();
            for (term, field) in [
                (Term::P, "P"),
                (Term::I, "I"),
                (Term::D, "D"),
                (Term::F, "FF"),
            ] {
                let percent = records.field(field).into_iter().map(|v| v * 100.0);
                channels.add(Channel::Pid(term, angle), percent.collect());
            }
            let name = format!("pid_{}", format!("{angle:?}").to_lowercase());
            streams.extend(channels.stream(&name, &records));
        }

        if let Some(outputs) = self.records("RCOU", all) {
            let mut channels = Channels::default();
            for output in 1..OUTPUTS.len() as u8 {
                let pulses = outputs.field(&format!("C{output}"));
                if pulses.iter().all(|pwm| pwm.is_nan()) {
                    continue;
                }
                let function = self.parameter_value(&format!("SERVO{output}_FUNCTION"));
                let tail = self.tricopter() && function == Some(TAIL_SERVO);
                if let Some(motor) = function.filter(|_| !tail).and_then(motor) {
                    let (low, high) = self.motor_range();
                    let percent = pulses
                        .into_iter()
                        .map(|pwm| ((pwm - low) / (high - low) * 100.0).clamp(0.0, 100.0));
                    channels.add(
                        Channel::Motor(motor, MotorChannel::Output),
                        percent.collect(),
                    );
                } else if function.is_some_and(|f| f > 0.0 && !THROTTLES.contains(&f)) {
                    let servo = |name: &str, default: f64| {
                        self.parameter_value(&format!("SERVO{output}_{name}"))
                            .unwrap_or(default)
                    };
                    let (min, trim, max) = (
                        servo("MIN", 1100.0),
                        servo("TRIM", 1500.0),
                        servo("MAX", 1900.0),
                    );
                    if !(min < trim && trim < max) {
                        continue;
                    }
                    let reversed = servo("REVERSED", 0.0) > 0.0;
                    let values = pulses.into_iter().map(|pwm| {
                        let value = match pwm >= trim {
                            true => (pwm - trim) / (max - trim),
                            false => (pwm - trim) / (trim - min),
                        };
                        let value = if reversed { -value } else { value };
                        value.clamp(-1.0, 1.0)
                    });
                    let values: Vec<f64> = values.collect();
                    let moves = values.iter().any(|v| !v.is_nan() && *v != values[0]);
                    if moves {
                        channels.add(Channel::Servo(output), values);
                    }
                }
            }
            streams.extend(channels.stream("outputs", &outputs));
        }

        // A stream per controller, numbered as the outputs
        let esc = self.get("ESC");
        let mut instances: Vec<i64> = esc
            .map(|esc| (0..esc.len()).map(|row| instance(esc, row)).collect())
            .unwrap_or_default();
        instances.sort_unstable();
        instances.dedup();
        for index in instances {
            let Some(records) = self.records("ESC", |m: &Messages, row| instance(m, row) == index)
            else {
                continue;
            };
            let output = index + 1;
            let function = self.parameter_value(&format!("SERVO{output}_FUNCTION"));
            let Some(motor) = function.and_then(motor).or(u8::try_from(output).ok()) else {
                continue;
            };
            let mut channels = Channels::default();
            channels.add(
                Channel::Motor(motor, MotorChannel::Rpm),
                records.field("RPM"),
            );
            streams.extend(channels.stream(&format!("esc_{output}"), &records));
        }

        if let Some(control) = self.records("CTUN", all) {
            let mut channels = Channels::default();
            channels.add(Channel::HeightSetpoint, control.field("DAlt"));
            let per_second = |field| control.field(field).into_iter().map(|v| v / 100.0);
            channels.add(Channel::VerticalSpeedSetpoint, per_second("DCRt").collect());
            let percent = |field| control.field(field).into_iter().map(|v| v * 100.0);
            channels.add(Channel::ThrottleOutput, percent("ThO").collect());
            channels.add(Channel::HoverThrottle, percent("ThH").collect());
            streams.extend(channels.stream("control", &control));
        }
        // Where the autopilot wants the aircraft and how fast, along the north then the east, a
        // record of each at the same moment: meters from the origin of its estimator
        if let Some(north) = self.records("PSCN", all) {
            const SAME: f64 = 0.02;
            let beside = |field| {
                let east = self.track("PSCE", field, all);
                let near = north.t.iter().map(|&t| {
                    let after = east.partition_point(|(at, _)| *at < t);
                    let around = [after.checked_sub(1), Some(after)].into_iter().flatten();
                    let around = around.filter_map(|i| east.get(i));
                    let near = around.min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs()));
                    near.filter(|(at, _)| (at - t).abs() < SAME)
                        .map_or(f64::NAN, |(_, value)| *value)
                });
                near.collect::<Vec<f64>>()
            };
            let origin = |m: &Messages, row| {
                number(m, "Type", row) == 0.0
                    && (number(m, "Lat", row) != 0.0 || number(m, "Lng", row) != 0.0)
            };
            let held = |field| north.held(&self.track("ORGN", field, origin)).into_iter();
            let to = north.field("TPN").into_iter().zip(beside("TPE"));
            let (latitude, longitude) = (held("Lat").zip(held("Lng")).zip(to))
                .map(|((lat, lon), (north, east))| offset([lat, lon], north, east).into())
                .unzip();
            let mut channels = Channels::default();
            for (channel, values) in [
                (Channel::LatitudeSetpoint, latitude),
                (Channel::LongitudeSetpoint, longitude),
                (Channel::VelocitySetpoint(Axis::North), north.field("TVN")),
                (Channel::VelocitySetpoint(Axis::East), beside("TVE")),
            ] {
                channels.add(channel, until_pauses(&north.t, values));
            }
            streams.extend(channels.stream("setpoint", &north));
        }
        if let Some(motors) = self.records("MOTB", all) {
            let mut channels = Channels::default();
            let percent = motors.field("ThLimit").into_iter().map(|v| v * 100.0);
            channels.add(Channel::ThrottleLimit, percent.collect());
            streams.extend(channels.stream("motors", &motors));
        }

        if let Some(stream) = self.batches() {
            streams.push(stream);
        }

        // Of the first accelerometer, forward, right, down; and its gyro, in degrees a second
        if let Some(imu) = imu {
            let mut channels = Channels::default();
            if gyro {
                for (angle, axis) in [
                    (Angle::Roll, "GyrX"),
                    (Angle::Pitch, "GyrY"),
                    (Angle::Yaw, "GyrZ"),
                ] {
                    let degrees = imu.field(axis).into_iter().map(f64::to_degrees);
                    channels.add(Channel::Rate(angle), degrees.collect());
                }
            }
            channels.add(Channel::Acceleration(BodyAxis::Front), imu.field("AccX"));
            channels.add(Channel::Acceleration(BodyAxis::Right), imu.field("AccY"));
            let up = imu.field("AccZ").into_iter().map(|a| -a).collect();
            channels.add(Channel::Acceleration(BodyAxis::Up), up);
            streams.extend(channels.stream("imu", &imu));
        }
        streams
    }

    fn tricopter(&self) -> bool {
        let class = match self.vehicle {
            Some(Vehicle::Plane) => "Q_FRAME_CLASS",
            _ => "FRAME_CLASS",
        };
        self.parameter_value(class) == Some(TRICOPTER)
    }

    /// The bursts of the first gyro before its filters, in degrees a second
    fn batches(&self) -> Option<Stream> {
        const GYRO: f64 = 1.0;
        const PER_RECORD: usize = 32;
        let filtered = self.parameter_value("INS_LOG_BAT_OPT").unwrap_or(0.0) as i64 & 2 != 0;
        let (headers, data) = (self.get("ISBH")?, self.get("ISBD")?);
        if filtered {
            return None;
        }
        let header = |field: &str, row: usize| super::number(headers, field, row);
        let datum = |field: &str, row: usize| super::number(data, field, row);
        let header_times = headers.times()?;
        let data_times = data.times()?;
        // The rows of each burst's data: of the last header of its number before them, both
        // gone through in the order of their times
        let by_time = |times: &[f64]| {
            let mut order: Vec<usize> = (0..times.len()).collect();
            order.sort_by(|a, b| times[*a].total_cmp(&times[*b]));
            order
        };
        let (heads, rows) = (by_time(&header_times), by_time(&data_times));
        let mut bursts: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut last: BTreeMap<i64, usize> = BTreeMap::new();
        let mut next = heads.iter().peekable();
        for row in rows {
            while let Some(&&head) = next
                .peek()
                .filter(|&&&h| header_times[h] <= data_times[row])
            {
                last.insert(header("N", head) as i64, head);
                next.next();
            }
            if let Some(&owner) = last.get(&(datum("N", row) as i64)) {
                bursts.entry(owner).or_default().push(row);
            }
        }
        // The columns of the integers, looked up once: of each axis, 32 a record
        let columns: Vec<[&[f64]; 3]> = (0..PER_RECORD)
            .map(|i| {
                ["x", "y", "z"].map(|axis| data.numbers(&format!("{axis}[{i}]")).unwrap_or(&[]))
            })
            .collect();
        let mut records: Vec<(f64, [f64; 3])> = Vec::new();
        for (head, mut rows) in bursts {
            let first = header("instance", head) == 0.0;
            let (mul, rate) = (header("mul", head), header("smp_rate", head));
            let usable = mul > 0.0 && rate > 0.0;
            if header("type", head) != GYRO || !first || !usable {
                continue;
            }
            rows.sort_by(|a, b| datum("seqno", *a).total_cmp(&datum("seqno", *b)));
            let start = header("SampleUS", head);
            let count = header("smp_cnt", head) as usize;
            for (k, (row, i)) in rows
                .iter()
                .flat_map(|&row| (0..PER_RECORD).map(move |i| (row, i)))
                .take(count)
                .enumerate()
            {
                let at = self.seconds(start + k as f64 / rate * 1e6);
                let value =
                    |column: &[f64]| column.get(row).map_or(f64::NAN, |v| (v / mul).to_degrees());
                records.push((at, columns[i].map(value)));
            }
        }
        records.retain(|(t, _)| (0.0..=self.end).contains(t));
        records.sort_by(|a, b| a.0.total_cmp(&b.0));
        records.dedup_by(|a, b| a.0 <= b.0);
        if records.is_empty() {
            return None;
        }
        let t = records.iter().map(|(t, _)| *t).collect();
        let mut channels = BTreeMap::new();
        for (axis, angle) in [Angle::Roll, Angle::Pitch, Angle::Yaw]
            .into_iter()
            .enumerate()
        {
            let values = records.iter().map(|(_, v)| v[axis]).collect();
            crate::table::insert(&mut channels, Channel::RateUnfiltered(angle), Some(values));
        }
        Some(Stream::sampled("gyro_batches", t, channels))
    }

    fn parameter_value(&self, name: &str) -> Option<f64> {
        self.parameters.get(name).copied()
    }

    /// The pulses of a motor stopped and at full: those set for the motors, else the
    /// throttle's of the remote
    fn motor_range(&self) -> (f64, f64) {
        let prefix = match self.vehicle {
            Some(Vehicle::Plane) => "Q_M_",
            _ => "MOT_",
        };
        let set = |name: &str| {
            self.parameter_value(&format!("{prefix}{name}"))
                .filter(|v| *v > 0.0)
        };
        match (set("PWM_MIN"), set("PWM_MAX")) {
            (Some(low), Some(high)) if low < high => (low, high),
            _ => (
                self.parameter_value("RC3_MIN").unwrap_or(1100.0),
                self.parameter_value("RC3_MAX").unwrap_or(1900.0),
            ),
        }
    }
}

/// The motor an output's function drives
fn motor(function: f64) -> Option<u8> {
    MOTORS
        .into_iter()
        .zip(MOTORS_EACH)
        .find(|((first, _), each)| (*first..*first + each).contains(&function))
        .map(|((first, motor), _)| motor + (function - first) as u8)
}
