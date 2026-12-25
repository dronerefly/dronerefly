//! The logs ArduPilot's autopilots record on their card, in the DataFlash format: in binary
//! (`.bin`) as they write them, or in text (`.log`) as ground stations convert them. Copter,
//! Plane, Rover and Sub write them alike, each with its own flight modes.
//!
//! - Each type of record has its own rate, from once to hundreds of times a second: each is a
//!   stream of its own, kept at its times. The home point and the settings, written once in a
//!   while, are read at the records of the position.
//! - The times count microseconds since the autopilot started; the GPS tells the date, in its
//!   own time, which leap seconds put ahead of UTC.
//! - Several GPS, batteries or rangefinders are told apart by their instance: the first is the
//!   aircraft's, the others are packs of their own.
//! - The pitch stick sends a low pulse forward: it is turned around, as forward is positive.

mod codes;
mod dataflash;
mod tuning;

use std::collections::{BTreeMap, HashMap};

use dronerefly_model::{
    Aircraft, Airframe, Angle, Axis, BatteryChannel, BatteryId, BodyAxis, Channel, EkfTest, Event,
    EventKind, EventOrigin, Flag, Flight, FlightData, Link, LogMeta, RecordedBy, Severity, Source,
    StateCategory, StateValue, States, Stick, Stream, Values,
};
use jiff::civil;
use jiff::tz::Offset;
use jiff::{SignedDuration, Timestamp};

use crate::table::{headings, insert, on_ground, ratios};
use crate::tracks::{self, Track};
use crate::{Confidence, ImportContext, ImportError, Importer, Needs, IMPORTER};
use codes::Vehicle;
use dataflash::{Keep, Log, Messages};

/// Seconds beyond which the times of a log can't be right: 55 hours
const MAX_SECONDS: f64 = 200_000.0;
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
    (
        "ATT",
        &[
            "TimeUS", "TimeMS", "Roll", "Pitch", "Yaw", "DesRoll", "DesPitch", "DesYaw",
        ],
    ),
    ("XKF1", &["TimeUS", "C", "VN", "VE", "VD"]),
    ("NKF1", &["TimeUS", "VN", "VE", "VD"]),
    ("XKF2", &["TimeUS", "C", "VWN", "VWE"]),
    ("NKF2", &["TimeUS", "C", "VWN", "VWE"]),
    ("RSSI", &["TimeUS", "RXRSSI"]),
    ("RAD", &["TimeUS", "RSSI", "RemRSSI"]),
    (
        "MNT",
        &["TimeUS", "I", "Instance", "Roll", "Pitch", "YawB", "YawE"],
    ),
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
    ("RATE", &["TimeUS", "RDes", "R", "PDes", "P", "YDes", "Y"]),
    ("PIDR", &tuning::PID),
    ("PIDP", &tuning::PID),
    ("PIDY", &tuning::PID),
    ("PIQR", &tuning::PID),
    ("PIQP", &tuning::PID),
    ("PIQY", &tuning::PID),
    ("RCOU", &tuning::OUTPUTS),
    ("ESC", &["TimeUS", "Instance", "RPM"]),
    (
        "IMU",
        &[
            "TimeUS", "I", "Instance", "GyrX", "GyrY", "GyrZ", "AccX", "AccY", "AccZ",
        ],
    ),
    (
        "VIBE",
        &["TimeUS", "IMU", "VibeX", "VibeY", "VibeZ", "Clip", "Clip0"],
    ),
    ("XKF4", &["TimeUS", "C", "SV", "SP", "SH", "SM"]),
    ("NKF4", &["TimeUS", "SV", "SP", "SH", "SM"]),
    ("MAG", &["TimeUS", "I", "MagX", "MagY", "MagZ"]),
    (
        "CTUN",
        &["TimeUS", "ThO", "ThH", "DAlt", "Alt", "DCRt", "CRt"],
    ),
    ("MOTB", &["TimeUS", "ThLimit"]),
    ("PSCN", &["TimeUS", "TPN", "TVN"]),
    ("PSCE", &["TimeUS", "TPE", "TVE"]),
    ("GPA", &["TimeUS", "I", "HAcc", "VAcc"]),
    ("ARSP", &["TimeUS", "I", "Airspeed"]),
    (
        "ISBH",
        &[
            "TimeUS", "N", "type", "instance", "mul", "smp_cnt", "SampleUS", "smp_rate",
        ],
    ),
    ("ISBD", &["TimeUS", "N", "seqno", "x", "y", "z"]),
];

/// The fields that tell the instance of a record, the first of which is 0
const INSTANCE: [&str; 5] = ["I", "Inst", "Instance", "C", "IMU"];

pub struct ArduPilotImporter;

impl Importer for ArduPilotImporter {
    fn id(&self) -> &'static str {
        "ardupilot"
    }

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

    fn import(&self, bytes: &[u8], _ctx: &ImportContext) -> Result<Flight, ImportError> {
        let log = match dataflash::is_binary(bytes) {
            true => dataflash::read_binary(bytes, KEEP),
            false if dataflash::is_text(bytes) => dataflash::read_text(bytes, KEEP),
            false => return Err(parse("not an ArduPilot log")),
        };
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
        Flight::try_new(data).map_err(parse)
    }
}

fn parse(error: impl ToString) -> ImportError {
    ImportError::Parse(error.to_string())
}

/// The records of a type kept for a stream: their rows, and their times in seconds
struct Records<'a> {
    messages: &'a Messages,
    rows: Vec<usize>,
    t: Vec<f64>,
}

impl Records<'_> {
    /// The values of a field, NaN where the log doesn't have it
    fn field(&self, field: &str) -> Vec<f64> {
        self.map(|messages, row| number(messages, field, row))
    }

    fn map(&self, value: impl Fn(&Messages, usize) -> f64) -> Vec<f64> {
        self.rows
            .iter()
            .map(|&row| value(self.messages, row))
            .collect()
    }

    /// What holds at the time of each record
    fn held(&self, track: &[(f64, f64)]) -> Vec<f64> {
        self.t.iter().map(|&t| tracks::held_at(track, t)).collect()
    }
}

/// The channels of a stream, gathered
#[derive(Default)]
struct Channels(BTreeMap<Channel, Values>);

impl Channels {
    fn add(&mut self, channel: Channel, values: Vec<f64>) {
        insert(&mut self.0, channel, Some(values));
    }

    /// The stream of the records, unless none of its channels has a value
    fn stream(self, name: &str, records: &Records) -> Option<Stream> {
        (!self.0.is_empty()).then(|| Stream::sampled(name, records.t.clone(), self.0))
    }
}

struct Reading<'a> {
    log: &'a Log,
    /// Microseconds of the start of the flight
    start: f64,
    /// Seconds of its end
    end: f64,
    vehicle: Option<Vehicle>,
    /// The last value of each parameter
    parameters: HashMap<String, f64>,
}

/// Meters off from which a GPS has no position
const LOST: f64 = 100.0;

/// Whether some value is known and isn't 0: what isn't measured is often left at 0
fn measured(values: &[f64]) -> bool {
    values.iter().any(|v| v.is_finite() && *v != 0.0)
}

impl<'a> Reading<'a> {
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
        let end = (end - start) / 1e6;
        if end > MAX_SECONDS {
            return Err(parse("the times of the log are out of range"));
        }

        let mut flight = Reading {
            log,
            start,
            end,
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

    /// Seconds since the start of the flight of a time of the log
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

    /// The records of a type that `keep` keeps within the flight, none without any
    fn records(&self, name: &str, keep: impl Fn(&Messages, usize) -> bool) -> Option<Records<'a>> {
        let messages = self.get(name)?;
        let rows = self.rows(name, keep);
        let within = rows
            .into_iter()
            .filter(|(t, _)| (0.0..=self.end).contains(t));
        let (t, rows): (Vec<f64>, Vec<usize>) = within.unzip();
        (!t.is_empty()).then_some(Records { messages, rows, t })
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

    /// The values of a parameter, as it was set from time to time
    fn parameter(&self, name: &str) -> Track {
        let Some(names) = self.get("PARM").and_then(|m| m.texts("Name")) else {
            return Vec::new();
        };
        self.track("PARM", "Value", |_, row| names[row] == name)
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

    /// The date of the start of the flight, from the GPS's time: weeks since 6 January 1980, then
    /// milliseconds in the week. Many records tell it: their middle holds against a wrong one
    fn date(&self) -> Option<Timestamp> {
        let gps = self.get("GPS")?;
        let (weeks, millis) = (gps.numbers("GWk")?, gps.numbers("GMS")?);
        let status = gps.numbers("Status")?;
        let rows = self.rows("GPS", |_, row| status[row] >= 3.0 && weeks[row] > 0.0);
        let epoch = Timestamp::from_second(315_964_800).ok()?;
        let mut starts: Vec<_> = rows
            .iter()
            .filter_map(|&(t, row)| {
                let gps_ms = weeks[row] * 604_800_000.0 + millis[row];
                let date = epoch.checked_add(SignedDuration::from_millis(gps_ms as i64));
                let date = date.ok()?;
                let since = SignedDuration::from_millis((t * 1000.0).round() as i64);
                let leap = SignedDuration::from_secs(leap_seconds(date));
                date.checked_sub(leap).ok()?.checked_sub(since).ok()
            })
            .collect();
        starts.sort_unstable();
        starts.get(starts.len() / 2).copied()
    }

    /// The shape of the vehicle, from its firmware and its frame's class: that of a multicopter
    /// only in X, as those whose rotors lie otherwise aren't drawn as theirs
    fn airframe(&self) -> Option<Airframe> {
        let set = |name| self.parameters.get(name).map(|value| *value as i64);
        let class = set("FRAME_CLASS");
        match self.vehicle? {
            Vehicle::Copter => match class? {
                6 | 11 | 13 => Some(Airframe::Helicopter),
                7 => Some(Airframe::Tri),
                _ if set("FRAME_TYPE") != Some(1) => None,
                1 => Some(Airframe::Quad),
                2 => Some(Airframe::Hexa),
                3 => Some(Airframe::Octo),
                4 => Some(Airframe::OctoQuad),
                _ => None,
            },
            Vehicle::Plane if set("Q_ENABLE").is_some_and(|on| on > 0) => Some(Airframe::Vtol),
            Vehicle::Plane => Some(Airframe::Plane),
            // The others are boats and balancing robots
            Vehicle::Rover => matches!(class, None | Some(0 | 1)).then_some(Airframe::Rover),
            Vehicle::Sub => None,
        }
    }

    fn meta(&self, importer: &dyn Importer) -> LogMeta {
        let messages = self.messages();
        let firmware = messages
            .iter()
            .find(|(_, m)| Vehicle::of_firmware(m).is_some());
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
                firmware: firmware.map(|(_, m)| (*m).to_owned()),
                airframe: self.airframe(),
            },
            ..LogMeta::default()
        }
    }

    /// The strength of the links, in percent: the receiver's of the remote (`RSSI`, from 0 to 1,
    /// below 0 unknown), else what the telemetry radio on board receives, for the uplink; what
    /// the one on the ground receives, for the downlink (`RAD`, from 0 to 255). A link that
    /// stays at 0 isn't measured.
    fn links(&self) -> Vec<Stream> {
        let mut streams = Vec::new();
        let remote = self.records("RSSI", all).map(|rssi| {
            let percent = rssi.field("RXRSSI").into_iter();
            let percent = percent.map(|v| if v >= 0.0 { v * 100.0 } else { f64::NAN });
            (rssi, percent.collect::<Vec<f64>>())
        });
        let remote = remote.filter(|(_, percent)| measured(percent));
        if let Some((rssi, percent)) = &remote {
            let mut channels = Channels::default();
            channels.add(Channel::Signal(Link::Uplink), percent.clone());
            streams.extend(channels.stream("rssi", rssi));
        }
        if let Some(radio) = self.records("RAD", all) {
            let percent = |field| -> Vec<f64> {
                radio
                    .field(field)
                    .into_iter()
                    .map(|v| v / 255.0 * 100.0)
                    .collect()
            };
            let mut channels = Channels::default();
            let (up, down) = (percent("RSSI"), percent("RemRSSI"));
            if remote.is_none() && measured(&up) {
                channels.add(Channel::Signal(Link::Uplink), up);
            }
            if measured(&down) {
                channels.add(Channel::Signal(Link::Downlink), down);
            }
            streams.extend(channels.stream("radio", &radio));
        }
        streams
    }

    /// The first gimbal's attitude, its heading from the north (`YawE`; the oldest logs' is
    /// from the nose, left out). A gimbal that never moves on the aircraft (`Roll`, `Pitch`,
    /// `YawB`) is none: the records are there without one, their heading the aircraft's.
    fn gimbal(&self) -> Option<Stream> {
        let mount = self.records("MNT", first)?;
        let mut channels = Channels::default();
        let moves = |values: &[f64]| {
            let mut known = values.iter().filter(|v| v.is_finite());
            known.next().is_some_and(|first| known.any(|v| v != first))
        };
        let (roll, pitch) = (mount.field("Roll"), mount.field("Pitch"));
        let yaw: Vec<f64> = mount
            .field("YawE")
            .into_iter()
            .map(|v| v.rem_euclid(360.0))
            .collect();
        if ![&roll, &pitch, &mount.field("YawB")]
            .into_iter()
            .any(|v| moves(v))
        {
            return None;
        }
        channels.add(Channel::Gimbal(Angle::Roll), roll);
        channels.add(Channel::Gimbal(Angle::Pitch), pitch);
        channels.add(Channel::Gimbal(Angle::Yaw), yaw);
        channels.stream("gimbal", &mount)
    }

    /// A stream per type of record: each at the times the autopilot wrote it
    fn streams(&self) -> Vec<Stream> {
        let mut streams = Vec::new();
        let located =
            |m: &Messages, row| number(m, "Lat", row) != 0.0 || number(m, "Lng", row) != 0.0;
        let fixed = |m: &Messages, row| number(m, "Status", row) >= 3.0;
        let home = |m: &Messages, row| number(m, "Type", row) == 1.0 && located(m, row);
        let ekf = ["XKF1", "NKF1"]
            .into_iter()
            .find_map(|name| Some((name, self.records(name, first)?)));

        // The position the autopilot works out, else the GPS's: the home point and the settings
        // that hold are read at its records
        let position = self.records("POS", located);
        let gps = self.records("GPS", first);
        let mut on_position = Channels::default();
        let mut on_gps = Channels::default();
        if let Some(gps) = &gps {
            on_gps.add(Channel::GnssSatellites, gps.field("NSats"));
            if ekf.is_none() {
                let usable = |value: fn(&Messages, usize) -> f64| {
                    gps.map(move |m, row| match fixed(m, row) {
                        true => value(m, row),
                        false => f64::NAN,
                    })
                };
                let speed = usable(|m, row| number(m, "Spd", row));
                let course = usable(|m, row| number(m, "GCrs", row).to_radians());
                let along = |f: fn(f64) -> f64| {
                    let parts = speed.iter().zip(&course);
                    parts.map(|(speed, course)| speed * f(*course)).collect()
                };
                on_gps.add(Channel::Velocity(Axis::North), along(f64::cos));
                on_gps.add(Channel::Velocity(Axis::East), along(f64::sin));
                let up = usable(|m, row| -number(m, "VZ", row));
                on_gps.add(Channel::VerticalSpeed, up);
            }
        }
        let (channels, records) = match (&position, &gps) {
            (Some(position), _) => (&mut on_position, Some(position)),
            (None, Some(gps)) => (&mut on_gps, Some(gps)),
            (None, None) => (&mut on_position, None),
        };
        if let Some(records) = records {
            let is_gps = position.is_none();
            let fix = |field: &'static str| {
                records.map(
                    move |m, row| match !is_gps || (fixed(m, row) && located(m, row)) {
                        true => number(m, field, row),
                        false => f64::NAN,
                    },
                )
            };
            let altitude = fix("Alt");
            channels.add(Channel::Latitude, fix("Lat"));
            channels.add(Channel::Longitude, fix("Lng"));
            let height = match records.messages.numbers("RelHomeAlt") {
                Some(_) => fix("RelHomeAlt"),
                None => self.height_from(records, &altitude, &self.track("ORGN", "Alt", home)),
            };
            channels.add(Channel::HeightAboveTakeoff, height);
            channels.add(Channel::AltitudeMsl, altitude);
            let latitude = self.track("ORGN", "Lat", home);
            let longitude = self.track("ORGN", "Lng", home);
            channels.add(Channel::HomeLatitude, records.held(&latitude));
            channels.add(Channel::HomeLongitude, records.held(&longitude));
            if self.vehicle == Some(Vehicle::Copter) {
                // In centimeters, 0 to return at the height it is at
                let height = records.held(&self.parameter("RTL_ALT"));
                let height = height
                    .into_iter()
                    .map(|cm| if cm > 0.0 { cm / 100.0 } else { f64::NAN });
                channels.add(Channel::ReturnHomeHeight, height.collect());
            }
            // The highest the fence allows above home, where it is on with its ceiling (the
            // first bit of its types)
            let held = |name| records.held(&self.parameter(name));
            let (on, types, ceiling) = (
                held("FENCE_ENABLE"),
                held("FENCE_TYPE"),
                held("FENCE_ALT_MAX"),
            );
            let limit: Vec<f64> = (0..ceiling.len())
                .map(
                    |i| match on[i] > 0.0 && types[i] as i64 & 1 != 0 && ceiling[i] > 0.0 {
                        true => ceiling[i],
                        false => f64::NAN,
                    },
                )
                .collect();
            if limit.iter().any(|v| v.is_finite()) {
                channels.add(Channel::HeightLimit, limit);
            }
        }
        if let Some(position) = &position {
            streams.extend(on_position.stream("position", position));
        }
        if let Some(gps) = &gps {
            streams.extend(on_gps.stream("gps", gps));
        }

        // The speeds the autopilot works out
        if let Some((_, ekf)) = &ekf {
            let mut channels = Channels::default();
            channels.add(Channel::Velocity(Axis::North), ekf.field("VN"));
            channels.add(Channel::Velocity(Axis::East), ekf.field("VE"));
            let up = ekf.field("VD").into_iter().map(|v| -v).collect();
            channels.add(Channel::VerticalSpeed, up);
            streams.extend(channels.stream("ekf", ekf));
        }
        // The wind, which the estimator leaves at 0 on an aircraft that doesn't work it out, as
        // a multirotor without the fusion of its drag: none then, rather than a calm
        if let Some(wind) = ["XKF2", "NKF2"]
            .into_iter()
            .find_map(|name| self.records(name, first))
            .filter(|wind| {
                let worked_out = |v: &f64| v.is_finite() && *v != 0.0;
                wind.field("VWN")
                    .iter()
                    .chain(&wind.field("VWE"))
                    .any(worked_out)
            })
        {
            let mut channels = Channels::default();
            let (speed, from) = crate::table::winds(&wind.field("VWN"), &wind.field("VWE"));
            channels.add(Channel::WindSpeed, speed);
            channels.add(Channel::WindDirection, from);
            streams.extend(channels.stream("wind", &wind));
        }

        streams.extend(self.links());
        streams.extend(self.gimbal());

        if let Some(accuracy) = self.records("GPA", first) {
            let mut channels = Channels::default();
            for (channel, field) in [
                (Channel::GnssHorizontalAccuracy, "HAcc"),
                (Channel::GnssVerticalAccuracy, "VAcc"),
            ] {
                // 0 from the receivers that don't tell, hundreds of meters without a fix
                let values = accuracy.field(field).into_iter();
                let known = |v| if v > 0.0 && v < LOST { v } else { f64::NAN };
                channels.add(channel, values.map(known).collect());
            }
            streams.extend(channels.stream("gps_accuracy", &accuracy));
        }
        if let Some(air) = self.records("ARSP", first) {
            let speed = air.field("Airspeed");
            if measured(&speed) {
                let mut channels = Channels::default();
                channels.add(Channel::Airspeed, speed);
                streams.extend(channels.stream("air", &air));
            }
        }

        // Between two records, the model turns the shortest way, smooth through a flip or a loop
        if let Some(attitude) = self.records("ATT", all) {
            let mut channels = Channels::default();
            // Over 180° at times
            let roll = attitude.field("Roll").into_iter();
            let roll = roll.map(|v| {
                if v.abs() > 180.0 {
                    v - 360.0 * v.signum()
                } else {
                    v
                }
            });
            channels.add(Channel::Attitude(Angle::Roll), roll.collect());
            channels.add(Channel::Attitude(Angle::Pitch), attitude.field("Pitch"));
            let yaw = headings(Some(attitude.field("Yaw"))).unwrap_or_default();
            channels.add(Channel::Attitude(Angle::Yaw), yaw);
            // What a vehicle doesn't hold, as a plane its heading, stays at 0
            for (angle, field) in [
                (Angle::Roll, "DesRoll"),
                (Angle::Pitch, "DesPitch"),
                (Angle::Yaw, "DesYaw"),
            ] {
                let mut asked = attitude.field(field);
                if angle == Angle::Yaw {
                    asked = headings(Some(asked)).unwrap_or_default();
                }
                if measured(&asked) {
                    channels.add(Channel::AttitudeSetpoint(angle), asked);
                }
            }
            streams.extend(channels.stream("attitude", &attitude));
        }

        // How the sensors fare: the vibrations of the first accelerometer, how far the estimator
        // finds each sensor from what it expects, the strength of the first compass's field
        if let Some(vibe) = self.records("VIBE", first) {
            let mut channels = Channels::default();
            channels.add(Channel::Vibration(BodyAxis::Front), vibe.field("VibeX"));
            channels.add(Channel::Vibration(BodyAxis::Right), vibe.field("VibeY"));
            channels.add(Channel::Vibration(BodyAxis::Up), vibe.field("VibeZ"));
            let clip = ["Clip", "Clip0"]
                .into_iter()
                .find(|field| vibe.messages.numbers(field).is_some());
            if let Some(clip) = clip {
                channels.add(Channel::Clipping, vibe.field(clip));
            }
            streams.extend(channels.stream("vibration", &vibe));
        }
        let ekf_tests = ["XKF4", "NKF4"]
            .into_iter()
            .find_map(|name| self.records(name, first));
        if let Some(tests) = ekf_tests {
            let mut channels = Channels::default();
            for (test, field) in [
                (EkfTest::Velocity, "SV"),
                (EkfTest::Position, "SP"),
                (EkfTest::Height, "SH"),
                (EkfTest::Compass, "SM"),
            ] {
                channels.add(Channel::EkfTestRatio(test), ratios(tests.field(field)));
            }
            streams.extend(channels.stream("ekf_tests", &tests));
        }
        if let Some(mag) = self.records("MAG", first) {
            let strength = mag.map(|m, row| {
                let [x, y, z] = ["MagX", "MagY", "MagZ"].map(|field| number(m, field, row));
                (x * x + y * y + z * z).sqrt()
            });
            let mut channels = Channels::default();
            channels.add(Channel::MagneticField, strength);
            streams.extend(channels.stream("compass", &mag));
        }

        // Measured down, while it reads well
        let facing = |m: &Messages, row| {
            let down = m.numbers("Orient").is_none() || number(m, "Orient", row) == 25.0;
            down && first(m, row)
        };
        if let Some(rangefinder) = self.records("RFND", facing) {
            let good =
                |m: &Messages, row| m.numbers("Stat").is_none() || number(m, "Stat", row) == 4.0;
            let distance = rangefinder.map(|m, row| match good(m, row) {
                true => number(m, "Dist", row),
                false => f64::NAN,
            });
            let mut channels = Channels::default();
            channels.add(Channel::HeightAboveGroundMeasured, distance);
            streams.extend(channels.stream("rangefinder", &rangefinder));
        }

        streams.extend(self.batteries());
        streams.extend(self.sticks());
        streams.extend(self.tuning());
        streams
    }

    /// The height above the home point, from the altitudes: without one, above where the motors
    /// were armed, else where the altitude was first known
    fn height_from(&self, records: &Records, altitudes: &[f64], home: &Track) -> Vec<f64> {
        let home = match home.is_empty() {
            false => records.held(home),
            true => {
                let mut armed = self.motors_on().into_iter().flatten();
                let armed = armed.find(|(_, on)| *on > 0.0).map(|(t, _)| t);
                let from = armed.map_or(0, |t| records.t.partition_point(|at| *at < t));
                let known = |from: usize| altitudes.iter().skip(from).find(|a| !a.is_nan());
                let at = known(from).or_else(|| known(0));
                vec![at.copied().unwrap_or(f64::NAN); records.t.len()]
            }
        };
        altitudes
            .iter()
            .zip(home)
            .map(|(altitude, home)| altitude - home)
            .collect()
    }

    /// A stream for the records of each battery, and one for their cells
    fn batteries(&self) -> Vec<Stream> {
        let mut streams = Vec::new();
        let Some(bat) = self.get("BAT") else {
            return streams;
        };
        let mut instances: Vec<i64> = (0..bat.len()).map(|row| instance(bat, row)).collect();
        instances.sort_unstable();
        instances.dedup();
        for which in instances {
            let (id, name) = match which {
                0 => (BatteryId::Total, String::new()),
                _ => (BatteryId::Pack(which as u8 + 1), format!("_{}", which + 1)),
            };
            let this = |m: &Messages, row| instance(m, row) == which;
            let battery = |channel| Channel::Battery(id, channel);
            if let Some(records) = self.records("BAT", this) {
                let mut channels = Channels::default();
                let voltage = records.field("Volt").into_iter();
                let voltage = voltage.map(|v| if v > 0.0 { v } else { f64::NAN });
                channels.add(battery(BatteryChannel::Voltage), voltage.collect());
                // Without a sensor of the current, it stays at 0 and so does the charge used
                let current = records.field("Curr");
                if measured(&current) {
                    channels.add(battery(BatteryChannel::Current), current);
                }
                let temperature = records.field("Temp");
                if measured(&temperature) {
                    channels.add(battery(BatteryChannel::Temperature), temperature);
                }

                // In milliampere-hours, as set
                let capacity = match which {
                    0 => "BATT_CAPACITY".to_owned(),
                    _ => format!("BATT{}_CAPACITY", which + 1),
                };
                let capacity = self.parameters.get(&capacity).copied().filter(|c| *c > 0.0);
                let used = records.field("CurrTot");
                let percent = records.field("RemPct").into_iter();
                let percent: Vec<f64> = percent
                    .map(|v| if v <= 100.0 { v } else { f64::NAN })
                    .collect();
                match (percent.iter().any(|v| *v > 0.0), capacity) {
                    (true, _) => channels.add(battery(BatteryChannel::ChargeLevel), percent),
                    (false, Some(capacity)) if measured(&used) => {
                        let level = used
                            .iter()
                            .map(|used| (100.0 * (1.0 - used / capacity)).clamp(0.0, 100.0));
                        channels.add(battery(BatteryChannel::ChargeLevel), level.collect());
                    }
                    _ => {}
                }
                if let Some(capacity) = capacity {
                    if measured(&used) {
                        let left = used.iter().map(|used| (capacity - used).max(0.0));
                        channels.add(battery(BatteryChannel::RemainingCapacity), left.collect());
                    }
                    // The capacity left under which the battery is low, then critical, as set
                    // in milliampere-hours: 0 for none
                    for (threshold, setting) in [
                        (BatteryChannel::LowThreshold, "LOW_MAH"),
                        (BatteryChannel::CriticalThreshold, "CRT_MAH"),
                    ] {
                        let name = match which {
                            0 => format!("BATT_{setting}"),
                            _ => format!("BATT{}_{setting}", which + 1),
                        };
                        let percent = records.held(&self.parameter(&name)).into_iter();
                        let percent: Vec<f64> = percent
                            .map(|mah| match mah > 0.0 {
                                true => (100.0 * mah / capacity).min(100.0),
                                false => f64::NAN,
                            })
                            .collect();
                        if percent.iter().any(|v| v.is_finite()) {
                            channels.add(battery(threshold), percent);
                        }
                    }
                }
                streams.extend(channels.stream(&format!("battery{name}"), &records));
            }

            // In millivolts, 0 or 65535 for the cells there aren't
            if let Some(records) = self.records("BCL", this) {
                let mut channels = Channels::default();
                for cell in 1..=14u8 {
                    let volts = records.field(&format!("V{cell}")).into_iter();
                    let volts = volts.map(|mv| match mv > 0.0 && mv < 65535.0 {
                        true => mv / 1000.0,
                        false => f64::NAN,
                    });
                    channels.add(battery(BatteryChannel::CellVoltage(cell)), volts.collect());
                }
                streams.extend(channels.stream(&format!("cells{name}"), &records));
            }
        }
        streams
    }

    /// The sticks, from the pulses of the channels they are mapped to, between their minimum and
    /// maximum as calibrated
    fn sticks(&self) -> Option<Stream> {
        let records = self.records("RCIN", all)?;
        let mut channels = Channels::default();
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
            let pulses = records.field(&format!("C{channel}"));
            let values = pulses.into_iter().map(|pwm| {
                // No pulse without a receiver
                if pwm.is_nan() || pwm < 800.0 {
                    return f64::NAN;
                }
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
            channels.add(Channel::Stick(stick), values.collect());
        }
        channels.stream("sticks", &records)
    }

    /// The states, each at the times it changes
    fn states(&self) -> Vec<(Channel, States)> {
        let mut states = Vec::new();
        let end = self.end;
        let mut add = |channel, track: &Track, value: &dyn Fn(f64) -> StateValue| {
            let changes = tracks::changes(track, end);
            if !changes.is_empty() {
                states.push((channel, tracks::state(&changes, value)));
            }
        };

        let mode = match self.get("MODE").and_then(|m| m.numbers("ModeNum")) {
            Some(_) => "ModeNum",
            None => "Mode",
        };
        add(
            Channel::FlightMode,
            &self.track("MODE", mode, all),
            &|number| {
                let number = number as i64;
                let known = self
                    .vehicle
                    .and_then(|vehicle| codes::flight_mode(vehicle, number));
                let (label, category) = known.unwrap_or(("Unknown", StateCategory::Other));
                StateValue::new(label, category).with_code(number)
            },
        );

        let armed = self.motors_on();
        let on = |v: f64| v > 0.0;
        if let Some(armed) = &armed {
            add(Channel::MotorsOn, armed, &|v| StateValue::bool(on(v)));
        }
        // A rover drives, even up a hill
        if self.vehicle == Some(Vehicle::Rover) {
            add(Channel::OnGround, &vec![(0.0, 0.0)], &|_| on_ground(true));
        } else if let Some(landed) = self.landed(armed.as_deref()) {
            add(Channel::OnGround, &landed, &|v| on_ground(!on(v)));
        }

        // What a copter does when the remote is lost, as set
        if self.vehicle == Some(Vehicle::Copter) {
            add(
                Channel::SignalLostAction,
                &self.parameter("FS_THR_ENABLE"),
                &|code| {
                    let code = code as i64;
                    let category = match code {
                        0 => StateCategory::Off,
                        1 => StateCategory::ReturnHome,
                        3 => StateCategory::Landing,
                        _ => StateCategory::Other,
                    };
                    let label = match code {
                        0 => "Off",
                        1 => "Return home",
                        2 => "Continue the mission, else return home",
                        3 => "Land",
                        4 => "Smart return, else return home",
                        5 => "Smart return, else land",
                        6 => "Landing sequence, else return home",
                        7 => "Brake, else land",
                        _ => "Unknown",
                    };
                    StateValue::new(label, category).with_code(code)
                },
            );
        }

        let status = self.track("GPS", "Status", first);
        if status.iter().any(|(_, s)| *s < 3.0) {
            add(
                Channel::GnssUnused,
                &status,
                &|status| match status as i64 {
                    0 => StateValue::new("No GPS", StateCategory::On),
                    1 => StateValue::new("No fix", StateCategory::On),
                    2 => StateValue::new("2D fix only", StateCategory::On),
                    _ => StateValue::new("None", StateCategory::Off),
                },
            );
        }
        if status.iter().any(|(_, s)| *s >= 4.0) {
            add(
                Channel::RtkSolution,
                &status,
                &|status| match status as i64 {
                    4 => StateValue::new("DGPS", StateCategory::On),
                    5 => StateValue::new("RTK float", StateCategory::On),
                    6 => StateValue::new("RTK fixed", StateCategory::On),
                    _ => StateValue::new("None", StateCategory::Off),
                },
            );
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
                let track = vec![(0.0, 0.0), (t.max(0.0), 1.0)];
                add(Channel::Flag(flag), &track, &|v| StateValue::bool(on(v)));
            }
        }
        states
    }

    /// 1 from when the motors are armed, 0 from when they aren't. An autopilot that records only
    /// once armed starts its log after the arming: the first change tells what it was before. One
    /// that records disarmed too, and never armed, says nothing of it
    fn motors_on(&self) -> Option<Track> {
        let armed = self.armed();
        let Some(&(first, was)) = armed.first() else {
            let records_disarmed = self
                .parameters
                .get("LOG_DISARMED")
                .is_some_and(|v| *v > 0.0);
            return records_disarmed.then(|| vec![(0.0, 0.0)]);
        };
        let before = (first > 0.0).then_some((0.0, 1.0 - was));
        Some(before.into_iter().chain(armed).collect())
    }

    /// 1 from when the aircraft is on the ground, 0 from when it isn't, from the events of its
    /// landing detector: on the ground while disarmed too
    fn landed(&self, armed: Option<&[(f64, f64)]>) -> Option<Track> {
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
        let before = (first > 0.0).then_some((0.0, 1.0 - was));
        let landed: Track = before.into_iter().chain(landed).collect();
        let armed = armed.unwrap_or(&[]);
        let mut times: Vec<f64> = landed.iter().chain(armed).map(|(t, _)| *t).collect();
        times.sort_by(f64::total_cmp);
        times.dedup();
        let on = |track: &[(f64, f64)], t| tracks::held_at(track, t) > 0.0;
        let ground = times.into_iter().map(|t| {
            let disarmed = !armed.is_empty() && !on(armed, t);
            (t, f64::from(u8::from(on(&landed, t) || disarmed)))
        });
        Some(ground.collect())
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
        let last = self.end;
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
fn leap_seconds(date: Timestamp) -> i64 {
    let date = Offset::UTC.to_datetime(date).date();
    let since = |year, month| date >= civil::date(year, month, 1);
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
    use dronerefly_model::{BodyAxis, Derived, MotorChannel, Term};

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
        log.extend(parameter("FRAME_CLASS", 1.0));
        log.extend(parameter("FRAME_TYPE", 1.0));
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

    fn import(bytes: &[u8]) -> Flight {
        ArduPilotImporter
            .import(bytes, &ImportContext::default())
            .unwrap()
    }

    #[test]
    fn the_gyro_is_the_imus_where_it_is_logged_more_often_than_the_rates() {
        let mut log = log();
        log.extend(format(
            140,
            "RATE",
            "Qffffff",
            "TimeUS,RDes,R,PDes,P,YDes,Y",
        ));
        log.extend(format(
            144,
            "IMU",
            "QBffffff",
            "TimeUS,I,GyrX,GyrY,GyrZ,AccX,AccY,AccZ",
        ));
        for i in 0..400 {
            let t = 2e6 + f64::from(i) * 2.5e3;
            // The second IMU, ignored
            let gyro = [
                0.5_f64.to_radians(),
                (-1.0_f64).to_radians(),
                2.0_f64.to_radians(),
            ];
            log.extend(record(
                144,
                "QBffffff",
                &[t, 0.0, gyro[0], gyro[1], gyro[2], 0.0, 0.0, -9.8],
                None,
            ));
            log.extend(record(
                144,
                "QBffffff",
                &[t, 1.0, 9.0, 9.0, 9.0, 0.0, 0.0, -9.8],
                None,
            ));
            if i % 40 == 0 {
                log.extend(record(
                    140,
                    "Qffffff",
                    &[t, 12.0, 10.0, -3.0, -2.0, 5.0, 4.0],
                    None,
                ));
            }
        }
        let flight = import(&log);
        let at = |channel: Channel| flight.value_at(channel, 1.5).unwrap();
        assert!((at(Channel::Rate(Angle::Roll)) - 0.5).abs() < 1e-3);
        assert!((at(Channel::Rate(Angle::Pitch)) + 1.0).abs() < 1e-3);
        assert!((at(Channel::Rate(Angle::Yaw)) - 2.0).abs() < 1e-3);
        assert_eq!(
            flight.stream(Channel::Rate(Angle::Roll)).unwrap().name,
            "imu"
        );
        assert_eq!(
            flight.timeline(Channel::Rate(Angle::Roll)).unwrap().len(),
            400
        );
        // What was asked for, still the rates'
        assert!((at(Channel::RateSetpoint(Angle::Roll)) - 12.0).abs() < 1e-3);
    }

    #[test]
    fn the_autopilots_height_and_throttle_are_in_meters_and_percent() {
        let mut log = log();
        log.extend(format(
            140,
            "CTUN",
            "Qffffffefffhh",
            "TimeUS,ThI,ABst,ThO,ThH,DAlt,Alt,BAlt,DSAlt,SAlt,TAlt,DCRt,CRt",
        ));
        log.extend(format(
            141,
            "MOTB",
            "Qfffff",
            "TimeUS,LiftMax,BatVolt,ThLimit,ThrAvMx,ThrOut",
        ));
        for i in 0..10 {
            let t = 2e6 + f64::from(i) * 1e5;
            let control = [
                t, 0.4, 0.0, 0.42, 0.35, 12.5, 12.0, 12.1, 0.0, 0.0, 0.0, -150.0, -140.0,
            ];
            log.extend(record(140, "Qffffffefffhh", &control, None));
            log.extend(record(141, "Qfffff", &[t, 1.0, 15.8, 0.9, 1.0, 0.42], None));
        }
        let flight = import(&log);
        let at = |channel: Channel| flight.value_at(channel, 1.5).unwrap();
        assert!((at(Channel::HeightSetpoint) - 12.5).abs() < 1e-3);
        assert!((at(Channel::VerticalSpeedSetpoint) + 1.5).abs() < 1e-3);
        assert!((at(Channel::ThrottleOutput) - 42.0).abs() < 1e-3);
        assert!((at(Channel::HoverThrottle) - 35.0).abs() < 1e-3);
        assert!((at(Channel::ThrottleLimit) - 90.0).abs() < 1e-3);
    }

    #[test]
    fn the_links_the_gimbal_and_the_settings_are_in_the_channels_of_the_other_logs() {
        let mut log = log();
        let parameter = |name: &str, value: f64| {
            let mut record = record(136, "QN", &[1e6], Some(name));
            record.extend((value as f32).to_le_bytes());
            record
        };
        for (name, value) in [
            ("FENCE_ENABLE", 1.0),
            ("FENCE_TYPE", 3.0),
            ("FENCE_ALT_MAX", 120.0),
            ("FS_THR_ENABLE", 3.0),
            ("BATT_LOW_MAH", 1000.0),
            ("BATT_CRT_MAH", 0.0),
        ] {
            log.extend(parameter(name, value));
        }
        log.extend(format(140, "RSSI", "Qf", "TimeUS,RXRSSI"));
        log.extend(format(141, "RAD", "QBB", "TimeUS,RSSI,RemRSSI"));
        log.extend(format(
            142,
            "MNT",
            "QBffff",
            "TimeUS,I,Roll,Pitch,YawB,YawE",
        ));
        for i in 0..10 {
            let t = 2e6 + f64::from(i) * 1e5;
            log.extend(record(140, "Qf", &[t, 0.8], None));
            log.extend(record(141, "QBB", &[t, 200.0, 102.0], None));
            let pitch = -f64::from(i) * 10.0;
            log.extend(record(
                142,
                "QBffff",
                &[t, 0.0, 0.0, pitch, 0.0, -90.0],
                None,
            ));
        }
        let flight = import(&log);
        let at = |channel: Channel| flight.value_at(channel, 1.5).unwrap();
        // The remote's receiver, not the telemetry radio, for the uplink
        assert!((at(Channel::Signal(Link::Uplink)) - 80.0).abs() < 1e-3);
        assert!((at(Channel::Signal(Link::Downlink)) - 40.0).abs() < 1e-3);
        assert!((at(Channel::Gimbal(Angle::Pitch)) + 50.0).abs() < 1e-3);
        assert!((at(Channel::Gimbal(Angle::Yaw)) - 270.0).abs() < 1e-3);
        assert_eq!(at(Channel::HeightLimit), 120.0);
        let low = Channel::Battery(BatteryId::Total, BatteryChannel::LowThreshold);
        assert_eq!(at(low), 20.0);
        let critical = Channel::Battery(BatteryId::Total, BatteryChannel::CriticalThreshold);
        assert!(!flight.has(critical));
        let lost = flight.states(Channel::SignalLostAction).unwrap();
        assert_eq!(lost.values[0].label, "Land");
    }

    #[test]
    fn a_gimbal_that_never_moves_on_the_aircraft_is_none() {
        let mut log = log();
        log.extend(format(
            142,
            "MNT",
            "QBffff",
            "TimeUS,I,Roll,Pitch,YawB,YawE",
        ));
        for i in 0..10 {
            let t = 2e6 + f64::from(i) * 1e5;
            // Its heading the aircraft's
            let heading = f64::from(i) * 30.0;
            log.extend(record(
                142,
                "QBffff",
                &[t, 0.0, 0.0, 0.0, 0.0, heading],
                None,
            ));
        }
        assert!(!import(&log).has(Channel::Gimbal(Angle::Yaw)));
    }

    #[test]
    fn the_wind_is_the_estimators_where_it_works_it_out() {
        let wind = |towards: [f64; 2]| {
            let mut log = log();
            log.extend(format(140, "XKF2", "QBff", "TimeUS,C,VWN,VWE"));
            for i in 0..10 {
                let t = 2e6 + f64::from(i) * 1e5;
                log.extend(record(140, "QBff", &[t, 0.0, towards[0], towards[1]], None));
                // The second core, left out
                log.extend(record(140, "QBff", &[t, 1.0, 9.0, 9.0], None));
            }
            let flight = import(&log);
            let at = |channel| flight.value_at(channel, 1.5);
            (at(Channel::WindSpeed), at(Channel::WindDirection))
        };
        // Blowing to the east: from the west
        let (speed, from) = wind([0.0, 4.0]);
        assert!((speed.unwrap() - 4.0).abs() < 1e-6);
        assert!((from.unwrap() - 270.0).abs() < 1e-6);
        // Left at 0 by an estimator that doesn't work it out: none, rather than a calm
        assert_eq!(wind([0.0, 0.0]), (None, None));
    }

    #[test]
    fn the_batches_of_the_first_gyro_are_its_records_before_the_filters() {
        let mut log = log();
        log.extend(format(
            140,
            "ISBH",
            "QHBBHHQf",
            "TimeUS,N,type,instance,mul,smp_cnt,SampleUS,smp_rate",
        ));
        log.extend(format(141, "ISBD", "QHHaaa", "TimeUS,N,seqno,x,y,z"));
        // A burst of the gyro, then one of the accelerometer, which is left out
        for (n, kind) in [(0.0, 1.0), (1.0, 0.0)] {
            let start = 2e6 + n * 1e6;
            let head = [start, n, kind, 0.0, 1000.0, 64.0, start, 1000.0];
            log.extend(record(140, "QHBBHHQf", &head, None));
            // Out of order: by their number
            for seqno in [1u16, 0] {
                let mut data = record(141, "QHH", &[start + 1e3, n, f64::from(seqno)], None);
                for axis in [1i16, -2, 3] {
                    for i in 0..32i16 {
                        let value = axis * (i16::try_from(seqno).unwrap() * 32 + i);
                        data.extend(value.to_le_bytes());
                    }
                }
                log.extend(data);
            }
        }
        let flight = import(&log);
        let timeline = flight
            .timeline(Channel::RateUnfiltered(Angle::Roll))
            .unwrap();
        assert_eq!(timeline.len(), 64);
        assert!((timeline.t[1] - timeline.t[0] - 1e-3).abs() < 1e-9);
        let (_, roll) = flight
            .sampled(Channel::RateUnfiltered(Angle::Roll))
            .unwrap();
        let (_, pitch) = flight
            .sampled(Channel::RateUnfiltered(Angle::Pitch))
            .unwrap();
        let degrees = |k: f64| (k / 1000.0).to_degrees();
        assert!((roll.get(40) - degrees(40.0)).abs() < 1e-3);
        assert!((pitch.get(40) - degrees(-80.0)).abs() < 1e-3);
    }

    #[test]
    fn the_records_of_tuning_are_streams_in_percent_and_numbered_motors() {
        let mut log = log();
        log.extend(format(
            140,
            "RATE",
            "Qffffff",
            "TimeUS,RDes,R,PDes,P,YDes,Y",
        ));
        log.extend(format(141, "PIDR", "Qffff", "TimeUS,P,I,D,FF"));
        log.extend(format(142, "RCOU", "QHHH", "TimeUS,C1,C2,C3"));
        log.extend(format(143, "ESC", "QBf", "TimeUS,Instance,RPM"));
        log.extend(format(144, "IMU", "QBfff", "TimeUS,I,AccX,AccY,AccZ"));
        let parameter = |name: &str, value: f64| {
            let mut record = record(136, "QN", &[1e6], Some(name));
            record.extend((value as f32).to_le_bytes());
            record
        };
        // Output 1 to motor 2, output 2 to motor 1, output 3 to an aileron
        for (name, value) in [
            ("SERVO1_FUNCTION", 34.0),
            ("SERVO2_FUNCTION", 33.0),
            ("SERVO3_FUNCTION", 4.0),
            ("SERVO3_MIN", 1000.0),
            ("SERVO3_TRIM", 1500.0),
            ("SERVO3_MAX", 2000.0),
            ("MOT_PWM_MIN", 1000.0),
            ("MOT_PWM_MAX", 2000.0),
        ] {
            log.extend(parameter(name, value));
        }
        for i in 0..300 {
            let t = 2e6 + f64::from(i) * 1e4;
            log.extend(record(
                140,
                "Qffffff",
                &[t, 12.0, 10.0, -3.0, -2.0, 5.0, 4.0],
                None,
            ));
            log.extend(record(141, "Qffff", &[t, 0.05, 0.1, -0.02, 0.01], None));
            let aileron = if i % 2 == 0 { 1500.0 } else { 1750.0 };
            log.extend(record(142, "QHHH", &[t, 1250.0, 1500.0, aileron], None));
            if i % 10 == 0 {
                log.extend(record(143, "QBf", &[t, 0.0, 9000.0], None));
                log.extend(record(144, "QBfff", &[t, 0.0, 0.5, -0.2, -9.8], None));
                log.extend(record(144, "QBfff", &[t, 1.0, 9.0, 9.0, 9.0], None));
            }
        }
        let flight = import(&log);
        let at = |channel: Channel| flight.value_at(channel, 3.0).unwrap();
        let stream = |channel| flight.stream(channel).unwrap().name.as_str();
        let near = |channel: Channel, value: f64| {
            let at = at(channel);
            assert!(
                (at - value).abs() < 1e-4,
                "{}: {at}, not {value}",
                channel.id()
            );
        };
        near(Channel::Rate(Angle::Roll), 10.0);
        near(Channel::RateSetpoint(Angle::Pitch), -3.0);
        // The gyro's, no longer worked out from the heading
        near(Channel::Rate(Angle::Yaw), 4.0);
        assert!(!flight.is_computed(Channel::Rate(Angle::Yaw)));
        assert_eq!(stream(Channel::Rate(Angle::Roll)), "rates");
        assert_eq!(
            flight.timeline(Channel::Rate(Angle::Roll)).unwrap().len(),
            300
        );
        // Fractions of the output, in percent
        near(Channel::Pid(Term::P, Angle::Roll), 5.0);
        near(Channel::Pid(Term::F, Angle::Roll), 1.0);
        assert_eq!(stream(Channel::Pid(Term::P, Angle::Roll)), "pid_roll");
        near(Channel::Motor(2, MotorChannel::Output), 25.0);
        near(Channel::Motor(1, MotorChannel::Output), 50.0);
        // The controller of output 1, which drives motor 2
        near(Channel::Motor(2, MotorChannel::Rpm), 9000.0);
        assert_eq!(stream(Channel::Motor(2, MotorChannel::Rpm)), "esc_1");
        assert!(flight.has(Channel::Servo(3)));
        // Of the first accelerometer, forward, right, up
        near(Channel::Acceleration(BodyAxis::Front), 0.5);
        near(Channel::Acceleration(BodyAxis::Right), -0.2);
        near(Channel::Acceleration(BodyAxis::Up), 9.8);
    }

    #[test]
    fn the_angles_asked_for_are_read_but_those_the_vehicle_does_not_hold() {
        let mut log = format(128, "FMT", "BBnNZ", "Type,Length,Name,Format,Columns");
        log.extend(format(
            132,
            "ATT",
            "Qcccccc",
            "TimeUS,DesRoll,Roll,DesPitch,Pitch,DesYaw,Yaw",
        ));
        log.extend(format(135, "BAT", "QBfff", "TimeUS,Inst,Volt,Curr,CurrTot"));
        for tenth in 0..=20 {
            let t = 1e6 + f64::from(tenth) * 1e5;
            let attitude = [t, 12.0, 10.0, -4.0, -3.0, 0.0, 90.0];
            log.extend(record(132, "Qcccccc", &attitude, None));
            log.extend(record(135, "QBfff", &[t, 0.0, 16.0, 0.0, 0.0], None));
        }
        let flight = import(&log);
        let at = |channel: Channel| flight.value_at(channel, 1.0).unwrap();
        assert!((at(Channel::AttitudeSetpoint(Angle::Roll)) - 12.0).abs() < 1e-3);
        assert!((at(Channel::AttitudeSetpoint(Angle::Pitch)) + 4.0).abs() < 1e-3);
        assert!(!flight.has(Channel::AttitudeSetpoint(Angle::Yaw)));
        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        assert!((at(battery(BatteryChannel::Voltage)) - 16.0).abs() < 1e-3);
        assert!(!flight.has(battery(BatteryChannel::Current)));
    }

    #[test]
    fn the_position_asked_for_is_from_the_origin_of_the_estimator() {
        let mut log = format(128, "FMT", "BBnNZ", "Type,Length,Name,Format,Columns");
        log.extend(format(137, "POS", "QLLff", "TimeUS,Lat,Lng,Alt,RelHomeAlt"));
        log.extend(format(140, "ORGN", "QBLLe", "TimeUS,Type,Lat,Lng,Alt"));
        log.extend(format(141, "PSCN", "Qfff", "TimeUS,TPN,PN,TVN"));
        log.extend(format(142, "PSCE", "Qfff", "TimeUS,TPE,PE,TVE"));
        log.extend(format(143, "GPA", "QBff", "TimeUS,I,HAcc,VAcc"));
        log.extend(format(144, "ARSP", "QBf", "TimeUS,I,Airspeed"));
        // The estimator's origin, then the home point, elsewhere
        log.extend(record(140, "QBLLe", &[1e6, 0.0, 60.0, 2.0, 0.0], None));
        log.extend(record(140, "QBLLe", &[1e6, 1.0, 61.0, 3.0, 0.0], None));
        for tenth in 0..=30 {
            let t = 1e6 + f64::from(tenth) * 1e5;
            log.extend(record(137, "QLLff", &[t, 60.0, 2.0, 0.0, 10.0], None));
            // The pilot takes over for a while
            if tenth <= 12 || tenth >= 28 {
                log.extend(record(141, "Qfff", &[t, 30.0, 0.0, 3.0], None));
                log.extend(record(142, "Qfff", &[t + 50.0, 40.0, 0.0, -4.0], None));
            }
            log.extend(record(143, "QBff", &[t, 0.0, 0.8, 1.2], None));
            log.extend(record(144, "QBf", &[t, 0.0, 14.0], None));
        }
        let flight = import(&log);
        let near = |channel: Channel, value: f64| {
            let at = flight.value_at(channel, 1.0).unwrap();
            assert!((at - value).abs() < 0.02, "{}: {at}", channel.id());
        };
        near(Channel::Derived(Derived::PositionError), 50.0);
        near(Channel::Derived(Derived::HorizontalSpeedSetpoint), 5.0);
        near(Channel::GnssHorizontalAccuracy, 0.8);
        near(Channel::GnssVerticalAccuracy, 1.2);
        near(Channel::Airspeed, 14.0);
        let error = Channel::Derived(Derived::PositionError);
        let paused = flight.value_at(error, 2.0);
        assert!(paused.is_none_or(f64::is_nan), "{paused:?}");
    }

    #[test]
    fn each_type_of_record_is_a_stream_at_its_times() {
        let flight = import(&log());
        let at = |channel, t| flight.value_at(channel, t).unwrap();
        let stream = |channel| flight.stream(channel).unwrap().name.as_str();

        assert_eq!(flight.main_timeline().unwrap().len(), 101);
        assert_eq!(stream(Channel::Latitude), "position");
        assert_eq!(stream(Channel::GnssSatellites), "gps");
        assert_eq!(stream(Channel::Attitude(Angle::Roll)), "attitude");
        assert_eq!(stream(Channel::Stick(Stick::Pitch)), "sticks");
        let battery = Channel::Battery(BatteryId::Total, BatteryChannel::Voltage);
        assert_eq!(stream(battery), "battery");
        assert!((at(Channel::Latitude, 5.0) - 48.0005).abs() < 1e-9);
        assert_eq!(at(Channel::HeightAboveTakeoff, 5.0), 10.0);
        assert_eq!(at(Channel::AltitudeMsl, 5.0), 110.0);
        assert_eq!(at(Channel::Attitude(Angle::Roll), 5.0), 1.5);
        assert_eq!(at(Channel::Attitude(Angle::Pitch), 5.0), -5.0);
        assert_eq!(at(Channel::GnssSatellites, 5.0), 12.0);
        let start = flight.start.unwrap();
        assert_eq!(start.to_string(), "2025-03-03T12:00:00Z");
    }

    #[test]
    fn the_yaw_turns_the_short_way_and_the_speed_comes_from_the_gps() {
        let flight = import(&log());

        let yaw = flight.values(Channel::Attitude(Angle::Yaw)).unwrap();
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
            .events()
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
        assert_eq!(meta.aircraft.model, None);
        assert_eq!(meta.aircraft.airframe, Some(Airframe::Quad));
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
