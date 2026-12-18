//! The logs ArduPilot's autopilots record on their card, in the DataFlash format: in binary
//! (`.bin`) as they write them, or in text (`.log`) as ground stations convert them. Copter,
//! Plane, Rover and Sub write them alike, each with its own flight modes.
//!
//! - Each type of record has its own rate, from once to hundreds of times a second: the values
//!   are sampled ten times a second, between two records at most [`MAX_GAP`] apart.
//! - The times count microseconds since the autopilot started; the GPS tells the date, in its
//!   own time, which leap seconds put ahead of UTC.
//! - Several GPS, batteries or rangefinders are told apart by their instance: the first is the
//!   aircraft's, the others are packs of their own.
//! - The pitch stick sends a low pulse forward: it is turned around, as forward is positive.

mod codes;
mod dataflash;

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, TimeDelta, Utc};
use dronerefly_model::{
    Aircraft, Angle, Axis, BatteryChannel, BatteryId, Channel, Event, EventKind, EventOrigin, Flag,
    FlightData, FlightLog, LogMeta, Series, Severity, Source, StateCategory, StateValue, States,
    Stick, Timeline,
};

use crate::table::{headings, insert, on_ground};
use crate::{Confidence, ImportContext, ImportError, Importer, Needs, IMPORTER};
use codes::Vehicle;
use dataflash::{Keep, Log, Messages};

/// Seconds between two frames
const STEP: f64 = 0.1;
/// Seconds between two records of a value beyond which it is missing between them
const MAX_GAP: f64 = 3.0;
/// Frames beyond which the times of a log can't be right: 55 hours
const MAX_FRAMES: usize = 2_000_000;
/// Seconds within which a message said again isn't an event of its own
const SAME_MESSAGE: f64 = 30.0;

const RC: [&str; 17] = [
    "TimeUS", "C1", "C2", "C3", "C4", "C5", "C6", "C7", "C8", "C9", "C10", "C11", "C12", "C13",
    "C14", "C15", "C16",
];
const CELLS: [&str; 17] = [
    "TimeUS", "Instance", "Inst", "V1", "V2", "V3", "V4", "V5", "V6", "V7", "V8", "V9", "V10",
    "V11", "V12", "V13", "V14",
];

/// The records read, and their fields
const KEEP: Keep = &[
    (
        "GPS",
        &[
            "TimeUS", "TimeMS", "I", "Status", "GMS", "GWk", "NSats", "Lat", "Lng", "Alt", "Spd",
            "GCrs", "VZ",
        ],
    ),
    ("POS", &["TimeUS", "Lat", "Lng", "Alt", "RelHomeAlt"]),
    ("ATT", &["TimeUS", "TimeMS", "Roll", "Pitch", "Yaw"]),
    ("XKF1", &["TimeUS", "C", "VN", "VE", "VD"]),
    ("NKF1", &["TimeUS", "VN", "VE", "VD"]),
    (
        "BAT",
        &[
            "TimeUS", "Inst", "Instance", "Volt", "Curr", "CurrTot", "Temp", "RemPct",
        ],
    ),
    ("BCL", &CELLS),
    ("MODE", &["TimeUS", "TimeMS", "Mode", "ModeNum", "Rsn"]),
    ("MSG", &["TimeUS", "TimeMS", "Message"]),
    ("ERR", &["TimeUS", "TimeMS", "Subsys", "ECode"]),
    ("EV", &["TimeUS", "TimeMS", "Id"]),
    ("ARM", &["TimeUS", "ArmState"]),
    ("PARM", &["TimeUS", "TimeMS", "Name", "Value"]),
    ("ORGN", &["TimeUS", "Type", "Lat", "Lng", "Alt"]),
    (
        "RFND",
        &["TimeUS", "Instance", "Inst", "Dist", "Stat", "Orient"],
    ),
    ("RCIN", &RC),
];

/// The fields that tell the instance of a record, the first of which is 0
const INSTANCE: [&str; 4] = ["I", "Inst", "Instance", "C"];

pub struct ArduPilotImporter;

impl Importer for ArduPilotImporter {
    fn format(&self) -> &'static str {
        "ArduPilot log"
    }

    fn sniff(&self, _name: &str, head: &[u8]) -> Confidence {
        match dataflash::is_binary(head) || dataflash::is_text(head) {
            true => Confidence::Sure,
            false => Confidence::No,
        }
    }

    fn needs(&self, _bytes: &[u8]) -> Result<Needs, ImportError> {
        Ok(Needs::Nothing)
    }

    fn import(&self, bytes: &[u8], _ctx: &ImportContext) -> Result<FlightLog, ImportError> {
        let log = match dataflash::is_binary(bytes) {
            true => dataflash::read_binary(bytes, KEEP),
            false if dataflash::is_text(bytes) => dataflash::read_text(bytes, KEEP),
            false => return Err(parse("not an ArduPilot log")),
        };
        let flight = Flight::new(&log)?;
        let timeline = Timeline::new(flight.date(), flight.frame_times());
        FlightLog::try_new(FlightData {
            meta: flight.meta(self.format()),
            series: flight.series(),
            states: flight.states(),
            events: flight.events(),
            traffic: Vec::new(),
            timeline,
        })
        .map_err(parse)
    }
}

fn parse(error: impl ToString) -> ImportError {
    ImportError::Parse(error.to_string())
}

/// Values at times, in seconds since the first frame
type Track = Vec<(f64, f64)>;

/// Which records of a type to keep
type Filter<'f> = &'f dyn Fn(&Messages, usize) -> bool;

struct Flight<'a> {
    log: &'a Log,
    /// Microseconds of the first frame
    start: f64,
    frames: usize,
    vehicle: Option<Vehicle>,
    /// The last value of each parameter
    parameters: HashMap<String, f64>,
}

impl<'a> Flight<'a> {
    fn new(log: &'a Log) -> Result<Self, ImportError> {
        // The records of the aircraft's state, not those of its start, set the span of the flight
        let span = |names: &[&str]| {
            let times = names
                .iter()
                .filter_map(|name| log.messages.get(*name)?.times());
            let times = times.flatten().filter(|t| t.is_finite() && *t > 0.0);
            times.fold(None, |span: Option<(f64, f64)>, t| {
                Some(span.map_or((t, t), |(first, last)| (first.min(t), last.max(t))))
            })
        };
        let (start, end) = span(&["ATT", "GPS", "POS", "BAT", "RCIN", "XKF1", "NKF1"])
            .or_else(|| span(&["MODE", "MSG", "EV", "ERR"]))
            .ok_or_else(|| parse("the log has no records of the aircraft"))?;
        let frames = ((end - start) / 1e6 / STEP).floor() as usize + 1;
        if frames > MAX_FRAMES {
            return Err(parse("the times of the log are out of range"));
        }

        let mut flight = Flight {
            log,
            start,
            frames,
            vehicle: None,
            parameters: HashMap::new(),
        };
        flight.vehicle = flight
            .messages()
            .iter()
            .find_map(|(_, m)| Vehicle::of_firmware(m));
        if let Some(parm) = log.messages.get("PARM") {
            let names = parm.texts("Name").unwrap_or_default();
            let values = parm.numbers("Value").unwrap_or_default();
            for (name, value) in names.iter().zip(values) {
                flight.parameters.insert(name.clone(), *value);
            }
        }
        Ok(flight)
    }

    fn frame_times(&self) -> Vec<f64> {
        (0..self.frames).map(|i| i as f64 * STEP).collect()
    }

    /// Seconds since the first frame of a time of the log
    fn seconds(&self, micros: f64) -> f64 {
        (micros - self.start) / 1e6
    }

    fn get(&self, name: &str) -> Option<&'a Messages> {
        self.log.messages.get(name).filter(|m| m.len() > 0)
    }

    /// The rows of a type of record, in the order of their times, with their time in seconds
    fn rows(&self, name: &str, keep: impl Fn(&Messages, usize) -> bool) -> Vec<(f64, usize)> {
        let Some(messages) = self.get(name) else {
            return Vec::new();
        };
        let times = messages.times().unwrap_or_default();
        let mut rows: Vec<_> = (0..messages.len())
            // Records of the start can have no time yet
            .filter(|&row| times.get(row).is_some_and(|t| t.is_finite() && *t >= 0.0))
            .filter(|&row| keep(messages, row))
            .map(|row| (self.seconds(times[row]), row))
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows
    }

    /// The values of a field over time, without those missing
    fn track(&self, name: &str, field: &str, keep: impl Fn(&Messages, usize) -> bool) -> Track {
        let Some(values) = self.get(name).and_then(|m| m.numbers(field)) else {
            return Vec::new();
        };
        let rows = self.rows(name, keep);
        let track = rows.into_iter().map(|(t, row)| (t, values[row]));
        track.filter(|(_, value)| value.is_finite()).collect()
    }

    /// The values at each frame, in a line between the records around
    fn sampled(&self, track: &Track) -> Vec<f64> {
        self.at_frames(track, |a, b, ratio| a + (b - a) * ratio)
    }

    /// Angles at each frame, the short way round between the records around
    fn angles(&self, track: &Track) -> Vec<f64> {
        self.at_frames(track, |a, b, ratio| {
            let turn = (b - a + 180.0).rem_euclid(360.0) - 180.0;
            a + turn * ratio
        })
    }

    fn at_frames(&self, track: &Track, between: impl Fn(f64, f64, f64) -> f64) -> Vec<f64> {
        let mut values = vec![f64::NAN; self.frames];
        if track.is_empty() {
            return values;
        }
        let mut next = 0;
        for (frame, value) in values.iter_mut().enumerate() {
            let t = frame as f64 * STEP;
            while next < track.len() && track[next].0 < t {
                next += 1;
            }
            // The record at the time, else those before and after it
            if let Some(&(_, at)) = track.get(next).filter(|(at, _)| *at == t) {
                *value = at;
                continue;
            }
            let (Some(before), Some(after)) = (next.checked_sub(1), track.get(next)) else {
                continue;
            };
            let (a, b) = (track[before], *after);
            if b.0 - a.0 <= MAX_GAP {
                *value = between(a.1, b.1, (t - a.0) / (b.0 - a.0));
            }
        }
        values
    }

    /// The last value at or before each frame, the first one before it
    fn held(&self, track: &Track) -> Vec<f64> {
        let mut values = Vec::with_capacity(self.frames);
        let mut next = 0;
        for frame in 0..self.frames {
            let t = frame as f64 * STEP;
            while next < track.len() && track[next].0 <= t {
                next += 1;
            }
            let at = next.checked_sub(1).or((!track.is_empty()).then_some(0));
            values.push(at.map_or(f64::NAN, |at| track[at].1));
        }
        values
    }

    /// The value at each frame of a parameter, as it was set from time to time
    fn parameter(&self, name: &str) -> Option<Vec<f64>> {
        let names = self.get("PARM")?.texts("Name")?;
        let track = self.track("PARM", "Value", |_, row| names[row] == name);
        (!track.is_empty()).then(|| self.held(&track))
    }

    fn messages(&self) -> Vec<(f64, &'a str)> {
        let Some(texts) = self.get("MSG").and_then(|m| m.texts("Message")) else {
            return Vec::new();
        };
        let rows = self.rows("MSG", |_, _| true);
        rows.into_iter()
            .map(|(t, row)| (t, texts[row].as_str()))
            .collect()
    }

    /// The date of the first frame, from the GPS's time: weeks since 6 January 1980, then
    /// milliseconds in the week. Many records tell it: their middle holds against a wrong one
    fn date(&self) -> Option<DateTime<Utc>> {
        let gps = self.get("GPS")?;
        let (weeks, millis) = (gps.numbers("GWk")?, gps.numbers("GMS")?);
        let status = gps.numbers("Status")?;
        let rows = self.rows("GPS", |_, row| status[row] >= 3.0 && weeks[row] > 0.0);
        let epoch = DateTime::from_timestamp(315_964_800, 0)?;
        let mut starts: Vec<_> = rows
            .iter()
            .map(|&(t, row)| {
                let gps_ms = weeks[row] * 604_800_000.0 + millis[row];
                let date = epoch + TimeDelta::milliseconds(gps_ms as i64);
                let utc = date - TimeDelta::seconds(leap_seconds(date));
                utc - TimeDelta::milliseconds((t * 1000.0).round() as i64)
            })
            .collect();
        starts.sort_unstable();
        starts.get(starts.len() / 2).copied()
    }

    fn meta(&self, format: &str) -> LogMeta {
        let messages = self.messages();
        let firmware = messages
            .iter()
            .find(|(_, m)| Vehicle::of_firmware(m).is_some());
        let frame = messages.iter().find_map(|(_, m)| m.strip_prefix("Frame:"));
        let quadplane = self.vehicle == Some(Vehicle::Plane)
            && self.parameters.get("Q_ENABLE").is_some_and(|v| *v > 0.0);
        let vehicle = match quadplane {
            true => Some("QuadPlane"),
            false => self.vehicle.map(Vehicle::name),
        };
        let model = match (vehicle, frame.map(str::trim)) {
            (Some(vehicle), Some(frame)) if !frame.is_empty() => Some(format!("{vehicle} {frame}")),
            (vehicle, _) => vehicle.map(str::to_owned),
        };
        LogMeta {
            source: Source {
                format: format.to_owned(),
                format_version: None,
                importer: IMPORTER.to_owned(),
                sha256: None,
            },
            aircraft: Aircraft {
                name: None,
                manufacturer: None,
                model,
                serial: None,
                firmware: firmware.map(|(_, m)| (*m).to_owned()),
            },
            ..LogMeta::default()
        }
    }

    fn series(&self) -> BTreeMap<Channel, Series> {
        let mut series = BTreeMap::new();
        let mut add = |channel, values: Vec<f64>| insert(&mut series, channel, Some(values));

        // The position the autopilot works out, else the GPS's
        let gps = |m: &Messages, row| first(m, row) && number(m, "Status", row) >= 3.0;
        let located =
            |m: &Messages, row| number(m, "Lat", row) != 0.0 || number(m, "Lng", row) != 0.0;
        let fixed = |m: &Messages, row| gps(m, row) && located(m, row);
        let (place, keep): (&str, Filter) = match self.track("POS", "Lat", located).is_empty() {
            false => ("POS", &located),
            true => ("GPS", &fixed),
        };
        add(
            Channel::Latitude,
            self.sampled(&self.track(place, "Lat", keep)),
        );
        add(
            Channel::Longitude,
            self.angles(&self.track(place, "Lng", keep)),
        );
        let altitude = self.track(place, "Alt", keep);
        add(Channel::AltitudeMsl, self.sampled(&altitude));

        let home = |m: &Messages, row| number(m, "Type", row) == 1.0 && located(m, row);
        add(
            Channel::HomeLatitude,
            self.held_from(&self.track("ORGN", "Lat", home)),
        );
        add(
            Channel::HomeLongitude,
            self.held_from(&self.track("ORGN", "Lng", home)),
        );
        let height = self.track("POS", "RelHomeAlt", located);
        let height = match height.is_empty() {
            false => self.sampled(&height),
            true => self.height_from(&self.sampled(&altitude), &self.track("ORGN", "Alt", home)),
        };
        add(Channel::HeightAboveTakeoff, height);

        // The speeds the autopilot works out, else the GPS's
        let core = |m: &Messages, row| first(m, row);
        let ekf = ["XKF1", "NKF1"]
            .into_iter()
            .find(|name| !self.track(name, "VN", core).is_empty());
        if let Some(ekf) = ekf {
            add(
                Channel::Velocity(Axis::North),
                self.sampled(&self.track(ekf, "VN", core)),
            );
            add(
                Channel::Velocity(Axis::East),
                self.sampled(&self.track(ekf, "VE", core)),
            );
            let down = self.sampled(&self.track(ekf, "VD", core));
            add(
                Channel::VerticalSpeed,
                down.into_iter().map(|v| -v).collect(),
            );
        } else {
            let speed = self.sampled(&self.track("GPS", "Spd", gps));
            let course = self.angles(&self.track("GPS", "GCrs", gps));
            let along = |f: fn(f64) -> f64| {
                let parts = speed.iter().zip(&course);
                parts
                    .map(|(speed, course)| speed * f(course.to_radians()))
                    .collect()
            };
            add(Channel::Velocity(Axis::North), along(f64::cos));
            add(Channel::Velocity(Axis::East), along(f64::sin));
            let down = self.sampled(&self.track("GPS", "VZ", gps));
            add(
                Channel::VerticalSpeed,
                down.into_iter().map(|v| -v).collect(),
            );
        }
        add(
            Channel::Satellites,
            self.held_from(&self.track("GPS", "NSats", first)),
        );

        add(
            Channel::Attitude(Angle::Roll),
            self.sampled(&self.track("ATT", "Roll", all)),
        );
        add(
            Channel::Attitude(Angle::Pitch),
            self.sampled(&self.track("ATT", "Pitch", all)),
        );
        let yaw = self.angles(&self.track("ATT", "Yaw", all));
        add(
            Channel::Attitude(Angle::Yaw),
            headings(Some(yaw)).unwrap_or_default(),
        );

        // Measured down, while it reads well
        let down = |m: &Messages, row| {
            let facing = m.numbers("Orient").is_none() || number(m, "Orient", row) == 25.0;
            let good = m.numbers("Stat").is_none() || number(m, "Stat", row) == 4.0;
            facing && good && first(m, row)
        };
        add(
            Channel::HeightAboveGroundMeasured,
            self.sampled(&self.track("RFND", "Dist", down)),
        );

        if self.vehicle == Some(Vehicle::Copter) {
            // In centimeters, 0 to return at the height it is at
            if let Some(height) = self.parameter("RTL_ALT") {
                let height = height
                    .into_iter()
                    .map(|cm| if cm > 0.0 { cm / 100.0 } else { f64::NAN });
                add(Channel::ReturnHomeHeight, height.collect());
            }
        }

        for (channel, values) in self.batteries().into_iter().chain(self.sticks()) {
            add(channel, values);
        }
        series
    }

    /// The height above the home point, from the altitudes: without one, above where the motors
    /// were armed, else where the altitude was first known
    fn height_from(&self, altitudes: &[f64], home: &Track) -> Vec<f64> {
        let home = match home.is_empty() {
            false => self.held(home),
            true => {
                let armed = self.motors_on().and_then(|on| on.iter().position(|on| *on));
                let known = |from: usize| altitudes.iter().skip(from).find(|a| !a.is_nan());
                let at = armed.and_then(known).or_else(|| known(0));
                vec![at.copied().unwrap_or(f64::NAN); self.frames]
            }
        };
        altitudes
            .iter()
            .zip(home)
            .map(|(altitude, home)| altitude - home)
            .collect()
    }

    /// The last value at or before each frame, missing before the first
    fn held_from(&self, track: &Track) -> Vec<f64> {
        let mut values = self.held(track);
        let first = track.first().map_or(f64::INFINITY, |(t, _)| *t);
        let before = (first / STEP).ceil().max(0.0) as usize;
        values.iter_mut().take(before).for_each(|v| *v = f64::NAN);
        values
    }

    fn batteries(&self) -> Vec<(Channel, Vec<f64>)> {
        let mut channels = Vec::new();
        let Some(bat) = self.get("BAT") else {
            return channels;
        };
        let mut instances: Vec<i64> = (0..bat.len()).map(|row| instance(bat, row)).collect();
        instances.sort_unstable();
        instances.dedup();
        for which in instances {
            let id = match which {
                0 => BatteryId::Total,
                _ => BatteryId::Pack(which as u8 + 1),
            };
            let mut add = |channel, values: Vec<f64>| {
                channels.push((Channel::Battery(id, channel), values));
            };
            let this = |m: &Messages, row| instance(m, row) == which;
            let positive = |track: Track| track.into_iter().filter(|(_, v)| *v > 0.0).collect();
            add(
                BatteryChannel::Voltage,
                self.sampled(&positive(self.track("BAT", "Volt", this))),
            );
            add(
                BatteryChannel::Current,
                self.sampled(&self.track("BAT", "Curr", this)),
            );
            let temperature = self.track("BAT", "Temp", this);
            if temperature.iter().any(|(_, v)| *v != 0.0) {
                add(BatteryChannel::Temperature, self.sampled(&temperature));
            }

            // In milliampere-hours, as set
            let capacity = match which {
                0 => "BATT_CAPACITY".to_owned(),
                _ => format!("BATT{}_CAPACITY", which + 1),
            };
            let capacity = self.parameters.get(&capacity).copied().filter(|c| *c > 0.0);
            let used = self.sampled(&self.track("BAT", "CurrTot", this));
            let percent = self.track("BAT", "RemPct", this);
            let percent: Track = percent.into_iter().filter(|(_, v)| *v <= 100.0).collect();
            match (percent.iter().any(|(_, v)| *v > 0.0), capacity) {
                (true, _) => add(BatteryChannel::ChargeLevel, self.sampled(&percent)),
                (false, Some(capacity)) => {
                    let level = used
                        .iter()
                        .map(|used| (100.0 * (1.0 - used / capacity)).clamp(0.0, 100.0));
                    add(BatteryChannel::ChargeLevel, level.collect());
                }
                _ => {}
            }
            if let Some(capacity) = capacity {
                let left = used.iter().map(|used| (capacity - used).max(0.0));
                add(BatteryChannel::RemainingCapacity, left.collect());
            }

            // In millivolts, 0 or 65535 for the cells there aren't
            for cell in 1..=14u8 {
                let field = format!("V{cell}");
                let track = self.track("BCL", &field, this);
                let track: Track = track
                    .into_iter()
                    .filter(|(_, mv)| *mv > 0.0 && *mv < 65535.0)
                    .map(|(t, mv)| (t, mv / 1000.0))
                    .collect();
                if !track.is_empty() {
                    add(BatteryChannel::CellVoltage(cell), self.sampled(&track));
                }
            }
        }
        channels
    }

    /// The sticks, from the pulses of the channels they are mapped to, between their minimum and
    /// maximum as calibrated
    fn sticks(&self) -> Vec<(Channel, Vec<f64>)> {
        let mut sticks = Vec::new();
        for (stick, map, default) in [
            (Stick::Roll, "RCMAP_ROLL", 1.0),
            (Stick::Pitch, "RCMAP_PITCH", 2.0),
            (Stick::Throttle, "RCMAP_THROTTLE", 3.0),
            (Stick::Yaw, "RCMAP_YAW", 4.0),
        ] {
            let channel = self.parameters.get(map).copied().unwrap_or(default) as usize;
            let parameter = |name: &str, default: f64| {
                let name = format!("RC{channel}_{name}");
                self.parameters.get(&name).copied().unwrap_or(default)
            };
            let (min, trim, max) = (
                parameter("MIN", 1100.0),
                parameter("TRIM", 1500.0),
                parameter("MAX", 1900.0),
            );
            let reversed = parameter("REVERSED", 0.0) > 0.0;
            // The throttle is often trimmed at its minimum: only the others turn around their trim
            let calibrated = match stick {
                Stick::Throttle => min < max,
                _ => min < trim && trim < max,
            };
            if !calibrated {
                continue;
            }
            let pulses = self.track("RCIN", &format!("C{channel}"), all);
            // No pulse without a receiver
            let pulses: Track = pulses
                .into_iter()
                .filter(|(_, pwm)| *pwm >= 800.0)
                .collect();
            let values = self.sampled(&pulses).into_iter().map(|pwm| {
                let value = match stick {
                    Stick::Throttle => (pwm - min) / (max - min) * 2.0 - 1.0,
                    _ if pwm >= trim => (pwm - trim) / (max - trim),
                    _ => (pwm - trim) / (trim - min),
                };
                let value = match (stick == Stick::Pitch) != reversed {
                    true => -value,
                    false => value,
                };
                value.clamp(-1.0, 1.0)
            });
            sticks.push((Channel::Stick(stick), values.collect()));
        }
        sticks
    }

    fn states(&self) -> BTreeMap<Channel, States> {
        let mut states = BTreeMap::new();
        let mut add = |channel, values: Vec<StateValue>| {
            if !values.is_empty() {
                states.insert(channel, States::from_frames(values));
            }
        };

        let mode = match self.get("MODE").and_then(|m| m.numbers("ModeNum")) {
            Some(_) => "ModeNum",
            None => "Mode",
        };
        let modes = self.track("MODE", mode, all);
        if !modes.is_empty() {
            let values = self.held(&modes).into_iter().map(|number| {
                let number = number as i64;
                let known = self
                    .vehicle
                    .and_then(|vehicle| codes::flight_mode(vehicle, number));
                let (label, category) = known.unwrap_or(("Unknown", StateCategory::Other));
                StateValue::new(label, category).with_code(number)
            });
            add(Channel::FlightMode, values.collect());
        }

        if let Some(armed) = self.motors_on() {
            add(
                Channel::MotorsOn,
                armed.into_iter().map(StateValue::bool).collect(),
            );
        }
        // A rover drives, even up a hill
        if self.vehicle == Some(Vehicle::Rover) {
            add(Channel::OnGround, vec![on_ground(false); self.frames]);
        } else if let Some(landed) = self.landed() {
            add(
                Channel::OnGround,
                landed
                    .into_iter()
                    .map(|landed| on_ground(!landed))
                    .collect(),
            );
        }

        let status = self.track("GPS", "Status", first);
        if !status.is_empty() {
            let status = self.held(&status);
            if status.iter().any(|s| *s < 3.0) {
                let values = status.iter().map(|status| match *status as i64 {
                    0 => StateValue::new("No GPS", StateCategory::On),
                    1 => StateValue::new("No fix", StateCategory::On),
                    2 => StateValue::new("2D fix only", StateCategory::On),
                    _ => StateValue::new("None", StateCategory::Off),
                });
                add(Channel::GnssUnused, values.collect());
            }
            if status.iter().any(|s| *s >= 4.0) {
                let values = status.iter().map(|status| match *status as i64 {
                    4 => StateValue::new("DGPS", StateCategory::On),
                    5 => StateValue::new("RTK float", StateCategory::On),
                    6 => StateValue::new("RTK fixed", StateCategory::On),
                    _ => StateValue::new("None", StateCategory::Off),
                });
                add(Channel::RtkSolution, values.collect());
            }
        }

        // From the messages that warn of them, until the end
        for (flag, words) in [
            (Flag::LowBattery, "is low"),
            (Flag::CriticalBattery, "is critical"),
        ] {
            let at = self.messages().into_iter().find(|(_, m)| {
                let m = m.to_lowercase();
                m.contains("battery") && m.contains(words)
            });
            if let Some((t, _)) = at {
                let from = (t / STEP).ceil().max(0.0) as usize;
                add(
                    Channel::Flag(flag),
                    (0..self.frames)
                        .map(|i| StateValue::bool(i >= from))
                        .collect(),
                );
            }
        }
        states
    }

    /// Whether the motors are armed at each frame. An autopilot that records only once armed
    /// starts its log after the arming: the first change tells what it was before. One that
    /// records disarmed too, and never armed, says nothing of it
    fn motors_on(&self) -> Option<Vec<bool>> {
        let armed = self.armed();
        let Some(&(first, was)) = armed.first() else {
            let records_disarmed = self
                .parameters
                .get("LOG_DISARMED")
                .is_some_and(|v| *v > 0.0);
            return records_disarmed.then(|| vec![false; self.frames]);
        };
        let mut held = self.held(&armed);
        let from = (first / STEP).ceil().max(0.0) as usize;
        held.iter_mut().take(from).for_each(|v| *v = 1.0 - was);
        Some(held.into_iter().map(|v| v > 0.0).collect())
    }

    /// Whether the aircraft is on the ground at each frame, from the events of its landing
    /// detector: on the ground while disarmed too
    fn landed(&self) -> Option<Vec<bool>> {
        let events = self.track("EV", "Id", all);
        let landed: Track = events
            .into_iter()
            .filter_map(|(t, id)| match id as i64 {
                18 => Some((t, 1.0)),
                28 => Some((t, 0.0)),
                _ => None,
            })
            .collect();
        let &(first, was) = landed.first()?;
        let mut held = self.held(&landed);
        let from = (first / STEP).ceil().max(0.0) as usize;
        held.iter_mut().take(from).for_each(|v| *v = 1.0 - was);
        let armed = self.motors_on().unwrap_or_else(|| vec![true; self.frames]);
        Some(
            held.iter()
                .zip(armed)
                .map(|(landed, armed)| *landed > 0.0 || !armed)
                .collect(),
        )
    }

    /// 1 when armed, 0 when not: from the records of the arming, else from the events
    fn armed(&self) -> Track {
        let armed = self.track("ARM", "ArmState", all);
        if !armed.is_empty() {
            return armed;
        }
        let events = self.track("EV", "Id", all);
        let armed = events.into_iter().filter_map(|(t, id)| match id as i64 {
            10 | 15 => Some((t, 1.0)),
            11 => Some((t, 0.0)),
            _ => None,
        });
        armed.collect()
    }

    fn events(&self) -> Vec<Event> {
        let last = (self.frames - 1) as f64 * STEP;
        let mut events = Vec::new();
        let mut push = |t: f64, kind, severity, message: String| {
            events.push(Event {
                t: t.clamp(0.0, last),
                kind,
                severity,
                message: Some(message),
                value: None,
                count: 1,
                origin: EventOrigin::Recorded,
            });
        };

        let mut said: HashMap<&str, f64> = HashMap::new();
        for (t, message) in self.messages() {
            let again = said
                .insert(message, t)
                .is_some_and(|before| t - before < SAME_MESSAGE);
            if !again && !message.is_empty() {
                push(t, EventKind::Message, severity(message), message.to_owned());
            }
        }
        if let Some(err) = self.get("ERR") {
            for (t, row) in self.rows("ERR", |_, _| true) {
                let (subsystem, code) = (number(err, "Subsys", row), number(err, "ECode", row));
                let (severity, message) = codes::error(subsystem as i64, code as i64);
                push(t, EventKind::Message, severity, message);
            }
        }
        for (t, id) in self.track("EV", "Id", all) {
            if let Some((severity, message)) = codes::event(id as i64) {
                push(t, EventKind::Message, severity, message.to_owned());
            }
        }
        if let Some(mode) = self.get("MODE") {
            let number = match mode.numbers("ModeNum") {
                Some(_) => "ModeNum",
                None => "Mode",
            };
            for (t, row) in self.rows("MODE", |_, _| true) {
                let Some(reason) = codes::mode_reason(self::number(mode, "Rsn", row) as i64) else {
                    continue;
                };
                let code = self::number(mode, number, row) as i64;
                let name = self.vehicle.and_then(|v| codes::flight_mode(v, code));
                let name = name.map_or_else(|| format!("Mode {code}"), |(name, _)| name.to_owned());
                push(
                    t,
                    EventKind::AutomaticAction,
                    Severity::Warning,
                    format!("{name} on {reason}"),
                );
            }
        }
        events.sort_by(|a, b| a.t.total_cmp(&b.t));
        events
    }
}

/// The value of a field in a row, NaN without it
fn number(messages: &Messages, field: &str, row: usize) -> f64 {
    messages
        .numbers(field)
        .map_or(f64::NAN, |values| values[row])
}

/// The instance of a row, 0 in the records of a type that has one
fn instance(messages: &Messages, row: usize) -> i64 {
    let field = INSTANCE.iter().find_map(|field| messages.numbers(field));
    field.map_or(0, |values| values[row] as i64)
}

fn first(messages: &Messages, row: usize) -> bool {
    instance(messages, row) == 0
}

fn all(_: &Messages, _: usize) -> bool {
    true
}

/// How serious a message of the autopilot is, from its words: it doesn't record it
fn severity(message: &str) -> Severity {
    let message = message.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| message.contains(word));
    if has(&["cleared", "resolved", " off"]) {
        Severity::Info
    } else if has(&[
        "crash",
        "thrust loss",
        "emergency",
        "parachute",
        "watchdog",
        "internal error",
    ]) {
        Severity::Critical
    } else if message.starts_with("prearm") || message.starts_with("arm:") {
        Severity::Caution
    } else if has(&[
        "failsafe",
        "glitch",
        "fail",
        "error",
        "bad ",
        "lost",
        "critical",
        "low",
        "vibration",
    ]) {
        Severity::Warning
    } else if has(&["warning"]) {
        Severity::Caution
    } else {
        Severity::Info
    }
}

/// Seconds the GPS's time is ahead of UTC at a date
fn leap_seconds(date: DateTime<Utc>) -> i64 {
    let since = |year, month| {
        date >= chrono::NaiveDate::from_ymd_opt(year, month, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
    };
    match () {
        _ if since(2017, 1) => 18,
        _ if since(2015, 7) => 17,
        _ if since(2012, 7) => 16,
        _ if since(2009, 1) => 15,
        _ => 14,
    }
}

#[cfg(test)]
mod tests {
    use super::dataflash::tests::{format, record};
    use super::*;

    /// A copter that arms, takes off north at 2 m/s to 10 m, warns of its battery and lands
    fn log() -> Vec<u8> {
        let mut log = format(130, "MSG", "QZ", "TimeUS,Message");
        log.extend(format(
            131,
            "GPS",
            "QBBIHBLLeffff",
            "TimeUS,I,Status,GMS,GWk,NSats,Lat,Lng,Alt,Spd,GCrs,VZ,U",
        ));
        log.extend(format(132, "ATT", "QccCc", "TimeUS,Roll,Pitch,Yaw,DesYaw"));
        log.extend(format(133, "MODE", "QMBB", "TimeUS,Mode,ModeNum,Rsn"));
        log.extend(format(134, "EV", "QB", "TimeUS,Id"));
        log.extend(format(135, "BAT", "QBfff", "TimeUS,Inst,Volt,Curr,CurrTot"));
        log.extend(format(136, "PARM", "QNf", "TimeUS,Name,Value"));
        log.extend(format(137, "POS", "QLLff", "TimeUS,Lat,Lng,Alt,RelHomeAlt"));
        log.extend(format(138, "RCIN", "QHHHH", "TimeUS,C1,C2,C3,C4"));
        let s = 1e6;
        log.extend(record(
            130,
            "QZ",
            &[s],
            Some("ArduCopter V4.6.3 (3fc7011a)"),
        ));
        log.extend(record(130, "QZ", &[s], Some("Frame: QUAD/X")));
        let parameter = |name: &str, value: f64| {
            let mut record = record(136, "QN", &[s], Some(name));
            record.extend((value as f32).to_le_bytes());
            record
        };
        log.extend(parameter("BATT_CAPACITY", 5000.0));
        log.extend(parameter("RCMAP_PITCH", 2.0));
        log.extend(record(133, "QMBB", &[s, 5.0, 5.0, 1.0], None));
        for tenth in 0..=100 {
            let t = s + tenth as f64 * 0.1 * s;
            let flying = (20..80).contains(&tenth);
            let height = if flying { 10.0 } else { 0.0 };
            let lat = 48.0 + tenth as f64 * 1e-5;
            // 3 March 2025, 12:00:18 in the GPS's time: 12:00:00 UTC
            let gms = 86_400_000.0 + 12.0 * 3_600_000.0 + 18_000.0 + tenth as f64 * 100.0;
            log.extend(record(
                131,
                "QBBIHBLLeffff",
                &[
                    t,
                    0.0,
                    3.0,
                    gms,
                    2356.0,
                    12.0,
                    lat,
                    2.0,
                    100.0 + height,
                    2.0,
                    0.0,
                    0.0,
                    0.0,
                ],
                None,
            ));
            log.extend(record(
                131,
                "QBBIHBLLeffff",
                &[
                    t, 1.0, 1.0, gms, 2356.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
                ],
                None,
            ));
            let yaw = if tenth % 2 == 0 { 359.0 } else { 1.0 };
            log.extend(record(132, "QccCc", &[t, 1.5, -5.0, yaw, 0.0], None));
            log.extend(record(
                137,
                "QLLff",
                &[t, lat, 2.0, 100.0 + height, height],
                None,
            ));
            log.extend(record(
                135,
                "QBfff",
                &[t, 0.0, 16.0, 20.0, tenth as f64 * 10.0],
                None,
            ));
            log.extend(record(
                138,
                "QHHHH",
                &[t, 1500.0, 1100.0, 1900.0, 1700.0],
                None,
            ));
        }
        log.extend(record(134, "QB", &[1.5 * s, 25.0], None));
        log.extend(record(134, "QB", &[2.0 * s, 10.0], None));
        log.extend(record(
            130,
            "QZ",
            &[6.0 * s],
            Some("Battery 1 is low 14.2V used 500 mAh"),
        ));
        log.extend(record(133, "QMBB", &[6.0 * s, 6.0, 6.0, 4.0], None));
        log.extend(record(134, "QB", &[10.5 * s, 11.0], None));
        log
    }

    fn import(bytes: &[u8]) -> FlightLog {
        ArduPilotImporter
            .import(bytes, &ImportContext::default())
            .unwrap()
    }

    #[test]
    fn the_records_are_sampled_ten_times_a_second() {
        let flight = import(&log());
        let at = |channel, t| flight.value_at(channel, t).unwrap();

        assert_eq!(flight.timeline.len(), 101);
        assert!((at(Channel::Latitude, 5.0) - 48.0005).abs() < 1e-9);
        assert_eq!(at(Channel::HeightAboveTakeoff, 5.0), 10.0);
        assert_eq!(at(Channel::AltitudeMsl, 5.0), 110.0);
        assert_eq!(at(Channel::Attitude(Angle::Roll), 5.0), 1.5);
        assert_eq!(at(Channel::Attitude(Angle::Pitch), 5.0), -5.0);
        assert_eq!(at(Channel::Satellites, 5.0), 12.0);
        let start = flight.timeline.start.unwrap();
        assert_eq!(start.to_rfc3339(), "2025-03-03T12:00:00+00:00");
    }

    #[test]
    fn the_yaw_turns_the_short_way_and_the_speed_comes_from_the_gps() {
        let flight = import(&log());

        let yaw = flight.series(Channel::Attitude(Angle::Yaw)).unwrap();
        assert!((0..101)
            .map(|i| yaw.get(i))
            .all(|yaw| !(2.0..358.0).contains(&yaw)));
        let north = flight
            .value_at(Channel::Velocity(Axis::North), 5.0)
            .unwrap();
        assert!((north - 2.0).abs() < 1e-6);
    }

    #[test]
    fn the_battery_charge_comes_from_its_capacity() {
        let flight = import(&log());
        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        let at = |channel, t| flight.value_at(battery(channel), t).unwrap();

        assert_eq!(at(BatteryChannel::Voltage, 5.0), 16.0);
        assert_eq!(at(BatteryChannel::ChargeLevel, 5.0), 90.0);
        assert_eq!(at(BatteryChannel::RemainingCapacity, 5.0), 4500.0);
        assert_eq!(
            flight
                .state_at(Channel::Flag(Flag::LowBattery), 4.0)
                .unwrap()
                .label,
            "Off"
        );
        assert_eq!(
            flight
                .state_at(Channel::Flag(Flag::LowBattery), 5.0)
                .unwrap()
                .label,
            "On"
        );
    }

    #[test]
    fn the_sticks_are_from_minus_one_to_one_forward_positive() {
        let flight = import(&log());
        let at = |stick, t| flight.value_at(Channel::Stick(stick), t).unwrap();

        assert_eq!(at(Stick::Roll, 5.0), 0.0);
        assert_eq!(at(Stick::Pitch, 5.0), 1.0);
        assert_eq!(at(Stick::Throttle, 5.0), 1.0);
        assert_eq!(at(Stick::Yaw, 5.0), 0.5);
    }

    #[test]
    fn the_modes_the_arming_and_the_messages_are_told() {
        let flight = import(&log());
        let state = |channel, t| flight.state_at(channel, t).unwrap().label.clone();

        assert_eq!(state(Channel::FlightMode, 1.0), "Loiter");
        assert_eq!(state(Channel::FlightMode, 6.0), "RTL");
        assert_eq!(state(Channel::MotorsOn, 0.5), "Off");
        assert_eq!(state(Channel::MotorsOn, 1.0), "On");
        assert_eq!(state(Channel::MotorsOn, 9.6), "Off");
        let messages: Vec<_> = flight
            .events
            .iter()
            .filter(|event| event.origin == EventOrigin::Recorded)
            .map(|event| (event.t, event.severity, event.message.as_deref().unwrap()))
            .collect();
        assert_eq!(
            messages,
            [
                (0.0, Severity::Info, "ArduCopter V4.6.3 (3fc7011a)"),
                (0.0, Severity::Info, "Frame: QUAD/X"),
                (0.5, Severity::Info, "Home set"),
                (
                    5.0,
                    Severity::Warning,
                    "Battery 1 is low 14.2V used 500 mAh"
                ),
                (5.0, Severity::Warning, "RTL on battery failsafe"),
            ]
        );
        let meta = &flight.meta;
        assert_eq!(meta.aircraft.model.as_deref(), Some("Copter QUAD/X"));
        assert_eq!(
            meta.aircraft.firmware.as_deref(),
            Some("ArduCopter V4.6.3 (3fc7011a)")
        );
    }

    #[test]
    fn its_logs_are_known_from_their_first_bytes() {
        let sniff = |head: &[u8]| ArduPilotImporter.sniff("00000042.BIN", head);

        assert_eq!(sniff(&log()), Confidence::Sure);
        assert_eq!(
            sniff(b"FMT, 128, 89, FMT, BBnNZ, Type,Length,Name,Format,Columns"),
            Confidence::Sure
        );
        assert_eq!(sniff(b"time,latitude"), Confidence::No);
    }
}
