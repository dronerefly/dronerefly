//! The flight logs in GUTMA's exchange format, an open one in JSON that several makers write:
//! Parrot for the Anafi, senseFly for the eBee. The file names the columns of its rows.
//!
//! - Parrot writes -1 for what the battery didn't tell, and 0 or 500 for a position it has not.
//! - The altitude is most often above the ellipsoid, which isn't the sea: only the height above
//!   the takeoff comes from it.
//! - The time of an event is rounded to three digits by Parrot: to the second after 100 seconds,
//!   to ten seconds after 1,000.

use std::collections::{BTreeMap, HashSet};

use dronerefly_model::{
    Aircraft, App, Axis, BatteryChannel, BatteryId, BatteryInfo, Channel, Device, Event, EventKind,
    EventOrigin, Flight, FlightData, FrameData, LogMeta, Severity, Source, StateValue, States,
    Timeline, Values,
};
use jiff::SignedDuration;
use serde_json::Value;

use crate::table::{insert, json_row, negated, on_ground, volts, zoned_date, Table};
use crate::{Confidence, ImportContext, ImportError, Importer, Needs, IMPORTER};

pub struct GutmaImporter;

impl Importer for GutmaImporter {
    fn id(&self) -> &'static str {
        "gutma"
    }

    fn format(&self) -> &'static str {
        "GUTMA flight log"
    }

    fn sniff(&self, _name: &str, head: &[u8]) -> Confidence {
        let head = String::from_utf8_lossy(head);
        let head = head.trim_start_matches('\u{feff}').trim_start();
        let parts = ["\"flight_logging", "\"flight_data\"", "\"GUTMA_DX_JSON\""];
        let known = head.contains("\"exchange\"") && parts.iter().any(|part| head.contains(part));
        match head.starts_with('{') && known {
            true => Confidence::Sure,
            false => Confidence::No,
        }
    }

    fn needs(&self, _bytes: &[u8]) -> Result<Needs, ImportError> {
        Ok(Needs::Nothing)
    }

    fn import(&self, bytes: &[u8], _ctx: &ImportContext) -> Result<Flight, ImportError> {
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let file: Value = serde_json::from_slice(bytes).map_err(parse)?;
        let message = &file["exchange"]["message"];
        let logging = &message["flight_logging"];
        let list = |name: &str| logging[name].as_array();
        let (Some(keys), Some(items)) = (list("flight_logging_keys"), list("flight_logging_items"))
        else {
            return Err(parse("the file has no rows"));
        };
        let names = keys.iter().map(|key| match key.as_str() {
            // In seconds
            Some("timestamp") => "elapsed time",
            name => name.unwrap_or_default(),
        });
        let table = Table::from_names(names, items.iter().map(json_row).collect())?;

        let (_, timeline) = table.timeline();
        let first = table.times()[0] / 1000.0;
        let date = logging["logging_start_dtg"].as_str().and_then(zoned_date);
        let since = SignedDuration::from_millis((first * 1000.0) as i64);
        let start = date.and_then(|(date, _)| date.checked_add(since).ok());
        // "event" in the first version of the format
        let marks = list("events").or_else(|| list("event"));
        let marks = Marks::read(marks.map_or(&[], Vec::as_slice), first, &timeline);
        let meta = LogMeta {
            utc_offset: date.and_then(|(_, offset)| offset),
            ..meta(message, self)
        };
        let frames = FrameData {
            start,
            series: series(
                &table,
                logging["altitude_system"].as_str(),
                &marks,
                &timeline,
            ),
            states: marks.states(&timeline),
            events: marks.events,
            traffic: Vec::new(),
            t: timeline.t,
        };
        Flight::try_new(FlightData::from_frames(meta, frames)).map_err(parse)
    }
}

fn parse(error: impl ToString) -> ImportError {
    ImportError::Parse(error.to_string())
}

/// A text or a number as a text, none where it stands for nothing
fn text(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(text) => text.trim().to_owned(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    let none = text.chars().all(|c| c == '0') || ["null", "N/A", "unknown"].contains(&&*text);
    (!none).then_some(text)
}

fn meta(message: &Value, importer: &dyn Importer) -> LogMeta {
    let data = &message["flight_data"];
    let aircraft = &data["aircraft"];
    let device = |part: &Value| {
        Device {
            model: text(&part["model"]),
            serial: text(&part["serial_number"]),
            firmware: text(&part["firmware_version"]),
        }
        .known()
    };
    let is_battery = |part: &&Value| part["type"].as_str() == Some("battery");
    let payload = data["payload"].as_array().map_or(&[][..], Vec::as_slice);
    let batteries: Vec<_> = payload.iter().filter(is_battery).collect();
    let several = batteries.len() > 1;
    let batteries = batteries.into_iter().zip(1..).map(|(battery, pack)| {
        BatteryInfo {
            id: match several {
                true => BatteryId::Pack(pack),
                false => BatteryId::Total,
            },
            serial: text(&battery["serial_number"]),
            cell_count: None,
            cycle_count: text(&battery["cycle_count"]).and_then(|cycles| cycles.parse().ok()),
            // The file only tells its capacity when new
            full_capacity: None,
            health: None,
            firmware: text(&battery["firmware_version"]),
        }
    });
    // The station on the ground: an app where it has a version, else the name of a remote or of a
    // phone, which can be that of its owner
    let station = &data["gcs"];
    let app = text(&station["version"]).map(|version| App {
        name: text(&station["model"]),
        platform: None,
        version: Some(version),
    });
    let manufacturer = text(&aircraft["manufacturer"]);
    let model = text(&aircraft["model"]).map(|name| match manufacturer.as_deref() {
        Some("Parrot") => parrot_model(&name),
        _ => name,
    });
    LogMeta {
        source: Source {
            format: importer.id().to_owned(),
            format_name: Some(importer.format().to_owned()),
            format_version: text(&message["file"]["version"]),
            importer: IMPORTER.to_owned(),
            sha256: None,
            recorded_by: None,
            rounded: false,
        },
        aircraft: Aircraft {
            name: text(&aircraft["name"]),
            manufacturer,
            model,
            serial: text(&aircraft["serial_number"]),
            firmware: text(&aircraft["firmware_version"]),
            airframe: None,
        },
        cameras: payload
            .iter()
            .filter(|part| !is_battery(part))
            .filter_map(device)
            .collect(),
        batteries: batteries.collect(),
        app,
        ..LogMeta::default()
    }
}

/// The commercial name of a model, from the one its system has: "anafi4k"
fn parrot_model(name: &str) -> String {
    let lower = name.to_lowercase();
    let Some(variant) = lower.strip_prefix("anafi") else {
        return name.to_owned();
    };
    let variant = variant.trim_matches([' ', '_', '-']);
    let variant = match variant {
        "4k" | "usa" => variant.to_uppercase(),
        _ => match variant.split_at_checked(1) {
            Some((first, rest)) => first.to_uppercase() + rest,
            None => String::new(),
        },
    };
    format!("Anafi {variant}").trim_end().to_owned()
}

fn series(
    table: &Table,
    altitude_system: Option<&str>,
    marks: &Marks,
    timeline: &Timeline,
) -> BTreeMap<Channel, Values> {
    let mut series = BTreeMap::new();
    let mut add = |channel, values| insert(&mut series, channel, values);

    let positions = table.positions("gps_lat", "gps_lon");
    let altitudes = table.numbers("gps_altitude").map(|mut altitudes| {
        if let Some((_, _, located)) = &positions {
            for (altitude, located) in altitudes.iter_mut().zip(located) {
                if !located {
                    *altitude = f64::NAN;
                }
            }
        }
        altitudes
    });
    if let Some(altitudes) = altitudes {
        let system = altitude_system.unwrap_or_default().to_lowercase();
        let takeoff = marks.takeoff().and_then(|t| timeline.frame_at(t));
        let mut known = altitudes[takeoff.unwrap_or(0)..].iter();
        let ground = match system.as_str() {
            "agl" => 0.0,
            _ => known.find(|v| !v.is_nan()).copied().unwrap_or(f64::NAN),
        };
        let heights = altitudes.iter().map(|altitude| altitude - ground);
        add(Channel::HeightAboveTakeoff, Some(heights.collect()));
        if matches!(system.as_str(), "amsl" | "msl") {
            add(Channel::AltitudeMsl, Some(altitudes));
        }
    }
    let (north, east) = (table.numbers("speed_vx"), table.numbers("speed_vy"));
    let along = match (&positions, &north, &east) {
        (Some((lat, lon, _)), Some(north), Some(east)) => {
            follow([north, east], [lat, lon], timeline)
        }
        _ => true,
    };
    if along {
        add(Channel::Velocity(Axis::North), north);
        add(Channel::Velocity(Axis::East), east);
    }
    add(Channel::HorizontalSpeed, table.numbers("speed"));
    if let Some((latitudes, longitudes, _)) = positions {
        add(Channel::Latitude, Some(latitudes));
        add(Channel::Longitude, Some(longitudes));
    }

    let told = |name: &str| {
        let values = table.numbers(name)?.into_iter();
        Some(
            values
                .map(|v| if v == -1.0 { f64::NAN } else { v })
                .collect(),
        )
    };
    let mut battery = |channel, values| add(Channel::Battery(BatteryId::Total, channel), values);
    battery(
        BatteryChannel::ChargeLevel,
        told("battery_percent").or_else(|| told("battery_power")),
    );
    battery(BatteryChannel::Voltage, volts(told("battery_voltage")));
    // Positive or negative when discharging: a battery discharges in flight
    let current: Option<Vec<f64>> = told("battery_current");
    let drawn = |values: &Vec<f64>| values.iter().filter(|v| !v.is_nan()).sum::<f64>() >= 0.0;
    battery(
        BatteryChannel::Current,
        match current.as_ref().is_none_or(drawn) {
            true => current,
            false => negated(current),
        },
    );
    series
}

/// Whether the speeds go along north and east as the positions do: the format doesn't tell their
/// axes, and they could be those of the aircraft
fn follow(
    [north, east]: [&[f64]; 2],
    [latitudes, longitudes]: [&[f64]; 2],
    timeline: &Timeline,
) -> bool {
    /// Meters along a degree of latitude
    const DEGREE: f64 = 111_195.0;
    /// Meters of way that tell enough
    const ENOUGH: f64 = 20.0;
    /// Between 0, where they have nothing in common, and 1
    const BETWEEN: f64 = 0.4;
    let (mut way, mut along, mut possible) = (0.0, 0.0, 0.0);
    for row in 1..timeline.len() {
        let up = (latitudes[row] - latitudes[row - 1]) * DEGREE;
        let right =
            (longitudes[row] - longitudes[row - 1]) * DEGREE * latitudes[row].to_radians().cos();
        let (moved, speed) = (up.hypot(right), north[row].hypot(east[row]));
        if moved.is_finite() && speed > 1.0 {
            way += moved;
            along += up * north[row] + right * east[row];
            possible += moved * speed;
        }
    }
    way < ENOUGH || along > BETWEEN * possible
}

/// What the events of the file tell
#[derive(Default)]
struct Marks {
    /// Times from which the aircraft is in the air, or isn't
    flying: Vec<(f64, bool)>,
    /// Times a video starts and stops
    videos: Vec<(f64, f64)>,
    events: Vec<Event>,
}

impl Marks {
    /// `first` is the time of the first row, in seconds as those of the events
    fn read(list: &[Value], first: f64, timeline: &Timeline) -> Self {
        let mut timed: Vec<_> = list
            .iter()
            .filter_map(|event| {
                let t = number(&event["event_timestamp"])? - first;
                Some((t.clamp(0.0, timeline.duration()), event))
            })
            .collect();
        timed.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut marks = Marks::default();
        let mut photos = HashSet::new();
        let mut filming: BTreeMap<&str, f64> = BTreeMap::new();
        for (t, event) in timed {
            let info = event["event_info"].as_str().unwrap_or_default();
            let media = event["media_name"].as_str().unwrap_or_default();
            let message = match info.to_uppercase().replace('-', "_").as_str() {
                "TOF" | "TAKE_OFF" | "TAKEOFF" | "ICL" | "ENR" | "EN_ROUTE" | "MNV" | "APR"
                | "LDG" | "LANDING" => {
                    marks.flying.push((t, true));
                    continue;
                }
                "LND" | "LANDED" | "FLIGHT_COMPLETE" => {
                    marks.flying.push((t, false));
                    continue;
                }
                "PHOTO" => {
                    // Some are told twice, when they are taken and when they are written
                    if media.is_empty() || photos.insert(media) {
                        marks.tell(t, EventKind::Photo, Severity::Info, media);
                    }
                    continue;
                }
                "VIDEO" => {
                    // The first one of a file starts it, the second stops it
                    match filming.remove(media) {
                        Some(start) => marks.videos.push((start, t)),
                        None => drop(filming.insert(media, t)),
                    }
                    continue;
                }
                // What the aircraft does on the ground, or nothing
                "" | "UNK" | "STD" | "PBT" | "TXI" | "START_UP" | "START_UP_REQUEST" => continue,
                "EME" | "EMERGENCY" => (Severity::Critical, "Emergency"),
                "EMG" => (Severity::Critical, "Emergency descent"),
                "UND" => (Severity::Critical, "Uncontrolled descent"),
                _ => (Severity::Info, info),
            };
            marks.tell(t, EventKind::Message, message.0, message.1);
        }
        // The videos whose end isn't told
        for (media, t) in filming {
            marks.tell(t, EventKind::VideoStart, Severity::Info, media);
        }
        marks.events.sort_by(|a, b| a.t.total_cmp(&b.t));
        marks
    }

    fn tell(&mut self, t: f64, kind: EventKind, severity: Severity, message: &str) {
        self.events.push(Event {
            t,
            kind,
            severity,
            message: (!message.is_empty()).then(|| message.to_owned()),
            value: None,
            count: 1,
            origin: EventOrigin::Recorded,
        });
    }

    /// When the aircraft leaves the ground first, where the file tells it
    fn takeoff(&self) -> Option<f64> {
        self.flying
            .iter()
            .find(|(_, flying)| *flying)
            .map(|(t, _)| *t)
    }

    fn states(&self, timeline: &Timeline) -> BTreeMap<Channel, States> {
        let mut states = BTreeMap::new();
        if self.takeoff().is_some() {
            let values = timeline.t.iter().map(|t| {
                let told = self.flying.iter().rev().find(|(at, _)| at <= t);
                on_ground(told.is_some_and(|(_, flying)| *flying))
            });
            states.insert(Channel::OnGround, States::from_frames(&timeline.t, values));
        }
        if !self.videos.is_empty() {
            let values = timeline.t.iter().map(|t| {
                let films = self.videos.iter().any(|(start, end)| start <= t && t < end);
                StateValue::bool(films)
            });
            states.insert(
                Channel::CameraRecording,
                States::from_frames(&timeline.t, values),
            );
        }
        states
    }
}

/// A number, which can be written as a text
fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flight of 4 seconds to the north east, as Parrot writes it
    fn log() -> Value {
        let row = |t: f64, altitude: f64, percent: f64, current: f64| {
            let way = 10.0 + t * 0.0001;
            serde_json::json!([t, way, way, altitude, 11.0, 11.0, percent, 15.2, current])
        };
        let event = |t: &str, info: &str| {
            serde_json::json!({
                "event_type": "CONTROLLER_EVENT", "event_info": info, "event_timestamp": t
            })
        };
        let media = |t: &str, info: &str, name: &str| {
            let mut event = event(t, info);
            event["media_name"] = name.into();
            event
        };
        serde_json::json!({ "exchange": {
            "exchange_type": "flight_logging",
            "message": {
                "flight_data": {
                    "aircraft": {
                        "manufacturer": "Parrot", "model": "anafi4k", "serial_number": "PI00000",
                        "firmware_version": "1.6.0",
                    },
                    "gcs": { "type": "GCS", "name": "Phone of Ann" },
                    "payload": [
                        { "type": "battery", "serial_number": "B1", "cycle_count": "12",
                          "design_capacity": "2.7" },
                        { "model": "Camera", "serial_number": "0" },
                    ],
                },
                "file": { "logging_type": "GUTMA_DX_JSON", "version": "1.0.0" },
                "flight_logging": {
                    "altitude_system": "WGS84",
                    "logging_start_dtg": "2020-06-01T10:15:00+02:00",
                    "events": [
                        event("1", "TOF"),
                        media("2", "PHOTO", "P1.JPG"),
                        media("2.5", "PHOTO", "P1.JPG"),
                        media("2", "VIDEO", "V1.MP4"),
                        media("3", "VIDEO", "V1.MP4"),
                        event("3", "EME"),
                        event("4", "LND"),
                    ],
                    "flight_logging_keys": [
                        "timestamp", "gps_lon", "gps_lat", "gps_altitude", "speed_vx", "speed_vy",
                        "battery_percent", "battery_voltage", "battery_current"
                    ],
                    "flight_logging_items": [
                        row(0.0, 149.0, -1.0, -1.0),
                        row(1.0, 150.0, 90.0, -8.0),
                        row(2.0, 160.0, 89.0, -9.0),
                        row(3.0, 170.0, 88.0, -9.0),
                        row(4.0, 150.0, 87.0, -8.0),
                    ],
                },
            },
        }})
    }

    fn logging(log: &mut Value) -> &mut Value {
        &mut log["exchange"]["message"]["flight_logging"]
    }

    fn import(log: &Value) -> Flight {
        GutmaImporter
            .import(log.to_string().as_bytes(), &ImportContext::default())
            .unwrap()
    }

    const CURRENT: Channel = Channel::Battery(BatteryId::Total, BatteryChannel::Current);
    const CHARGE: Channel = Channel::Battery(BatteryId::Total, BatteryChannel::ChargeLevel);

    #[test]
    fn the_columns_are_in_the_units_and_the_signs_of_the_model() {
        let flight = import(&log());
        let values = |channel| flight.values(channel).unwrap().iter().collect::<Vec<_>>();

        assert_eq!(flight.main_timeline().unwrap().t, [0.0, 1.0, 2.0, 3.0, 4.0]);
        assert_eq!(values(Channel::Latitude)[2], 10.0002);
        assert_eq!(values(Channel::Velocity(Axis::North))[2], 11.0);
        assert_eq!(values(CURRENT)[1..], [8.0, 9.0, 9.0, 8.0]);
        assert!(values(CURRENT)[0].is_nan());
        assert!(values(CHARGE)[0].is_nan());
        let start = flight.start.unwrap();
        assert_eq!(start.to_string(), "2020-06-01T08:15:00Z");
        assert_eq!(flight.meta.utc_offset, Some(7200));
    }

    #[test]
    fn the_height_is_above_the_altitude_of_the_takeoff() {
        let mut file = log();
        let heights = |file: &Value| {
            let flight = import(file);
            let heights = flight.values(Channel::HeightAboveTakeoff).unwrap().iter();
            let sea = flight.values(Channel::AltitudeMsl).is_some();
            (heights.collect::<Vec<_>>(), sea)
        };

        assert_eq!(heights(&file), (vec![-1.0, 0.0, 10.0, 20.0, 0.0], false));
        logging(&mut file)["altitude_system"] = "MSL".into();
        assert_eq!(heights(&file), (vec![-1.0, 0.0, 10.0, 20.0, 0.0], true));
        logging(&mut file)["altitude_system"] = "AGL".into();
        assert_eq!(heights(&file).0[0], 149.0);
    }

    #[test]
    fn speeds_along_the_aircraft_give_way_to_those_of_the_positions() {
        let mut file = log();
        for row in logging(&mut file)["flight_logging_items"]
            .as_array_mut()
            .unwrap()
        {
            row[5] = (-11.0).into();
        }

        let flight = import(&file);

        let east = Channel::Velocity(Axis::East);
        assert!(flight.is_computed(east));
        assert!((flight.value_at(east, 2.0).unwrap() - 10.95).abs() < 0.01);
    }

    #[test]
    fn a_position_of_zero_is_missing_with_its_altitude() {
        let mut file = log();
        let row = &mut logging(&mut file)["flight_logging_items"][3];
        (row[1], row[2], row[3]) = (0.into(), 0.into(), 0.into());

        let flight = import(&file);

        for channel in [Channel::Latitude, Channel::HeightAboveTakeoff] {
            assert!(flight.values(channel).unwrap().get(3).is_nan());
        }
    }

    #[test]
    fn the_events_tell_the_flight_and_the_media() {
        let flight = import(&log());
        let recorded: Vec<_> = flight
            .events()
            .iter()
            .filter(|event| event.origin == EventOrigin::Recorded)
            .map(|event| (event.t, event.kind, event.message.as_deref().unwrap()))
            .collect();
        let state = |channel, t| flight.state_at(channel, t).unwrap().label.clone();

        let expected = [
            (2.0, EventKind::Photo, "P1.JPG"),
            (3.0, EventKind::Message, "Emergency"),
        ];
        assert_eq!(recorded, expected);
        assert_eq!(state(Channel::OnGround, 0.5), "On ground");
        assert_eq!(state(Channel::OnGround, 3.5), "In air");
        assert_eq!(state(Channel::CameraRecording, 2.5), "On");
        assert_eq!(state(Channel::CameraRecording, 3.5), "Off");
    }

    #[test]
    fn the_aircraft_and_its_battery_are_told_without_the_name_of_the_phone() {
        let flight = import(&log());
        let meta = &flight.meta;

        assert_eq!(meta.aircraft.model.as_deref(), Some("Anafi 4K"));
        assert_eq!(meta.batteries[0].serial.as_deref(), Some("B1"));
        assert_eq!(meta.batteries[0].cycle_count, Some(12));
        assert_eq!(meta.cameras[0].serial, None);
        assert_eq!(meta.app, None);
        assert!(!format!("{meta:?}").contains("Ann"));
    }

    #[test]
    fn the_first_version_of_the_format_opens() {
        let file = r#"{ "exchange": { "message": {
            "flight_data": { "gcs": { "model": "eMotion", "version": "1.1" } },
            "flight_logging": {
                "flight_logging_keys": ["timestamp", "gps_lon", "gps_lat", "speed"],
                "flight_logging_items": [[0.5, 6.5, 46.7, 0], [1, 6.5, 46.7, 2]],
                "event": [{ "event_info": "TAKE_OFF", "event_timestamp": "0.5" }],
                "logging_start_dtg": "2017-05-16T13:19:25.250Z"
            }
        } } }"#;

        let flight = import(&serde_json::from_str(file).unwrap());

        assert_eq!(flight.main_timeline().unwrap().t, [0.0, 0.5]);
        assert_eq!(flight.value_at(Channel::HorizontalSpeed, 0.5), Some(2.0));
        let start = flight.start.unwrap();
        assert_eq!(start.to_string(), "2017-05-16T13:19:25.75Z");
        let app = flight.meta.app.as_ref().unwrap();
        assert_eq!(app.name.as_deref(), Some("eMotion"));
    }

    #[test]
    fn the_models_have_their_commercial_names() {
        let names = ["anafi", "ANAFI_thermal", "anafiUSA", "Other"].map(parrot_model);

        assert_eq!(names, ["Anafi", "Anafi Thermal", "Anafi USA", "Other"]);
    }

    #[test]
    fn its_files_are_known_from_their_first_bytes() {
        let sniff = |head: &str| GutmaImporter.sniff("flight.json", head.as_bytes());

        assert_eq!(sniff(&log().to_string()), Confidence::Sure);
        assert_eq!(sniff(r#"{ "exchange": "rates" }"#), Confidence::No);
        assert_eq!(sniff(r#"{ "details_headers": [] }"#), Confidence::No);
    }
}
