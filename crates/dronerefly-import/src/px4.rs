//! The logs PX4's autopilots record on their card, in the ULog format (`.ulg`): multicopters,
//! planes, VTOLs and rovers write them alike.
//!
//! - Each topic has its own rate, and is a stream of its own, kept at its times. The home point
//!   and the settings, written when they change, are read at the records of the position.
//! - The times count microseconds since the autopilot started; the GPS tells the date, in UTC. A
//!   log starts with the last record of each topic, some older than the log: they tell what holds
//!   at its start.
//! - The fields of a topic changed over the versions: the current ones are looked for first, then
//!   those they replace.
//! - The axes are forward, right, down, the directions in radians: roll right, nose up and
//!   clockwise are positive already.
//! - Several GPS, batteries or estimators are told apart by their instance: the first is the
//!   aircraft's, the other batteries are packs of their own.

mod codes;
#[cfg(test)]
mod tests;
mod tuning;
mod ulog;

use std::collections::{BTreeMap, HashMap};

use dronerefly_model::{
    Aircraft, Airframe, Angle, Axis, BatteryChannel, BatteryId, BodyAxis, Channel, EkfTest, Event,
    EventKind, EventOrigin, Flag, Flight, FlightData, Link, LogMeta, RecordedBy, Severity, Source,
    StateCategory, StateValue, States, Stick, Stream, Traffic, TrafficId, TrafficReport,
    TrafficSource, Values,
};
use jiff::{SignedDuration, Timestamp};

use crate::table::{headings, insert, on_ground, ratios, winds};
use crate::tracks::{self, Track};
use crate::{Confidence, ImportContext, ImportError, Importer, Needs, IMPORTER};
use codes::Vehicle;
use ulog::{Keep, Log, Topic};

/// Seconds beyond which the times of a log can't be right: 55 hours
const MAX_SECONDS: f64 = 200_000.0;
/// Seconds within which a message said again isn't an event of its own
const SAME_MESSAGE: f64 = 30.0;
/// The cells of a battery the log has room for
const CELLS: u8 = 14;
/// Where a rangefinder that looks down is turned
const DOWN: f64 = 25.0;

/// The topics read, and their fields
const KEEP: Keep = &[
    (
        "vehicle_global_position",
        &["lat", "lon", "alt", "lat_lon_valid", "alt_valid"],
    ),
    (
        "vehicle_local_position",
        &[
            "z",
            "vx",
            "vy",
            "vz",
            "z_valid",
            "v_xy_valid",
            "v_z_valid",
            "dist_bottom",
            "dist_bottom_valid",
            "dist_bottom_sensor_bitfield",
            "ref_lat",
            "ref_lon",
            "xy_global",
        ],
    ),
    ("vehicle_gps_position", GPS),
    ("sensor_gps", GPS),
    (
        "home_position",
        &[
            "lat",
            "lon",
            "alt",
            "z",
            "valid_alt",
            "valid_hpos",
            "valid_lpos",
        ],
    ),
    ("vehicle_attitude", &["q"]),
    (
        "vehicle_attitude_setpoint",
        &["q_d", "roll_body", "pitch_body", "yaw_body"],
    ),
    (
        "vehicle_status",
        &[
            "nav_state",
            "nav_state_user_intention",
            "arming_state",
            "failsafe",
            "vehicle_type",
            "system_type",
            "is_vtol",
            "is_rotary_wing",
        ],
    ),
    ("vehicle_land_detected", &["landed"]),
    (
        "battery_status",
        &[
            "connected",
            "voltage_v",
            "current_a",
            "discharged_mah",
            "remaining",
            "time_remaining_s",
            "temperature",
            "capacity",
            "voltage_cell_v",
            "warning",
        ],
    ),
    (
        "manual_control_setpoint",
        &[
            "roll", "pitch", "yaw", "throttle", "x", "y", "z", "r", "valid",
        ],
    ),
    ("input_rc", &["rssi", "link_quality"]),
    ("radio_status", &["rssi", "remote_rssi"]),
    (
        "airspeed_validated",
        &[
            "calibrated_airspeed_m_s",
            "equivalent_airspeed_m_s",
            "airspeed_sensor_measurement_valid",
            "airspeed_source",
            "selected_airspeed_index",
        ],
    ),
    ("airspeed", &["indicated_airspeed_m_s"]),
    ("wind", WIND),
    ("wind_estimate", WIND),
    (
        "distance_sensor",
        &[
            "current_distance",
            "min_distance",
            "max_distance",
            "orientation",
            "signal_quality",
        ],
    ),
    ("gimbal_device_attitude_status", &["q", "device_flags"]),
    (
        "transponder_report",
        &[
            "icao_address",
            "lat",
            "lon",
            "altitude",
            "heading",
            "hor_velocity",
            "flags",
        ],
    ),
    ("camera_capture", &["result"]),
    (
        "estimator_status",
        &[
            "vel_test_ratio",
            "pos_test_ratio",
            "hgt_test_ratio",
            "mag_test_ratio",
        ],
    ),
    (
        "vehicle_imu_status",
        &[
            "accel_clipping",
            "var_accel",
            "accel_vibration_metric",
            "accel_device_id",
        ],
    ),
    ("sensors_status_imu", &["accel_device_id_primary"]),
    ("sensor_selection", &["accel_device_id"]),
    ("vehicle_magnetometer", &["magnetometer_ga"]),
    ("sensor_mag", &["x", "y", "z"]),
    ("sensor_combined", &["gyro_rad", "accelerometer_m_s2"]),
    ("vehicle_angular_velocity", &["xyz"]),
    ("vehicle_acceleration", &["xyz"]),
    ("vehicle_rates_setpoint", &["roll", "pitch", "yaw"]),
    (
        "rate_ctrl_status",
        &["rollspeed_integ", "pitchspeed_integ", "yawspeed_integ"],
    ),
    ("vehicle_torque_setpoint", &["xyz"]),
    ("vehicle_thrust_setpoint", &["xyz"]),
    ("actuator_controls_0", &["control"]),
    ("actuator_motors", &["control"]),
    ("actuator_servos", &["control"]),
    ("actuator_outputs", &["noutputs", "output"]),
    ("esc_status", &["esc"]),
    ("hover_thrust_estimate", &["hover_thrust", "valid"]),
    (
        "vehicle_local_position_setpoint",
        &["x", "y", "z", "vx", "vy", "vz"],
    ),
    ("sensor_gyro", &["timestamp_sample", "x", "y", "z"]),
    (
        "sensor_gyro_fifo",
        &["timestamp_sample", "dt", "scale", "samples", "x", "y", "z"],
    ),
];
const GPS: &[&str] = &[
    "latitude_deg",
    "longitude_deg",
    "altitude_msl_m",
    "lat",
    "lon",
    "alt",
    "fix_type",
    "vel_n_m_s",
    "vel_e_m_s",
    "vel_d_m_s",
    "vel_ned_valid",
    "time_utc_usec",
    "satellites_used",
    "eph",
    "epv",
    "jamming_indicator",
];
/// Meters off from which a GPS has no position
const LOST: f64 = 1000.0;
/// Seconds on the ground under which a takeoff is the bounce of a landing
const BOUNCE: f64 = 10.0;
/// Seconds after a takeoff within which the autopilot sets its home point
const SET_WITHIN: f64 = 2.0;
const WIND: &[&str] = &["windspeed_north", "windspeed_east"];

pub struct Px4Importer;

impl Importer for Px4Importer {
    fn id(&self) -> &'static str {
        "px4"
    }

    fn format(&self) -> &'static str {
        "PX4 log"
    }

    fn sniff(&self, _name: &str, head: &[u8]) -> Confidence {
        match ulog::is_ulog(head) || ulog::is_encrypted(head) {
            true => Confidence::Sure,
            false => Confidence::No,
        }
    }

    fn needs(&self, _bytes: &[u8]) -> Result<Needs, ImportError> {
        Ok(Needs::Nothing)
    }

    fn import(&self, bytes: &[u8], _ctx: &ImportContext) -> Result<Flight, ImportError> {
        if ulog::is_encrypted(bytes) {
            return Err(parse(
                "the log is encrypted: decrypt it first with the private key of its autopilot",
            ));
        }
        if !ulog::is_ulog(bytes) {
            return Err(parse("not a PX4 log"));
        }
        let log = ulog::read(bytes, KEEP).map_err(parse)?;
        let flight = Reading::new(&log)?;
        let mut data = FlightData {
            meta: flight.meta(self),
            start: flight.date(),
            streams: flight.streams(),
        };
        for (channel, states) in flight.states() {
            data.push_state(channel, states);
        }
        data.push_events(flight.events());
        data.push_traffic(flight.traffic());
        Flight::try_new(data).map_err(parse)
    }
}

fn parse(error: impl ToString) -> ImportError {
    ImportError::Parse(error.to_string())
}

/// The records of a topic within the flight: their rows, and their times in seconds
struct Records<'a> {
    topic: &'a Topic,
    rows: Vec<usize>,
    t: Vec<f64>,
}

impl Records<'_> {
    fn has(&self, field: &str) -> bool {
        self.topic.numbers(field).is_some()
    }

    /// The values of a field, NaN where the log doesn't have it
    fn field(&self, field: &str) -> Vec<f64> {
        let values = self.topic.numbers(field);
        let value = |&row: &usize| values.map_or(f64::NAN, |values| values[row]);
        self.rows.iter().map(value).collect()
    }

    /// The values of a field, in another unit
    fn scaled(&self, field: &str, scale: f64) -> Vec<f64> {
        let values = self.field(field).into_iter();
        values.map(|v| v * scale).collect()
    }

    /// The values of the three axes of a field
    fn axes(&self, field: &str) -> [Vec<f64>; 3] {
        [0, 1, 2].map(|axis| self.field(&format!("{field}[{axis}]")))
    }

    /// The values of a field, missing where the log says they aren't valid
    fn valid(&self, field: &str, valid: &str) -> Vec<f64> {
        self.kept(self.field(field), valid, |valid| valid != 0.0)
    }

    /// The values where another field is as told, or where the log doesn't have that field
    fn kept(&self, values: Vec<f64>, field: &str, keep: impl Fn(f64) -> bool) -> Vec<f64> {
        if !self.has(field) {
            return values;
        }
        let other = self.field(field);
        let values = values.into_iter().zip(other);
        values
            .map(|(value, other)| if keep(other) { value } else { f64::NAN })
            .collect()
    }

    /// What holds at the time of each record
    fn held(&self, track: &[(f64, f64)]) -> Vec<f64> {
        self.t.iter().map(|&t| tracks::held_at(track, t)).collect()
    }

    /// The stream of some channels, unless none has a value
    fn stream(
        &self,
        name: &str,
        channels: impl IntoIterator<Item = (Channel, Vec<f64>)>,
    ) -> Option<Stream> {
        let mut series: BTreeMap<Channel, Values> = BTreeMap::new();
        for (channel, values) in channels {
            insert(&mut series, channel, Some(values));
        }
        (!series.is_empty()).then(|| Stream::sampled(name, self.t.clone(), series))
    }
}

/// Whether some value is known and isn't 0: what isn't measured is often left at 0
fn measured(values: &[f64]) -> bool {
    values.iter().any(|v| v.is_finite() && *v != 0.0)
}

/// Whether the values change
fn moves(values: &[f64]) -> bool {
    let mut known = values.iter().filter(|v| v.is_finite());
    known.next().is_some_and(|first| known.any(|v| v != first))
}

/// Roll, pitch and yaw in degrees from the quaternion that turns the body to the ground's axes
fn angles([w, x, y, z]: [f64; 4]) -> [f64; 3] {
    let roll = (2.0 * (w * x + y * z)).atan2(1.0 - 2.0 * (x * x + y * y));
    let pitch = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0).asin();
    let yaw = (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (y * y + z * z));
    // The clamp hides a missing value
    let known = w.is_finite() && x.is_finite() && y.is_finite() && z.is_finite();
    [roll, pitch, yaw].map(|angle| if known { angle.to_degrees() } else { f64::NAN })
}

struct Reading<'a> {
    log: &'a Log,
    /// Microseconds of the start of the flight
    start: f64,
    /// Seconds of its end
    end: f64,
    vehicle: Vehicle,
}

impl<'a> Reading<'a> {
    fn new(log: &'a Log) -> Result<Self, ImportError> {
        // The topics written many times a second set the span of the flight, not those whose
        // first record is older than the log
        let span = |names: &[&str]| {
            let topics = log.topics.iter();
            let topics = topics.filter(|((name, _), _)| names.contains(&name.as_str()));
            let times = topics.filter_map(|(_, topic)| topic.numbers("timestamp"));
            let times = times.flatten().filter(|t| **t > 0.0);
            times.fold(None, |span: Option<(f64, f64)>, &t| {
                Some(span.map_or((t, t), |(first, last)| (first.min(t), last.max(t))))
            })
        };
        let (start, end) = span(&["vehicle_attitude", "sensor_combined"])
            .or_else(|| span(&["vehicle_local_position", "vehicle_global_position"]))
            .or_else(|| span(&["vehicle_gps_position", "sensor_gps", "battery_status"]))
            .ok_or_else(|| parse("the log has no records of the aircraft"))?;
        let end = (end - start) / 1e6;
        if end > MAX_SECONDS {
            return Err(parse("the times of the log are out of range"));
        }
        let mut flight = Reading {
            log,
            start,
            end,
            vehicle: Vehicle::Other,
        };
        flight.vehicle = flight.vehicle();
        Ok(flight)
    }

    /// Seconds since the start of the flight of a time of the log
    fn seconds(&self, micros: f64) -> f64 {
        (micros - self.start) / 1e6
    }

    fn instances(&self, name: &str) -> Vec<u8> {
        let topics = self.log.topics.iter();
        topics
            .filter(|((topic, _), records)| topic == name && records.len() > 0)
            .map(|((_, instance), _)| *instance)
            .collect()
    }

    fn topic(&self, name: &str, instance: u8) -> Option<&'a Topic> {
        let topic = self.log.topics.get(&(name.to_owned(), instance))?;
        (topic.len() > 0).then_some(topic)
    }

    /// The first instance of a topic
    fn first(&self, name: &str) -> Option<&'a Topic> {
        self.topic(name, *self.instances(name).first()?)
    }

    /// The rows of a topic in the order of their times, with their time in seconds
    fn rows(&self, topic: &Topic) -> Vec<(f64, usize)> {
        let times = topic.numbers("timestamp").unwrap_or_default();
        // A topic that was never published has no time
        let rows = times.iter().enumerate().filter(|(_, t)| **t > 0.0);
        let mut rows: Vec<_> = rows.map(|(row, t)| (self.seconds(*t), row)).collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows
    }

    /// The records of a topic within the flight, none without any
    fn within(&self, topic: &'a Topic) -> Option<Records<'a>> {
        let rows = self.rows(topic).into_iter();
        let within = rows.filter(|(t, _)| (0.0..=self.end).contains(t));
        let (t, rows): (Vec<f64>, Vec<usize>) = within.unzip();
        (!t.is_empty()).then_some(Records { topic, rows, t })
    }

    /// The records of the first instance of a topic
    fn records(&self, name: &str) -> Option<Records<'a>> {
        self.within(self.first(name)?)
    }

    /// The records of the first of some topics the log has
    fn records_of(&self, names: &[&str]) -> Option<Records<'a>> {
        names.iter().find_map(|name| self.records(name))
    }

    /// The values of a field over time, those before the flight too, without those missing nor
    /// those another field says aren't valid
    fn track(&self, name: &str, field: &str, valid: Option<&str>) -> Track {
        let Some(topic) = self.first(name) else {
            return Vec::new();
        };
        let Some(values) = topic.numbers(field) else {
            return Vec::new();
        };
        let valid = valid.and_then(|valid| topic.numbers(valid));
        let rows = self.rows(topic).into_iter();
        rows.filter(|(_, row)| valid.is_none_or(|valid| valid[*row] != 0.0))
            .map(|(t, row)| (t, values[row]))
            .filter(|(_, value)| value.is_finite())
            .collect()
    }

    /// The values of a parameter, as it was set from time to time
    fn parameter(&self, name: &str) -> Track {
        let values = self.log.parameters.get(name).into_iter().flatten();
        values.map(|(t, v)| (self.seconds(*t), *v)).collect()
    }

    /// The last value of a parameter
    fn setting(&self, name: &str) -> Option<f64> {
        self.log.parameters.get(name)?.last().map(|(_, v)| *v)
    }

    /// The last value of a field of the aircraft's status
    fn status(&self, field: &str) -> Option<f64> {
        let track = self.track("vehicle_status", field, None);
        track.last().map(|(_, value)| *value)
    }

    fn vehicle(&self) -> Vehicle {
        if self.status("is_vtol").is_some_and(|vtol| vtol != 0.0) {
            return Vehicle::Vtol;
        }
        if let Some((vehicle, _)) = self.named_vehicle() {
            return vehicle;
        }
        let rotary = self.status("is_rotary_wing");
        match self.status("vehicle_type").map(|kind| kind as i64) {
            Some(1) => Vehicle::Multicopter,
            Some(2) => Vehicle::Plane,
            Some(3) => Vehicle::Surface,
            None if rotary.is_some_and(|rotary| rotary != 0.0) => Vehicle::Multicopter,
            _ => Vehicle::Other,
        }
    }

    fn named_vehicle(&self) -> Option<(Vehicle, Option<Airframe>)> {
        let kind = self.status("system_type");
        let kind = kind.filter(|kind| *kind > 0.0);
        codes::vehicle(kind.or_else(|| self.setting("MAV_TYPE"))? as i64)
    }

    /// The date of the start of the flight, from the GPS's time. Many records tell it: their
    /// middle holds against a wrong one
    fn date(&self) -> Option<Timestamp> {
        let gps = ["vehicle_gps_position", "sensor_gps"];
        let dates = gps
            .iter()
            .map(|name| self.track(name, "time_utc_usec", Some("time_utc_usec")));
        let dates = dates.into_iter().find(|dates| !dates.is_empty())?;
        // Before 2010, the GPS doesn't know the date yet
        let known = Timestamp::from_second(1_262_304_000).ok()?;
        let mut starts: Vec<_> = dates
            .iter()
            .filter_map(|&(t, micros)| {
                let date = Timestamp::from_microsecond(micros as i64).ok()?;
                let since = SignedDuration::from_micros((t * 1e6).round() as i64);
                date.checked_sub(since).ok().filter(|_| date > known)
            })
            .collect();
        starts.sort_unstable();
        starts.get(starts.len() / 2).copied()
    }

    /// The shape of the vehicle, as its log names it
    fn shape(&self) -> Option<Airframe> {
        match (self.vehicle, self.named_vehicle()) {
            (Vehicle::Vtol, _) => Some(Airframe::Vtol),
            (_, Some((_, shape))) => shape,
            (Vehicle::Plane, None) => Some(Airframe::Plane),
            (Vehicle::Surface, None) => Some(Airframe::Rover),
            (Vehicle::Multicopter | Vehicle::Other, None) => None,
        }
    }

    /// The shape of a multicopter in X whose motors are numbered as the autopilot's own frames:
    /// from where its rotors are set, else from its frame's number. Those of another shape, or
    /// numbered otherwise, aren't drawn as theirs.
    fn airframe(&self) -> Option<Airframe> {
        /// Degrees between where a rotor is set and where the frame has it
        const NEAR: f64 = 20.0;
        if self.vehicle != Vehicle::Multicopter {
            return None;
        }
        let Some(count) = self.setting("CA_ROTOR_COUNT").filter(|count| *count > 0.0) else {
            return match self.setting("SYS_AUTOSTART")? as i64 {
                4000..=4999 => Some(Airframe::Quad),
                6000..=6999 => Some(Airframe::Hexa),
                8000..=8999 => Some(Airframe::Octo),
                12000..=12999 => Some(Airframe::OctoQuad),
                _ => None,
            };
        };
        let bearing = |rotor: usize| {
            let place = |axis| {
                self.setting(&format!("CA_ROTOR{rotor}_P{axis}"))
                    .unwrap_or(0.0)
            };
            place("Y").atan2(place("X")).to_degrees()
        };
        let frames = [
            Airframe::Quad,
            Airframe::Hexa,
            Airframe::Octo,
            Airframe::OctoQuad,
        ];
        frames.into_iter().find(|frame| {
            let expected = frame.autopilot_bearings();
            let near = |(rotor, expected): (usize, &f64)| {
                let apart = (bearing(rotor) - expected).rem_euclid(360.0);
                apart.min(360.0 - apart) < NEAR
            };
            expected.len() == count as usize && expected.iter().enumerate().all(near)
        })
    }

    /// "PX4 v1.15.4 (99c40407)", from the number of the version and the code it was built from
    fn firmware(&self) -> Option<String> {
        let version = self.log.numbers.get("ver_sw_release").map(|v| *v as u32);
        let version = version.filter(|version| *version > 0).map(|version| {
            let [kind, patch, minor, major] = version.to_le_bytes();
            let kind = match kind {
                0..=63 => " dev",
                64..=127 => " alpha",
                128..=191 => " beta",
                192..=254 => " rc",
                255 => "",
            };
            format!("v{major}.{minor}.{patch}{kind}")
        });
        let commit = self.log.texts.get("ver_sw").and_then(|hash| hash.get(..8));
        let commit = commit.map(|hash| format!("({hash})"));
        if version.is_none() && commit.is_none() {
            return None;
        }
        let parts = [Some("PX4".to_owned()), version, commit];
        Some(parts.into_iter().flatten().collect::<Vec<_>>().join(" "))
    }

    fn meta(&self, importer: &dyn Importer) -> LogMeta {
        // Set by hand: 0 when it isn't
        let offset = self.log.numbers.get("time_ref_utc").map(|v| *v as i32);
        LogMeta {
            source: Source {
                format: importer.id().to_owned(),
                format_name: Some(importer.format().to_owned()),
                format_version: None,
                importer: IMPORTER.to_owned(),
                sha256: None,
                recorded_by: Some(RecordedBy::Aircraft),
                rounded: false,
            },
            aircraft: Aircraft {
                name: None,
                manufacturer: None,
                model: None,
                serial: None,
                firmware: self.firmware(),
                airframe: self.airframe().or(self.shape()),
            },
            utc_offset: offset.filter(|offset| *offset != 0 && offset.abs() <= 14 * 3600),
            ..LogMeta::default()
        }
    }

    /// When the motors are first armed, in seconds
    fn armed_at(&self) -> Option<f64> {
        let armed = self.track("vehicle_status", "arming_state", None);
        let armed = armed.into_iter().find(|(_, state)| *state == ARMED);
        armed.map(|(t, _)| t)
    }

    /// The height of the home point at each takeoff, from its time. The autopilot sets it again
    /// where it lands, and at times in the air: followed, the height would jump
    fn home_at_takeoffs(&self, field: &str, valid: &str) -> Track {
        let home = self.track("home_position", field, Some(valid));
        let landed = self.track("vehicle_land_detected", "landed", None);
        let mut takeoffs = Vec::new();
        let mut down = None;
        for (t, landed) in landed {
            if landed != 0.0 {
                down = down.or(Some(t));
            } else if let Some(since) = down.take() {
                // A bounce of the landing isn't another takeoff
                if takeoffs.is_empty() || t - since >= BOUNCE {
                    takeoffs.push(t);
                }
            }
        }
        let first = home.first().copied();
        if takeoffs.is_empty() {
            return first.into_iter().collect();
        }
        let set = |takeoff: &f64| {
            let known = home.iter().rev().find(|(t, _)| *t <= takeoff + SET_WITHIN);
            known.copied().or(first).map(|(_, level)| (*takeoff, level))
        };
        takeoffs.iter().filter_map(set).collect()
    }

    /// The height of the home point, in the values given at some records: as the log has it,
    /// from the first known, else the value where the motors were armed, or the first there is
    fn home_level(&self, records: &Records, values: &[f64], home: &Track) -> Vec<f64> {
        if let Some(&(first, level)) = home.first() {
            let held = records.held(home).into_iter().zip(&records.t);
            return held
                .map(|(v, t)| if *t < first { level } else { v })
                .collect();
        }
        let from = self
            .armed_at()
            .map_or(0, |armed| records.t.partition_point(|t| *t < armed));
        let known = |from: usize| values.iter().skip(from).find(|v| v.is_finite());
        let level = known(from).or_else(|| known(0));
        vec![level.copied().unwrap_or(f64::NAN); values.len()]
    }

    /// The position, the height above home, the home point and the settings that hold
    fn position(&self, records: &Records, gps: bool) -> Vec<(Channel, Vec<f64>)> {
        let (mut latitude, mut longitude, mut altitude) = match gps {
            true => {
                let of = |[degrees, integers]: [&str; 2], scale: f64| {
                    let values = match records.has(degrees) {
                        true => records.field(degrees),
                        false => records.scaled(integers, scale),
                    };
                    records.kept(values, "fix_type", |fix| fix >= 3.0)
                };
                (
                    of(["latitude_deg", "lat"], 1e-7),
                    of(["longitude_deg", "lon"], 1e-7),
                    of(["altitude_msl_m", "alt"], 1e-3),
                )
            }
            false => (
                records.valid("lat", "lat_lon_valid"),
                records.valid("lon", "lat_lon_valid"),
                records.valid("alt", "alt_valid"),
            ),
        };
        for i in 0..records.t.len() {
            if latitude[i] == 0.0 && longitude[i] == 0.0 {
                (latitude[i], longitude[i], altitude[i]) = (f64::NAN, f64::NAN, f64::NAN);
            }
        }
        let home = self.home_at_takeoffs("alt", "valid_alt");
        let level = self.home_level(records, &altitude, &home);
        let height = altitude.iter().zip(level).map(|(alt, home)| alt - home);
        let height = height.collect();
        let at_home = |field| {
            let track = self.track("home_position", field, Some("valid_hpos"));
            records.held(&track)
        };
        let set = |name: &str| records.held(&self.parameter(name));
        let above_zero = |values: Vec<f64>| -> Vec<f64> {
            let values = values.into_iter();
            values.map(|v| if v > 0.0 { v } else { f64::NAN }).collect()
        };
        // The highest the fence allows above home, where crossing it does something
        let action = set("GF_ACTION");
        let limit = above_zero(set("GF_MAX_VER_DIST")).into_iter().zip(action);
        let limit = limit.map(|(limit, action)| if action == 0.0 { f64::NAN } else { limit });
        vec![
            (Channel::Latitude, latitude),
            (Channel::Longitude, longitude),
            (Channel::AltitudeMsl, altitude),
            (Channel::HeightAboveTakeoff, height),
            (Channel::HomeLatitude, at_home("lat")),
            (Channel::HomeLongitude, at_home("lon")),
            (Channel::ReturnHomeHeight, above_zero(set("RTL_RETURN_ALT"))),
            (Channel::HeightLimit, limit.collect()),
        ]
    }

    /// A stream per topic: each at the times the autopilot wrote it
    fn streams(&self) -> Vec<Stream> {
        let mut streams = Vec::new();
        // The position the autopilot works out, else the GPS's
        let global = self.records("vehicle_global_position");
        let global = global.filter(|global| measured(&global.valid("lat", "lat_lon_valid")));
        let gps = self.records_of(&["vehicle_gps_position", "sensor_gps"]);
        let local = self.records("vehicle_local_position");
        if let Some(global) = &global {
            streams.extend(global.stream("position", self.position(global, false)));
        }
        // Without it, the height the autopilot works out, steadier than the GPS's
        let own_height = local.as_ref().filter(|_| global.is_none()).map(|local| {
            let down = local.valid("z", "z_valid");
            let home = self.home_at_takeoffs("z", "valid_lpos");
            let level = self.home_level(local, &down, &home);
            let height = down.iter().zip(level).map(|(z, home)| home - z);
            height.collect::<Vec<f64>>()
        });
        let own_height = own_height.filter(|height| height.iter().any(|v| v.is_finite()));
        if let Some(gps) = &gps {
            let mut channels = vec![(Channel::GnssSatellites, gps.field("satellites_used"))];
            // Thousands of kilometers without a fix
            for (channel, field) in [
                (Channel::GnssHorizontalAccuracy, "eph"),
                (Channel::GnssVerticalAccuracy, "epv"),
            ] {
                let accuracy = gps.field(field).into_iter();
                let known = |v| if v > 0.0 && v < LOST { v } else { f64::NAN };
                channels.push((channel, accuracy.map(known).collect()));
            }
            // Of 255, -1 from the receivers that don't tell, or 0 all along
            let jamming = gps.field("jamming_indicator").into_iter();
            let percent = |v| if v >= 0.0 { v / 2.55 } else { f64::NAN };
            let jamming: Vec<f64> = jamming.map(percent).collect();
            if measured(&jamming) {
                channels.push((Channel::GnssJamming, jamming));
            }
            if global.is_none() {
                let position = self.position(gps, true).into_iter();
                channels.extend(position.filter(|(channel, _)| {
                    *channel != Channel::HeightAboveTakeoff || own_height.is_none()
                }));
            }
            if local.is_none() {
                let up = gps.valid("vel_d_m_s", "vel_ned_valid").into_iter();
                channels.extend([
                    (
                        Channel::Velocity(Axis::North),
                        gps.valid("vel_n_m_s", "vel_ned_valid"),
                    ),
                    (
                        Channel::Velocity(Axis::East),
                        gps.valid("vel_e_m_s", "vel_ned_valid"),
                    ),
                    (Channel::VerticalSpeed, up.map(|v| -v).collect()),
                ]);
            }
            streams.extend(gps.stream("gps", channels));
        }

        // The speeds the autopilot works out, and the height of a flight without a position
        let below = self.records_below();
        if let Some(local) = &local {
            let up = local.valid("vz", "v_z_valid").into_iter();
            let mut channels = vec![
                (
                    Channel::Velocity(Axis::North),
                    local.valid("vx", "v_xy_valid"),
                ),
                (
                    Channel::Velocity(Axis::East),
                    local.valid("vy", "v_xy_valid"),
                ),
                (Channel::VerticalSpeed, up.map(|v| -v).collect()),
            ];
            if let Some(height) = own_height {
                channels.push((Channel::HeightAboveTakeoff, height));
            }
            if below.is_none() {
                let ground = local.valid("dist_bottom", "dist_bottom_valid");
                // From a rangefinder, not from the terrain it estimates
                let ground = local.kept(ground, "dist_bottom_sensor_bitfield", |sensors| {
                    sensors as i64 & 1 != 0
                });
                // On the ground, it can be a little under it
                let ground = ground.into_iter().map(|v| if v < 0.0 { 0.0 } else { v });
                channels.push((Channel::HeightAboveGroundMeasured, ground.collect()));
            }
            streams.extend(local.stream("local_position", channels));
        }
        if let Some((below, distance)) = below {
            let channels = [(Channel::HeightAboveGroundMeasured, distance)];
            streams.extend(below.stream("rangefinder", channels));
        }

        // Between two records, the model turns the shortest way, smooth through a flip or a loop
        if let Some(attitude) = self.records("vehicle_attitude") {
            let [roll, pitch, yaw] = turned(&attitude, "q");
            let channels = [
                (Channel::Attitude(Angle::Roll), roll),
                (Channel::Attitude(Angle::Pitch), pitch),
                (
                    Channel::Attitude(Angle::Yaw),
                    headings(Some(yaw)).unwrap_or_default(),
                ),
            ];
            streams.extend(attitude.stream("attitude", channels));
        }
        if let Some(asked) = self.records("vehicle_attitude_setpoint") {
            // Older logs have it as angles too, those of the oldest only
            let turned = turned(&asked, "q_d");
            let [roll, pitch, yaw] = match measured(&turned[2]) || measured(&turned[0]) {
                true => turned,
                false => ["roll_body", "pitch_body", "yaw_body"].map(|angle| {
                    let radians = asked.field(angle).into_iter();
                    radians.map(f64::to_degrees).collect()
                }),
            };
            let channels = [
                (Channel::AttitudeSetpoint(Angle::Roll), roll),
                (Channel::AttitudeSetpoint(Angle::Pitch), pitch),
                (
                    Channel::AttitudeSetpoint(Angle::Yaw),
                    headings(Some(yaw)).unwrap_or_default(),
                ),
            ];
            let channels =
                channels.map(|(channel, values)| (channel, tracks::until_pauses(&asked.t, values)));
            streams.extend(asked.stream("attitude_setpoint", channels));
        }
        streams.extend(self.gimbal());
        streams.extend(self.airspeed());

        // The wind, which the estimator leaves at 0 on an aircraft that doesn't work it out:
        // none then, rather than a calm
        if let Some(wind) = self.records_of(&["wind", "wind_estimate"]) {
            let (north, east) = (wind.field(WIND[0]), wind.field(WIND[1]));
            if measured(&north) || measured(&east) {
                let (speed, from) = winds(&north, &east);
                let channels = [(Channel::WindSpeed, speed), (Channel::WindDirection, from)];
                streams.extend(wind.stream("wind", channels));
            }
        }

        streams.extend(self.links());
        streams.extend(self.sensors());
        streams.extend(self.batteries());
        streams.extend(self.sticks());
        streams.extend(self.tuning());
        streams
    }

    /// The speed through the air as a sensor measures it, not as worked out from the wind: the
    /// one the autopilot checks, else the sensor's own
    fn airspeed(&self) -> Option<Stream> {
        let (speed, records) = match self.records("airspeed_validated") {
            Some(checked) => {
                let field = match checked.has("calibrated_airspeed_m_s") {
                    true => "calibrated_airspeed_m_s",
                    false => "equivalent_airspeed_m_s",
                };
                let speed = checked.field(field);
                let speed = checked.kept(speed, "airspeed_sensor_measurement_valid", |v| v != 0.0);
                // The sensors are numbered from 1
                let speed = checked.kept(speed, "selected_airspeed_index", |v| v >= 1.0);
                let speed = checked.kept(speed, "airspeed_source", |v| (1.0..=3.0).contains(&v));
                (speed, checked)
            }
            None => {
                let sensor = self.records("airspeed")?;
                (sensor.field("indicated_airspeed_m_s"), sensor)
            }
        };
        if !measured(&speed) {
            return None;
        }
        records.stream("air", [(Channel::Airspeed, speed)])
    }

    /// The rangefinder that looks down, and what it measures within its range
    fn records_below(&self) -> Option<(Records<'a>, Vec<f64>)> {
        let sensors = self.instances("distance_sensor").into_iter();
        let mut sensors = sensors.filter_map(|instance| {
            let records = self.within(self.topic("distance_sensor", instance)?)?;
            let distance = records.field("current_distance");
            let distance = records.kept(distance, "orientation", |facing| facing == DOWN);
            let mut distance = records.kept(distance, "signal_quality", |quality| quality != 0.0);
            let (min, max) = (records.field("min_distance"), records.field("max_distance"));
            for (i, value) in distance.iter_mut().enumerate() {
                if *value < min[i] || *value > max[i] {
                    *value = f64::NAN;
                }
            }
            measured(&distance).then_some((records, distance))
        });
        sensors.next()
    }

    /// The gimbal's attitude, its heading from the north: the gimbal gives it from the nose
    /// unless it is locked on the north. One that never moves is none.
    fn gimbal(&self) -> Option<Stream> {
        const YAW_LOCK: i64 = 16;
        let gimbal = self.records("gimbal_device_attitude_status")?;
        let [roll, pitch, yaw] = turned(&gimbal, "q");
        if ![&roll, &pitch, &yaw].into_iter().any(|v| moves(v)) {
            return None;
        }
        let heading = self.records("vehicle_attitude").map(|attitude| {
            let [_, _, yaw] = turned(&attitude, "q");
            let track: Track = attitude.t.iter().copied().zip(yaw).collect();
            gimbal.held(&track)
        });
        let flags = gimbal.field("device_flags");
        let yaw = yaw.iter().enumerate().map(|(i, yaw)| {
            let locked = flags[i] as i64 & YAW_LOCK != 0;
            let from = match (&heading, locked) {
                (_, true) => 0.0,
                (Some(heading), false) => heading[i],
                (None, false) => f64::NAN,
            };
            (yaw + from).rem_euclid(360.0)
        });
        let yaw = yaw.collect();
        let channels = [
            (Channel::Gimbal(Angle::Roll), roll),
            (Channel::Gimbal(Angle::Pitch), pitch),
            (Channel::Gimbal(Angle::Yaw), yaw),
        ];
        gimbal.stream("gimbal", channels)
    }

    /// The strength of the links, in percent: the remote's receiver, by its signal else by the
    /// part of the frames it receives, else what the telemetry radio on board receives, for the
    /// uplink; what the one on the ground receives, for the downlink. A link that stays at 0
    /// isn't measured.
    fn links(&self) -> Vec<Stream> {
        let mut streams = Vec::new();
        let remote = self.records("input_rc").and_then(|remote| {
            let percent = |field| {
                let values = remote.field(field).into_iter();
                let known = values.map(|v| match (0.0..=100.0).contains(&v) {
                    true => v,
                    false => f64::NAN,
                });
                Some(known.collect::<Vec<f64>>()).filter(|values| measured(values))
            };
            let values = percent("rssi").or_else(|| percent("link_quality"))?;
            remote.stream("rc", [(Channel::Signal(Link::Uplink), values)])
        });
        let radio = self.records("radio_status").and_then(|radio| {
            let percent = |field| {
                let values = radio.scaled(field, 100.0 / 255.0);
                Some(values).filter(|values| measured(values))
            };
            let up = percent("rssi").filter(|_| remote.is_none());
            let up = up.map(|values| (Channel::Signal(Link::Uplink), values));
            let down = percent("remote_rssi");
            let down = down.map(|values| (Channel::Signal(Link::Downlink), values));
            radio.stream("radio", up.into_iter().chain(down))
        });
        streams.extend(remote);
        streams.extend(radio);
        streams
    }

    /// How the accelerometer the autopilot flies with fares, the one it used most: the first one
    /// where the log doesn't tell
    fn accelerometer(&self) -> Option<Records<'a>> {
        let used = [
            ("sensors_status_imu", "accel_device_id_primary"),
            ("sensor_selection", "accel_device_id"),
        ];
        let used = used.into_iter().find_map(|(topic, field)| {
            let mut times: HashMap<u64, usize> = HashMap::new();
            for (_, id) in self.track(topic, field, None) {
                *times.entry(id as u64).or_default() += 1;
            }
            let id = times.into_iter().filter(|(id, _)| *id != 0);
            id.max_by_key(|(id, times)| (*times, *id)).map(|(id, _)| id)
        });
        let mut sensors = (self.instances("vehicle_imu_status").into_iter())
            .filter_map(|instance| self.within(self.topic("vehicle_imu_status", instance)?));
        let its = |records: &Records| {
            let id = records.field("accel_device_id").first().copied();
            used.is_some() && id.map(|id| id as u64) == used
        };
        sensors
            .find(its)
            .or_else(|| self.records("vehicle_imu_status"))
    }

    /// How the sensors fare: how far the estimator finds each from what it expects, how much the
    /// accelerometer shakes, the strength of the magnetic field
    fn sensors(&self) -> Vec<Stream> {
        let mut streams = Vec::new();
        if let Some(tests) = self.records("estimator_status") {
            let channels = [
                (EkfTest::Velocity, "vel_test_ratio"),
                (EkfTest::Position, "pos_test_ratio"),
                (EkfTest::Height, "hgt_test_ratio"),
                (EkfTest::Compass, "mag_test_ratio"),
            ];
            let channels = channels
                .map(|(test, field)| (Channel::EkfTestRatio(test), ratios(tests.field(field))));
            streams.extend(tests.stream("ekf_tests", channels));
        }
        if let Some(imu) = self.accelerometer() {
            let spread = |variance: Vec<f64>| variance.into_iter().map(f64::sqrt).collect();
            let [front, right, up]: [Vec<f64>; 3] = imu.axes("var_accel").map(spread);
            let [x, y, z] = imu.axes("accel_clipping");
            let clipping = (0..x.len()).map(|i| x[i] + y[i] + z[i]);
            // Before the version that logs the variance too, it was of the speed gained between
            // two measures, in meters per second: the limits aren't of it
            let level = match front.iter().any(|v| v.is_finite()) {
                true => imu.field("accel_vibration_metric"),
                false => Vec::new(),
            };
            let channels = [
                (Channel::Vibration(BodyAxis::Front), front),
                (Channel::Vibration(BodyAxis::Right), right),
                (Channel::Vibration(BodyAxis::Up), up),
                (Channel::Clipping, clipping.collect()),
                (Channel::VibrationLevel, level),
            ];
            streams.extend(imu.stream("vibration", channels));
        }
        let compass = self
            .records("vehicle_magnetometer")
            .map(|compass| (compass.axes("magnetometer_ga"), compass))
            .or_else(|| {
                let compass = self.records("sensor_mag")?;
                Some((["x", "y", "z"].map(|axis| compass.field(axis)), compass))
            });
        if let Some(([x, y, z], compass)) = compass {
            // In gauss
            let strength = (0..x.len()).map(|i| x[i].hypot(y[i]).hypot(z[i]) * 1000.0);
            let channels = [(Channel::MagneticField, strength.collect())];
            streams.extend(compass.stream("compass", channels));
        }
        streams
    }

    /// A stream for the records of each battery there is
    fn batteries(&self) -> Vec<Stream> {
        let mut streams = Vec::new();
        for instance in self.instances("battery_status") {
            let topic = self.topic("battery_status", instance);
            let Some(records) = topic.and_then(|topic| self.within(topic)) else {
                continue;
            };
            let (id, name) = match streams.len() as u8 {
                0 => (BatteryId::Total, "battery".to_owned()),
                n => (BatteryId::Pack(n + 1), format!("battery_{}", n + 1)),
            };
            let known = |field: &str, keep: &dyn Fn(f64) -> bool| -> Vec<f64> {
                let values = records.valid(field, "connected").into_iter();
                values.map(|v| if keep(v) { v } else { f64::NAN }).collect()
            };
            let voltage = known("voltage_v", &|v| v > 0.0);
            if !measured(&voltage) {
                continue;
            }
            // Missing values are -1, some 0
            let positive = |v: f64| v >= 0.0;
            let level = known("remaining", &positive).into_iter();
            let mut channels = vec![
                (BatteryChannel::Voltage, voltage),
                (
                    BatteryChannel::ChargeLevel,
                    level.map(|v| (v * 100.0).min(100.0)).collect(),
                ),
                (
                    BatteryChannel::RemainingFlightTime,
                    known("time_remaining_s", &|v| v > 0.0 && v.is_finite()),
                ),
            ];
            // Without a sensor of the current, it stays at 0 and so does the charge used
            let current = known("current_a", &positive);
            if measured(&current) {
                channels.push((BatteryChannel::Current, current));
            }
            let temperature = known("temperature", &|_| true);
            if measured(&temperature) {
                channels.push((BatteryChannel::Temperature, temperature));
            }
            // In milliampere-hours, as set
            let capacity = known("capacity", &|v| v > 0.0);
            let used = known("discharged_mah", &positive);
            let used = if measured(&used) { used } else { Vec::new() };
            let left = used.into_iter().zip(capacity).map(|(used, capacity)| {
                if used > capacity {
                    0.0
                } else {
                    capacity - used
                }
            });
            channels.push((BatteryChannel::RemainingCapacity, left.collect()));
            for (threshold, name) in [
                (BatteryChannel::LowThreshold, "BAT_LOW_THR"),
                (BatteryChannel::CriticalThreshold, "BAT_CRIT_THR"),
            ] {
                let set = records.held(&self.parameter(name)).into_iter();
                channels.push((threshold, set.map(|v| v * 100.0).collect()));
            }
            // A battery whose cells aren't measured can give each the same share of its voltage
            let cells: Vec<Vec<f64>> = (0..CELLS)
                .map(|cell| known(&format!("voltage_cell_v[{cell}]"), &|v| v > 0.0))
                .collect();
            let apart = cells[1..].iter().any(|cell| {
                let mut pairs = cells[0].iter().zip(cell);
                pairs.any(|(a, b)| (a - b).abs() > 1e-4)
            });
            if apart {
                for (cell, volts) in (1..).zip(cells) {
                    channels.push((BatteryChannel::CellVoltage(cell), volts));
                }
            }
            let channels = channels
                .into_iter()
                .map(|(channel, values)| (Channel::Battery(id, channel), values));
            streams.extend(records.stream(&name, channels));
        }
        streams
    }

    /// The sticks: the first versions name them by their axis, the throttle from 0 to 1
    fn sticks(&self) -> Option<Stream> {
        let records = self.records("manual_control_setpoint")?;
        let named = records.has("throttle");
        let fields = match named {
            true => ["roll", "pitch", "throttle", "yaw"],
            false => ["y", "x", "z", "r"],
        };
        let sticks = [Stick::Roll, Stick::Pitch, Stick::Throttle, Stick::Yaw];
        let channels = sticks.into_iter().zip(fields).map(|(stick, field)| {
            let values = records.valid(field, "valid").into_iter();
            let from_zero = !named && stick == Stick::Throttle;
            let values = values.map(|v| if from_zero { v * 2.0 - 1.0 } else { v });
            let values = values.map(|v| v.clamp(-1.0, 1.0)).collect();
            (Channel::Stick(stick), values)
        });
        records.stream("sticks", channels)
    }

    /// The states, each at the times it changes
    fn states(&self) -> Vec<(Channel, States)> {
        let mut states = Vec::new();
        let mut add = |channel, track: &Track, value: &dyn Fn(f64) -> StateValue| {
            let changes = tracks::changes(track, self.end);
            if !changes.is_empty() {
                states.push((channel, tracks::state(&changes, value)));
            }
        };
        let modes = self.track("vehicle_status", "nav_state", None);
        add(Channel::FlightMode, &modes, &|number| {
            let (label, category) = codes::flight_mode(number as i64, self.before_1_14());
            StateValue::new(label, category).with_code(number as i64)
        });
        let armed = self.track("vehicle_status", "arming_state", None);
        add(Channel::MotorsOn, &armed, &|state| {
            StateValue::bool(state == ARMED)
        });
        // A rover drives, even up a hill
        if self.vehicle == Vehicle::Surface {
            add(Channel::OnGround, &vec![(0.0, 0.0)], &|_| on_ground(true));
        } else {
            let landed = self.track("vehicle_land_detected", "landed", None);
            add(Channel::OnGround, &landed, &|landed| {
                on_ground(landed == 0.0)
            });
        }
        let lost = self.parameter("NAV_RCL_ACT");
        add(Channel::SignalLostAction, &lost, &|action| {
            let action = action as i64;
            let (label, category) = codes::signal_lost_action(action);
            StateValue::new(label, category).with_code(action)
        });

        let gps = ["vehicle_gps_position", "sensor_gps"];
        let fixes = gps.iter().map(|name| self.track(name, "fix_type", None));
        let fix = fixes.into_iter().find(|fix| !fix.is_empty());
        let fix = fix.unwrap_or_default();
        if fix.iter().any(|(_, fix)| *fix < 3.0) {
            add(Channel::GnssUnused, &fix, &|fix| match fix as i64 {
                0 | 1 => StateValue::new("No fix", StateCategory::On),
                2 => StateValue::new("2D fix only", StateCategory::On),
                _ => StateValue::new("None", StateCategory::Off),
            });
        }
        if fix.iter().any(|(_, fix)| (4.0..=6.0).contains(fix)) {
            add(Channel::RtkSolution, &fix, &|fix| match fix as i64 {
                4 => StateValue::new("DGPS", StateCategory::On),
                5 => StateValue::new("RTK float", StateCategory::On),
                6 => StateValue::new("RTK fixed", StateCategory::On),
                _ => StateValue::new("None", StateCategory::Off),
            });
        }

        // The autopilot's own warnings: low, then critical and an emergency
        let warning = self.track("battery_status", "warning", Some("connected"));
        for (flag, from) in [(Flag::LowBattery, 1.0), (Flag::CriticalBattery, 2.0)] {
            let raised = |warning: f64| (from..=3.0).contains(&warning);
            if warning.iter().any(|(_, warning)| raised(*warning)) {
                add(Channel::Flag(flag), &warning, &|warning| {
                    StateValue::bool(raised(warning))
                });
            }
        }
        states
    }

    /// Whether the log is of a version whose flight modes had other numbers
    fn before_1_14(&self) -> bool {
        let status = self.first("vehicle_status");
        status.is_some_and(|status| status.numbers("nav_state_user_intention").is_none())
    }

    fn events(&self) -> Vec<Event> {
        let mut events = Vec::new();
        let mut push = |t: f64, kind, severity, message: Option<String>| {
            events.push(Event {
                t: t.clamp(0.0, self.end),
                kind,
                severity,
                message,
                value: None,
                count: 1,
                origin: EventOrigin::Recorded,
            });
        };

        let mut said: HashMap<String, f64> = HashMap::new();
        for message in &self.log.messages {
            let Some(severity) = codes::severity(message.level) else {
                continue;
            };
            let text = said_text(&message.text);
            let t = self.seconds(message.micros);
            let again = said
                .insert(text.clone(), t)
                .is_some_and(|before| t - before < SAME_MESSAGE);
            if !again && !text.is_empty() {
                push(t, EventKind::Message, severity, Some(text));
            }
        }

        // What the aircraft did by itself: the messages around tell why
        let modes = self.track("vehicle_status", "nav_state", None);
        let failsafe = self.track("vehicle_status", "failsafe", None);
        let mut was = false;
        for (t, on) in failsafe {
            if on != 0.0 && !was {
                let mode = tracks::held_at(&modes, t) as i64;
                let (mode, _) = codes::flight_mode(mode, self.before_1_14());
                let message = format!("{mode} on failsafe");
                push(
                    t,
                    EventKind::AutomaticAction,
                    Severity::Warning,
                    Some(message),
                );
            }
            was = on != 0.0;
        }

        // -1 for a camera that doesn't tell whether it took the photo
        for (t, result) in self.track("camera_capture", "result", None) {
            if result != 0.0 && (0.0..=self.end).contains(&t) {
                push(t, EventKind::Photo, Severity::Info, None);
            }
        }
        events
    }

    /// The aircraft around, received by ADS-B: a record for each
    fn traffic(&self) -> Vec<TrafficReport> {
        const COORDINATES: i64 = 1;
        const ALTITUDE: i64 = 2;
        const HEADING: i64 = 4;
        const VELOCITY: i64 = 8;
        let Some(records) = self.records("transponder_report") else {
            return Vec::new();
        };
        let [address, latitude, longitude, altitude, heading, speed, flags] = [
            "icao_address",
            "lat",
            "lon",
            "altitude",
            "heading",
            "hor_velocity",
            "flags",
        ]
        .map(|field| records.field(field));
        let reports = (0..records.t.len()).filter_map(|i| {
            let known = |flag, value: f64| {
                let known = flags[i] as i64 & flag != 0 && value.is_finite();
                known.then_some(value)
            };
            let traffic = Traffic {
                id: format!("{:06x}", address[i] as u32),
                id_type: TrafficId::Icao,
                source: Some(TrafficSource::AdsB),
                latitude: known(COORDINATES, latitude[i])?,
                longitude: known(COORDINATES, longitude[i])?,
                height_above_drone: None,
                altitude_msl: known(ALTITUDE, altitude[i]),
                heading: known(HEADING, heading[i].to_degrees().rem_euclid(360.0)),
                horizontal_speed: known(VELOCITY, speed[i]),
                distance: None,
                severity: None,
            };
            Some(TrafficReport {
                t: records.t[i],
                records: vec![traffic],
            })
        });
        reports.collect()
    }
}

/// A message without the module that says it nor the colors of a terminal:
/// "[commander] \u{1b}[32mReady for takeoff!\u{1b}[0m"
fn said_text(message: &str) -> String {
    let mut parts = message.split('\u{1b}');
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        // A color ends with its first letter
        let end = part.find(|c: char| c.is_ascii_alphabetic());
        text.push_str(end.map_or("", |end| &part[end + 1..]));
    }
    let mut text = text.trim();
    while let Some((_, after)) = text.strip_prefix('[').and_then(|text| text.split_once(']')) {
        text = after.trim_start();
    }
    text.to_owned()
}

/// The state of the motors when they are armed
const ARMED: f64 = 2.0;

/// The roll, the pitch and the yaw of the quaternions of a field, in degrees
fn turned(records: &Records, field: &str) -> [Vec<f64>; 3] {
    let [w, x, y, z] = [0, 1, 2, 3].map(|i| records.field(&format!("{field}[{i}]")));
    let mut turned = [const { Vec::new() }; 3];
    for i in 0..w.len() {
        let angles = angles([w[i], x[i], y[i], z[i]]);
        for (values, angle) in turned.iter_mut().zip(angles) {
            values.push(angle);
        }
    }
    turned
}
