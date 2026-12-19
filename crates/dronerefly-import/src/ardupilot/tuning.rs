//! The records a pilot tunes with: the rates of the gyro and those asked for (`RATE`), the terms
//! of the multicopter's PID controllers (`PIDR`, `PIDP`, `PIDY`, or a quadplane's `PIQ*`), the
//! outputs to the motors and the servos (`RCOU`), the speed of the motors (`ESC`) and the
//! accelerometer (`IMU`), each a stream at its own times.
//!
//! - The autopilot's axes are forward, right, down, as the specification's: roll right, nose up
//!   and clockwise are positive already.
//! - The PID terms are fractions of the full output: in percent, times 100. Those of a plane's
//!   fixed-wing controllers are in another scale, and not read.
//! - Which output drives which motor is set by `SERVOn_FUNCTION`; a tricopter's motor 7 is the
//!   servo that turns its tail.
//! - A servo that never moves over the flight drives nothing.

use dronerefly_model::{Angle, BodyAxis, Channel, MotorChannel, Stream, Term};

use super::codes::Vehicle;
use super::{all, first, instance, Channels, Flight, Messages};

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

impl Flight<'_> {
    pub(super) fn tuning(&self) -> Vec<Stream> {
        let mut streams = Vec::new();
        if let Some(rates) = self.records("RATE", all) {
            let mut channels = Channels::default();
            for (angle, axis) in [(Angle::Roll, "R"), (Angle::Pitch, "P"), (Angle::Yaw, "Y")] {
                channels.add(Channel::Rate(angle), rates.field(axis));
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

        // Of the first accelerometer, forward, right, down
        if let Some(imu) = self.records("IMU", first) {
            let mut channels = Channels::default();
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
