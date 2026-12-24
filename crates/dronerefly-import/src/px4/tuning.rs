//! The topics a pilot tunes with: the rates of the gyro and those asked for, what the rate
//! controller gives, the outputs to the motors and the servos, the speed of the motors, the
//! accelerometer, the height, the climb and the throttle.
//!
//! - The gyro is the one the controller flies with (`vehicle_angular_velocity`), or the average
//!   of the sensor (`sensor_combined`) where it is logged more often.
//! - The rate controller logs its integral term and the torque it asks for, the sum of its terms
//!   but for a limit: fractions of the full output, in percent times 100. It doesn't log its
//!   other terms.
//! - The motors and the servos are numbered by their function since the version 1.13. Before, the
//!   motors are the first outputs, in pulses.
//! - A servo that never moves over the flight drives nothing.
//! - The gyro before its filters is logged when set, by its batches (`sensor_gyro_fifo`) or by
//!   record (`sensor_gyro`): a thousand records or more a second, for the spectrum.

use std::collections::BTreeMap;

use dronerefly_model::{Airframe, Angle, Axis, BodyAxis, Channel, MotorChannel, Stream, Term};

use super::codes::Vehicle;
use super::{measured, moves, Reading, Records};
use crate::tracks::{offset, until_pauses};

const ANGLES: [Angle; 3] = [Angle::Roll, Angle::Pitch, Angle::Yaw];
/// The motors and the servos a log has room for
const MOTORS: u8 = 12;
const SERVOS: u8 = 8;
const ESCS: u8 = 8;
/// The function of an output that drives the first motor
const FIRST_MOTOR: f64 = 101.0;
/// The records a batch of the gyro has room for
const BATCH: usize = 32;

impl<'a> Reading<'a> {
    pub(super) fn tuning(&self) -> Vec<Stream> {
        let mut streams = Vec::new();
        let sensor = self.records("sensor_combined");
        let rates = self.records("vehicle_angular_velocity");
        let count = |records: &Option<Records>| records.as_ref().map_or(0, |r| r.t.len());
        let from_sensor = count(&sensor) > count(&rates);
        if let Some(rates) = rates.as_ref().filter(|_| !from_sensor) {
            streams.extend(rates.stream("rates", degrees(rates.axes("xyz"), Channel::Rate)));
        }
        if let Some(asked) = self.records("vehicle_rates_setpoint") {
            let axes = ["roll", "pitch", "yaw"].map(|axis| asked.field(axis));
            streams.extend(asked.stream("rates_setpoint", degrees(axes, Channel::RateSetpoint)));
        }
        streams.extend(self.controller());
        streams.extend(self.motors());
        streams.extend(self.servos());
        streams.extend(self.speeds());
        streams.extend(self.control());
        streams.extend(self.unfiltered(count(&sensor).max(count(&rates))));

        // Forward, right, down; and its gyro
        let imu = sensor.map(|sensor| ("imu", sensor.axes("accelerometer_m_s2"), sensor));
        let imu = imu.or_else(|| {
            let imu = self.records("vehicle_acceleration")?;
            Some(("acceleration", imu.axes("xyz"), imu))
        });
        if let Some((name, [front, right, down], imu)) = imu {
            let mut channels = Vec::new();
            if from_sensor {
                channels.extend(degrees(imu.axes("gyro_rad"), Channel::Rate));
            }
            let up = down.into_iter().map(|a| -a).collect();
            channels.extend([
                (Channel::Acceleration(BodyAxis::Front), front),
                (Channel::Acceleration(BodyAxis::Right), right),
                (Channel::Acceleration(BodyAxis::Up), up),
            ]);
            streams.extend(imu.stream(name, channels));
        }
        streams
    }

    /// The integral terms of the rate controller and the torque it asks for: the terms alone
    /// would be taken for the whole of what it gives
    fn controller(&self) -> Vec<Stream> {
        let sum = self.records("vehicle_torque_setpoint");
        let sum = sum.map(|sum| (sum.axes("xyz"), sum));
        let sum = sum.or_else(|| {
            let sum = self.records("actuator_controls_0")?;
            Some((sum.axes("control"), sum))
        });
        let Some((torque, sum)) = sum else {
            return Vec::new();
        };
        let percent = |values: Vec<f64>| values.into_iter().map(|v| v * 100.0).collect();
        let channels = ANGLES.into_iter().zip(torque);
        let channels = channels.map(|(angle, values)| (Channel::PidSum(angle), percent(values)));
        let mut streams: Vec<Stream> = sum.stream("torque", channels).into_iter().collect();
        if let Some(terms) = self.records("rate_ctrl_status") {
            let fields = ["rollspeed_integ", "pitchspeed_integ", "yawspeed_integ"];
            let channels = ANGLES
                .into_iter()
                .zip(fields)
                .map(|(angle, field)| (Channel::Pid(Term::I, angle), percent(terms.field(field))));
            streams.extend(terms.stream("pid", channels));
        }
        streams
    }

    /// What each motor is asked for
    fn motors(&self) -> Option<Stream> {
        let output = |motor| Channel::Motor(motor, MotorChannel::Output);
        if let Some(motors) = self.records("actuator_motors") {
            let channels = (1..=MOTORS).filter_map(|motor| {
                let values = motors.field(&format!("control[{}]", motor - 1));
                // Stopped while disarmed, when it isn't asked for anything
                let there = values.iter().any(|v| v.is_finite());
                let percent = |v: f64| match v.is_nan() {
                    true => 0.0,
                    false => (v * 100.0).clamp(0.0, 100.0),
                };
                there.then(|| (output(motor), values.into_iter().map(percent).collect()))
            });
            return motors.stream("motors", channels.collect::<Vec<_>>());
        }
        // The digital protocol's outputs have another range
        let digital = self.setting("DSHOT_CONFIG").is_some_and(|set| set > 0.0);
        let count = match self.airframe()? {
            Airframe::Quad => 4,
            Airframe::Hexa => 6,
            Airframe::Octo | Airframe::OctoQuad => 8,
            Airframe::Wing => return None,
        };
        if digital {
            return None;
        }
        let set = |names: [&str; 2], default: f64| {
            let set = names.into_iter().find_map(|name| self.setting(name));
            set.filter(|pulse| *pulse > 0.0).unwrap_or(default)
        };
        let low = set(["PWM_MAIN_MIN", "PWM_MIN"], 1000.0);
        let high = set(["PWM_MAIN_MAX", "PWM_MAX"], 2000.0);
        if low >= high {
            return None;
        }
        // The outputs of a board can be in two topics: the one where all the motors move
        let instances = self.instances("actuator_outputs").into_iter();
        let mut boards = instances.filter_map(|instance| {
            let records = self.within(self.topic("actuator_outputs", instance)?)?;
            let pulses: Vec<Vec<f64>> = (0..count)
                .map(|motor| records.field(&format!("output[{motor}]")))
                .collect();
            let driven = |pulses: &Vec<f64>| {
                moves(pulses)
                    && pulses.iter().all(|v| v.is_nan() || *v <= 2500.0)
                    && pulses.iter().any(|v| *v > low)
            };
            pulses.iter().all(driven).then_some((records, pulses))
        });
        let (records, pulses) = boards.next()?;
        let channels = (1..).zip(pulses).map(|(motor, pulses)| {
            let percent = |v: f64| ((v - low) / (high - low) * 100.0).clamp(0.0, 100.0);
            (output(motor), pulses.into_iter().map(percent).collect())
        });
        records.stream("motors", channels)
    }

    fn servos(&self) -> Option<Stream> {
        let servos = self.records("actuator_servos")?;
        let channels = (1..=SERVOS).filter_map(|servo| {
            let values = servos.field(&format!("control[{}]", servo - 1));
            moves(&values).then(|| {
                let values = values.into_iter().map(|v| v.clamp(-1.0, 1.0));
                (Channel::Servo(servo), values.collect())
            })
        });
        servos.stream("servos", channels.collect::<Vec<_>>())
    }

    /// How fast the motors turn, as their controllers report it: negative for some that turn the
    /// other way
    fn speeds(&self) -> Option<Stream> {
        let escs = self.records("esc_status")?;
        let mut channels = BTreeMap::new();
        for esc in 0..ESCS {
            let rpm = escs.field(&format!("esc[{esc}].esc_rpm"));
            if !measured(&rpm) {
                continue;
            }
            let function = escs.field(&format!("esc[{esc}].actuator_function"));
            let functions = FIRST_MOTOR..FIRST_MOTOR + f64::from(MOTORS);
            let function = function.into_iter().find(|f| functions.contains(f));
            let motor = function.map_or(esc + 1, |f| (f - FIRST_MOTOR) as u8 + 1);
            let rpm: Vec<f64> = rpm.into_iter().map(f64::abs).collect();
            channels.insert(Channel::Motor(motor, MotorChannel::Rpm), rpm);
        }
        escs.stream("esc", channels)
    }

    /// The height and the climb the autopilot asks for, the throttle it gives and the one that
    /// hovers
    fn control(&self) -> Vec<Stream> {
        let mut streams = Vec::new();
        if let Some(asked) = self.records("vehicle_local_position_setpoint") {
            let up = asked.field("vz").into_iter().map(|v| -v).collect();
            let mut channels = vec![
                (Channel::VerticalSpeedSetpoint, up),
                (Channel::VelocitySetpoint(Axis::North), asked.field("vx")),
                (Channel::VelocitySetpoint(Axis::East), asked.field("vy")),
            ];
            // From the origin of the estimator, once it knows where it is
            let origin = |field| {
                let origin = self.track("vehicle_local_position", field, Some("xy_global"));
                asked.held(&origin).into_iter()
            };
            let origins = origin("ref_lat").zip(origin("ref_lon"));
            // A plane is given a point of its route to head for, far ahead, and no speed over the
            // ground: not where it should be
            let held = |field| {
                asked
                    .kept(asked.field(field), "vx", f64::is_finite)
                    .into_iter()
            };
            let to = held("x").zip(held("y"));
            let (latitude, longitude) = origins
                .zip(to)
                .map(|((lat, lon), (north, east))| offset([lat, lon], north, east).into())
                .unzip();
            channels.push((Channel::LatitudeSetpoint, latitude));
            channels.push((Channel::LongitudeSetpoint, longitude));
            // From the same level as the height, which the home point leaves in the air
            let home = self.home_at_takeoffs("z", "valid_lpos");
            let level = match home.is_empty() {
                false => Some(self.home_level(&asked, &[], &home)),
                true => self.records("vehicle_local_position").and_then(|local| {
                    let down = local.valid("z", "z_valid");
                    let level = *self.home_level(&local, &down, &home).first()?;
                    Some(vec![level; asked.t.len()])
                }),
            };
            if let Some(level) = level {
                let down = asked.field("z").into_iter();
                let height = down.zip(level).map(|(z, level)| level - z);
                channels.push((Channel::HeightSetpoint, height.collect()));
            }
            let channels = channels
                .into_iter()
                .map(|(channel, values)| (channel, until_pauses(&asked.t, values)));
            streams.extend(asked.stream("setpoint", channels));
        }

        let thrust = self.records("vehicle_thrust_setpoint").map(|thrust| {
            let [x, y, z] = thrust.axes("xyz");
            let along = (0..x.len()).map(|i| x[i].hypot(y[i]).hypot(z[i]));
            (along.collect::<Vec<f64>>(), thrust)
        });
        let thrust = thrust.or_else(|| {
            let controls = self.records("actuator_controls_0")?;
            Some((controls.field("control[3]"), controls))
        });
        if let Some((thrust, records)) = thrust {
            let percent = |v: f64| (v * 100.0).clamp(0.0, 100.0);
            let percent = thrust.into_iter().map(percent).collect();
            streams.extend(records.stream("throttle", [(Channel::ThrottleOutput, percent)]));
        }
        let hovers = matches!(self.vehicle, Vehicle::Multicopter | Vehicle::Vtol);
        if let Some(hover) = self.records("hover_thrust_estimate").filter(|_| hovers) {
            let percent = hover.valid("hover_thrust", "valid").into_iter();
            let percent = percent.map(|v| v * 100.0).collect();
            streams.extend(hover.stream("hover", [(Channel::HoverThrottle, percent)]));
        }
        streams
    }

    /// The first gyro before its filters, when it is logged more often than `count` records: its
    /// axes are the board's, which must be the aircraft's
    fn unfiltered(&self, count: usize) -> Option<Stream> {
        if self
            .setting("SENS_BOARD_ROT")
            .is_some_and(|turn| turn != 0.0)
        {
            return None;
        }
        self.batches().or_else(|| {
            let gyro = self.records("sensor_gyro")?;
            let axes = ["x", "y", "z"].map(|axis| gyro.field(axis));
            let often = gyro.t.len() > count;
            let channels = often.then(|| degrees(axes, Channel::RateUnfiltered))?;
            gyro.stream("gyro", channels)
        })
    }

    /// The batches of the gyro, in integers: each tells the time of its last record
    fn batches(&self) -> Option<Stream> {
        let topic = self.first("sensor_gyro_fifo")?;
        let columns: Vec<[&[f64]; 3]> = (0..BATCH)
            .map(|i| {
                let column = |axis| topic.numbers(&format!("{axis}[{i}]")).unwrap_or(&[]);
                ["x", "y", "z"].map(column)
            })
            .collect();
        let [last, step, scale, samples] =
            ["timestamp_sample", "dt", "scale", "samples"].map(|field| topic.numbers(field));
        let (last, step, scale, samples) = (last?, step?, scale?, samples?);
        let mut records: Vec<(f64, [f64; 3])> = Vec::new();
        for (_, row) in self.rows(topic) {
            let samples = (samples[row] as usize).min(BATCH);
            for (i, axes) in columns.iter().take(samples).enumerate() {
                let before = (samples - 1 - i) as f64 * step[row];
                let t = self.seconds(last[row] - before);
                let value = |axis: &[f64]| {
                    let value = axis.get(row).copied().unwrap_or(f64::NAN);
                    (value * scale[row]).to_degrees()
                };
                if (0.0..=self.end).contains(&t) {
                    records.push((t, axes.map(value)));
                }
            }
        }
        records.sort_by(|a, b| a.0.total_cmp(&b.0));
        records.dedup_by(|a, b| a.0 <= b.0);
        if records.is_empty() {
            return None;
        }
        let mut series = BTreeMap::new();
        for (axis, angle) in ANGLES.into_iter().enumerate() {
            let values = records.iter().map(|(_, v)| v[axis]).collect();
            crate::table::insert(&mut series, Channel::RateUnfiltered(angle), Some(values));
        }
        let t = records.into_iter().map(|(t, _)| t).collect();
        Some(Stream::sampled("gyro_batches", t, series))
    }
}

/// The channels of three axes in radians a second
fn degrees(axes: [Vec<f64>; 3], channel: fn(Angle) -> Channel) -> Vec<(Channel, Vec<f64>)> {
    let channels = ANGLES.into_iter().zip(axes);
    channels
        .map(|(angle, values)| {
            let values = values.into_iter().map(f64::to_degrees).collect();
            (channel(angle), values)
        })
        .collect()
}
