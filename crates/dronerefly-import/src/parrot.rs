//! The flights Parrot's apps record: what the file says of the flight in JSON, with the names of
//! the columns, then the rows. They are in the same JSON where the file comes from Parrot's site
//! or from a recent app, and in binary after it in a `.pud`, which the Bebop and the Disco keep.
//!
//! - The speeds are along north, east and down, the angles in radians: the nose up, the right side
//!   down and clockwise from north are positive.
//! - The Bebop writes its height in millimeters, others in meters: the vertical speed tells which.
//! - A latitude and a longitude of 500 mean there is no position.

use std::collections::BTreeMap;

use dronerefly_model::{
    Aircraft, Angle, App, Axis, BatteryChannel, BatteryId, Channel, ChannelKind, Event, EventKind,
    EventOrigin, Flag, Flight, FlightData, FrameData, LogMeta, RecordedBy, Severity, Source,
    StateCategory, StateValue, States, Timeline, Values,
};
use jiff::SignedDuration;
use serde_json::Value;

use crate::table::{
    headings, insert, json_row, negated, on_ground, without_zeros, zoned_date, Table,
};
use crate::{Confidence, ImportContext, ImportError, Importer, Needs, IMPORTER};

const COLUMNS: &str = "details_headers";
const ROWS: &str = "details_data";

pub struct ParrotImporter;

impl Importer for ParrotImporter {
    fn id(&self) -> &'static str {
        "parrot"
    }

    fn format(&self) -> &'static str {
        "Parrot flight"
    }

    fn sniff(&self, _name: &str, head: &[u8]) -> Confidence {
        let head = String::from_utf8_lossy(head);
        let has = |name: &str| head.contains(&format!("\"{name}\""));
        // Its columns can come after the first bytes, and the rest first
        let known = has(COLUMNS) || has("product_id") && has("controller_model");
        match head.trim_start_matches('\u{feff}').starts_with('{') && known {
            true => Confidence::Sure,
            false => Confidence::No,
        }
    }

    fn needs(&self, _bytes: &[u8]) -> Result<Needs, ImportError> {
        Ok(Needs::Nothing)
    }

    fn import(&self, bytes: &[u8], _ctx: &ImportContext) -> Result<Flight, ImportError> {
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        // A zero ends the JSON where the rows are in binary
        let end = bytes.iter().position(|byte| *byte == 0);
        let (about, packets) = bytes.split_at(end.unwrap_or(bytes.len()));
        let about: Value = serde_json::from_slice(about).map_err(parse)?;
        let columns = about[COLUMNS]
            .as_array()
            .ok_or_else(|| parse("the file has no columns"))?;
        let rows = match about[ROWS].as_array() {
            Some(rows) => rows.iter().map(json_row).collect(),
            None => unpack(columns, packets.get(1..).unwrap_or_default())?,
        };
        let names = columns.iter().map(|column| {
            let name = column.as_str().or_else(|| column["name"].as_str());
            name.unwrap_or_default()
        });
        let table = Table::from_names(names, rows)?;

        let (_, timeline) = table.timeline();
        let date = about["date"].as_str().and_then(zoned_date);
        let first = SignedDuration::from_millis(table.times()[0] as i64);
        let meta = LogMeta {
            utc_offset: date.and_then(|(_, offset)| offset),
            ..meta(&about, self)
        };
        let frames = FrameData {
            start: date.and_then(|(date, _)| date.checked_add(first).ok()),
            series: series(&table),
            states: states(&table, &timeline.t),
            events: events(&table, &timeline),
            traffic: Vec::new(),
            t: timeline.t,
        };
        Flight::try_new(FlightData::from_frames(meta, frames)).map_err(parse)
    }
}

fn parse(error: impl ToString) -> ImportError {
    ImportError::Parse(error.to_string())
}

/// The rows in binary: the values one after the other, each of the type and the size its column
/// tells
fn unpack(columns: &[Value], packets: &[u8]) -> Result<Vec<csv::StringRecord>, ImportError> {
    let mut sizes = Vec::with_capacity(columns.len());
    for column in columns {
        let size = match &column["size"] {
            Value::String(size) => size.parse().ok(),
            size => size.as_u64(),
        };
        let kind = column["type"].as_str().unwrap_or_default();
        match (kind, size) {
            ("integer" | "boolean", Some(size @ (1 | 2 | 4 | 8)))
            | ("float" | "double", Some(size @ (4 | 8))) => sizes.push((kind, size as usize)),
            _ => return Err(parse(format!("unknown type of column: {column}"))),
        }
    }
    let width: usize = sizes.iter().map(|(_, size)| size).sum();
    if width == 0 {
        return Err(parse("the file has no columns"));
    }
    // The last one can be cut where the recording stopped
    let rows = packets.chunks_exact(width).map(|mut packet| {
        let cells = sizes.iter().map(|&(kind, size)| {
            let (cell, rest) = packet.split_at(size);
            packet = rest;
            value(kind, cell)
        });
        cells.collect()
    });
    Ok(rows.collect())
}

fn value(kind: &str, cell: &[u8]) -> String {
    let mut bytes = [0; 8];
    bytes[..cell.len()].copy_from_slice(cell);
    let bits = u64::from_le_bytes(bytes);
    match (kind, cell.len()) {
        ("boolean", _) => (bits != 0).to_string(),
        ("integer", size) => {
            // The sign is that of its own size
            let unused = 64 - 8 * size as u32;
            (((bits << unused) as i64) >> unused).to_string()
        }
        (_, 4) => f32::from_bits(bits as u32).to_string(),
        _ => f64::from_bits(bits).to_string(),
    }
}

fn meta(about: &Value, importer: &dyn Importer) -> LogMeta {
    let text = |name: &str| {
        let value = about[name].as_str()?.trim();
        (!value.is_empty()).then(|| value.to_owned())
    };
    let model = match about["product_id"].as_u64() {
        Some(0x901) => Some("Bebop".to_owned()),
        Some(0x90c) => Some("Bebop 2".to_owned()),
        Some(0x90e) => Some("Disco".to_owned()),
        Some(0x914) => Some("Anafi 4K".to_owned()),
        Some(0x919) => Some("Anafi Thermal".to_owned()),
        _ => text("product_name"),
    };
    // "com.parrot.freeflight3": the versions of the app have names of their own
    let app = text("controller_application").and_then(|id| {
        let version = id.to_lowercase();
        let version = version.strip_prefix("com.parrot.freeflight")?.to_owned();
        Some(format!("FreeFlight {version}").trim_end().to_owned())
    });
    let device = text("controller_model").unwrap_or_default();
    let apple = ["iPad", "iPhone", "iPod"]
        .iter()
        .any(|name| device.starts_with(name));
    LogMeta {
        source: Source {
            format: importer.id().to_owned(),
            format_name: Some(importer.format().to_owned()),
            format_version: text("version"),
            importer: IMPORTER.to_owned(),
            sha256: None,
            recorded_by: Some(RecordedBy::App),
            rounded: false,
        },
        aircraft: Aircraft {
            name: None,
            manufacturer: Some("Parrot".to_owned()),
            model,
            serial: text("serial_number"),
            firmware: text("software_version"),
            airframe: None,
        },
        app: Some(App {
            name: app,
            platform: apple.then(|| "iOS".to_owned()),
            version: None,
        }),
        ..LogMeta::default()
    }
}

fn series(table: &Table) -> BTreeMap<Channel, Values> {
    let mut series = BTreeMap::new();
    let mut add = |channel, values| insert(&mut series, channel, values);
    let degrees = |name: &str| {
        let radians = table.numbers(name)?.into_iter();
        Some(radians.map(f64::to_degrees).collect())
    };

    for (latitudes, longitudes, whose) in [
        (Channel::Latitude, Channel::Longitude, "product"),
        (
            Channel::PilotLatitude,
            Channel::PilotLongitude,
            "controller",
        ),
    ] {
        let [latitude, longitude] =
            ["latitude", "longitude"].map(|way| format!("{whose}_gps_{way}"));
        if let Some((latitude, longitude, _)) = table.positions(&latitude, &longitude) {
            add(latitudes, Some(latitude));
            add(longitudes, Some(longitude));
        }
    }
    add(Channel::HeightAboveTakeoff, heights(table));
    add(Channel::Velocity(Axis::North), table.numbers("speed_vx"));
    add(Channel::Velocity(Axis::East), table.numbers("speed_vy"));
    add(Channel::VerticalSpeed, negated(table.numbers("speed_vz")));
    add(Channel::Attitude(Angle::Roll), degrees("angle_phi"));
    add(Channel::Attitude(Angle::Pitch), degrees("angle_theta"));
    add(
        Channel::Attitude(Angle::Yaw),
        headings(degrees("angle_psi")),
    );
    add(
        Channel::GnssSatellites,
        table.numbers("product_gps_sv_number"),
    );

    // 0 until the aircraft tells it
    let charge = table.numbers("battery_level").map(|mut levels| {
        let unknown = levels.iter_mut().take_while(|level| **level == 0.0);
        unknown.for_each(|level| *level = f64::NAN);
        levels
    });
    add(
        Channel::Battery(BatteryId::Total, BatteryChannel::ChargeLevel),
        charge,
    );
    // A strength in dBm, that no rule turns into a percentage
    let wifi = Channel::custom(
        "x_parrot_wifi_signal",
        "Wi-Fi signal",
        "dBm",
        ChannelKind::Sampled,
    );
    if let Ok(wifi) = wifi {
        add(wifi, table.numbers("wifi_signal").map(without_zeros));
    }
    series
}

/// The heights in meters, from millimeters where they change as many times faster than the
/// vertical speed
fn heights(table: &Table) -> Option<Vec<f64>> {
    /// Between 1, in meters, and 1000, in millimeters
    const BETWEEN: f64 = 30.0;
    /// Meters none of these aircraft flies at, for a file without vertical speeds
    const TOO_HIGH: f64 = 1000.0;
    let mut heights = table.numbers("altitude")?;
    let times = table.times();
    let (mut changed, mut expected) = (0.0, 0.0);
    for (row, speed) in table.numbers("speed_vz").into_iter().flatten().enumerate() {
        let Some(last) = row.checked_sub(1) else {
            continue;
        };
        let seconds = (times[row] - times[last]) / 1000.0;
        let change = (heights[row] - heights[last]).abs();
        // The height goes back to 0 at once when the aircraft stops its motors
        let moves = speed.abs() > 0.2 && heights[row] != 0.0 && seconds < 1.0;
        if moves && change.is_finite() {
            changed += change;
            expected += speed.abs() * seconds;
        }
    }
    let millimeters = match expected > 0.0 {
        true => changed > BETWEEN * expected,
        false => heights.iter().any(|height| *height > TOO_HIGH),
    };
    if millimeters {
        heights.iter_mut().for_each(|height| *height /= 1000.0);
    }
    Some(heights)
}

fn states(table: &Table, t: &[f64]) -> BTreeMap<Channel, States> {
    let mut states = BTreeMap::new();
    if let Some(codes) = table.numbers("flying_state") {
        let mut add = |channel, value: fn(i64) -> StateValue| {
            let values = codes.iter().map(|code| value(*code as i64));
            states.insert(channel, States::from_frames(t, values));
        };
        add(Channel::FlightMode, flight_mode);
        // On the ground, waiting for the pilot to throw it, or its motors starting
        add(Channel::OnGround, |code| {
            on_ground(!matches!(code, 0 | 6 | 7))
        });
        // An emergency stops them in flight
        add(Channel::MotorsOn, |code| {
            StateValue::bool(!matches!(code, 0 | 5 | 6))
        });
    }
    if let Some(available) = table.texts("product_gps_available") {
        // On without a cause: the file doesn't tell why
        let values =
            available.map(|available| StateValue::bool(matches!(available, "false" | "0")));
        states.insert(Channel::GnssUnused, States::from_frames(t, values));
    }
    if let Some(codes) = table.numbers("alert_state") {
        let flags: [(_, &[f64]); 2] = [
            (Flag::LowBattery, &[4.0]),
            (Flag::CriticalBattery, &[3.0, 6.0]),
        ];
        for (flag, alerts) in flags {
            let values = codes.iter().map(|c| StateValue::bool(alerts.contains(c)));
            states.insert(Channel::Flag(flag), States::from_frames(t, values));
        }
    }
    states
}

fn flight_mode(code: i64) -> StateValue {
    let (label, category) = match code {
        0 => ("Landed", StateCategory::Other),
        1 => ("Taking off", StateCategory::Takeoff),
        // Hovering when the pilot leaves the sticks, else flying: the speed tells them apart
        2 | 3 => ("Flying", StateCategory::Positioning),
        4 => ("Landing", StateCategory::Landing),
        5 => ("Emergency stop", StateCategory::Other),
        6 => ("Waiting for a hand launch", StateCategory::Other),
        7 => ("Starting motors", StateCategory::Other),
        8 => ("Emergency landing", StateCategory::Landing),
        _ => ("Unknown", StateCategory::Other),
    };
    match code {
        2 | 3 => StateValue::new(label, category),
        _ => StateValue::new(label, category).with_code(code),
    }
}

fn events(table: &Table, timeline: &Timeline) -> Vec<Event> {
    let mut events = Vec::new();
    let mut tell = |column: &str, text: fn(i64) -> Option<(Severity, &'static str)>| {
        let mut last = 0;
        for (row, code) in table.numbers(column).into_iter().flatten().enumerate() {
            let code = code as i64;
            if let Some((severity, message)) = text(code).filter(|_| code != last) {
                events.push(Event {
                    t: timeline.t[row],
                    kind: EventKind::Message,
                    severity,
                    message: Some(message.to_owned()),
                    value: None,
                    count: 1,
                    origin: EventOrigin::Recorded,
                });
            }
            last = code;
        }
    };
    // Those of the battery are states of their own
    tell("alert_state", |code| {
        Some(match code {
            1 => (Severity::Critical, "Motors stopped by the pilot"),
            2 => (Severity::Critical, "Motors stopped: a propeller is blocked"),
            5 => (
                Severity::Critical,
                "Motors stopped: the aircraft tilts too much",
            ),
            7 => (Severity::Warning, "Compass disturbed by something magnetic"),
            8 => (
                Severity::Warning,
                "Earth's magnetic field too weak for the compass",
            ),
            _ => return None,
        })
    });
    tell("flip_type", |code| {
        Some(match code {
            1 => (Severity::Info, "Flip forward"),
            2 => (Severity::Info, "Flip backward"),
            3 => (Severity::Info, "Flip to the right"),
            4 => (Severity::Info, "Flip to the left"),
            _ => return None,
        })
    });
    events.sort_by(|a, b| a.t.total_cmp(&b.t));
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [(&str, &str, u8); 13] = [
        ("time", "integer", 4),
        ("battery_level", "integer", 4),
        ("flying_state", "integer", 1),
        ("alert_state", "integer", 1),
        ("flip_type", "integer", 1),
        ("product_gps_latitude", "double", 8),
        ("product_gps_longitude", "double", 8),
        ("speed_vx", "float", 4),
        ("speed_vy", "float", 4),
        ("speed_vz", "float", 4),
        ("angle_psi", "float", 4),
        ("altitude", "integer", 4),
        ("product_gps_available", "boolean", 1),
    ];

    fn rows() -> Vec<Vec<f64>> {
        let row = |t: f64, state: f64, alert: f64, flip: f64, north: f64, height: f64| {
            let (lat, charge) = if t < 1500.0 {
                (500.0, 0.0)
            } else {
                (10.5, 80.0)
            };
            let down = if height > 0.0 { -2.0 } else { 0.0 };
            let place = [lat, lat, north, 1.5, down];
            let mut row = vec![t, charge, state, alert, flip];
            row.extend(place);
            row.extend([-1.5, height, f64::from(t != 2500.0)]);
            row
        };
        vec![
            row(1000.0, 0.0, 0.0, 0.0, 0.0, 0.0),
            row(1500.0, 1.0, 0.0, 0.0, 0.0, 1000.0),
            row(2000.0, 2.0, 0.0, 0.0, -2.0, 2000.0),
            row(2500.0, 3.0, 4.0, 2.0, -2.0, 3000.0),
            row(3000.0, 5.0, 2.0, 0.0, -2.0, 4000.0),
            row(3500.0, 0.0, 2.0, 0.0, 0.0, 0.0),
        ]
    }

    fn about() -> Value {
        serde_json::json!({
            "version": "1.1",
            "software_version": "2.0.1",
            "date": "2020-06-01T101500+0200",
            "product_id": 2316,
            "product_name": "Kite",
            "serial_number": "PI000000",
            "controller_model": "iPhone",
            "controller_application": "com.parrot.freeflight3",
        })
    }

    fn json(rows: &[Vec<f64>]) -> Vec<u8> {
        let mut file = about();
        file[COLUMNS] = NAMES.iter().map(|(name, ..)| *name).collect();
        file[ROWS] = serde_json::json!(rows);
        for row in file[ROWS].as_array_mut().unwrap() {
            row[12] = (row[12] == 1.0).into();
        }
        file.to_string().into_bytes()
    }

    fn pud(rows: &[Vec<f64>]) -> Vec<u8> {
        let mut file = about();
        file[COLUMNS] = NAMES
            .iter()
            .map(|(name, kind, size)| {
                serde_json::json!({ "name": name, "type": kind, "size": size })
            })
            .collect();
        let mut file = file.to_string().into_bytes();
        file.push(0);
        for row in rows {
            for (value, (_, kind, size)) in row.iter().zip(NAMES) {
                match (kind, size) {
                    ("integer" | "boolean", 1) => file.push(*value as i8 as u8),
                    ("integer", _) => file.extend((*value as i32).to_le_bytes()),
                    ("float", _) => file.extend((*value as f32).to_le_bytes()),
                    _ => file.extend(value.to_le_bytes()),
                }
            }
        }
        file
    }

    fn import(bytes: &[u8]) -> Flight {
        ParrotImporter
            .import(bytes, &ImportContext::default())
            .unwrap()
    }

    #[test]
    fn the_columns_are_in_the_units_and_the_signs_of_the_model() {
        let flight = import(&json(&rows()));
        let at = |channel, t| flight.value_at(channel, t).unwrap();

        assert_eq!(
            flight.main_timeline().unwrap().t,
            [0.0, 0.5, 1.0, 1.5, 2.0, 2.5]
        );
        assert_eq!(at(Channel::HeightAboveTakeoff, 1.5), 3.0);
        assert_eq!(at(Channel::Velocity(Axis::North), 1.5), -2.0);
        assert_eq!(at(Channel::Velocity(Axis::East), 1.5), 1.5);
        assert_eq!(at(Channel::HorizontalSpeed, 1.5), 2.5);
        assert_eq!(at(Channel::VerticalSpeed, 1.5), 2.0);
        assert!((at(Channel::Attitude(Angle::Yaw), 1.5) - 274.056).abs() < 0.01);
        let start = flight.start.unwrap();
        assert_eq!(start.to_string(), "2020-06-01T08:15:01Z");
        assert_eq!(flight.meta.utc_offset, Some(7200));
    }

    #[test]
    fn positions_and_charges_not_known_yet_are_missing() {
        let flight = import(&json(&rows()));
        let charge = Channel::Battery(BatteryId::Total, BatteryChannel::ChargeLevel);

        for (channel, expected) in [(Channel::Latitude, 10.5), (charge, 80.0)] {
            let values = flight.values(channel).unwrap();
            assert!(values.get(0).is_nan());
            assert_eq!(values.get(1), expected);
        }
    }

    #[test]
    fn heights_in_meters_are_kept() {
        let mut rows = rows();
        rows.iter_mut().for_each(|row| row[11] /= 1000.0);

        let flight = import(&json(&rows));

        assert_eq!(flight.value_at(Channel::HeightAboveTakeoff, 1.5), Some(3.0));
    }

    #[test]
    fn the_rows_in_binary_read_as_those_in_json() {
        let mut file = pud(&rows());
        file.extend([1, 2, 3]);

        let (binary, text) = (import(&file), import(&json(&rows())));

        assert_eq!(
            binary.main_timeline().unwrap().t,
            text.main_timeline().unwrap().t
        );
        for channel in [
            Channel::Latitude,
            Channel::HeightAboveTakeoff,
            Channel::VerticalSpeed,
        ] {
            let values = |flight: &Flight| format!("{:?}", flight.values(channel));
            assert_eq!(values(&binary), values(&text));
        }
        assert_eq!(binary.events(), text.events());
        assert_eq!(
            format!("{:?}", binary.streams()),
            format!("{:?}", text.streams())
        );
    }

    #[test]
    fn a_column_of_an_unknown_type_is_an_error() {
        let mut file = about();
        file[COLUMNS] = serde_json::json!([{ "name": "time", "type": "text", "size": 4 }]);

        let import = ParrotImporter.import(file.to_string().as_bytes(), &ImportContext::default());

        assert!(import.is_err());
    }

    #[test]
    fn the_aircraft_its_states_and_its_alerts_are_told() {
        let flight = import(&json(&rows()));
        let meta = &flight.meta;

        assert_eq!(meta.aircraft.manufacturer.as_deref(), Some("Parrot"));
        assert_eq!(meta.aircraft.model.as_deref(), Some("Bebop 2"));
        let app = meta.app.as_ref().unwrap();
        assert_eq!(app.name.as_deref(), Some("FreeFlight 3"));
        assert_eq!(app.platform.as_deref(), Some("iOS"));
        let state = |channel, t| flight.state_at(channel, t).unwrap().label.clone();
        assert_eq!(state(Channel::FlightMode, 1.0), "Flying");
        assert_eq!(state(Channel::OnGround, 0.0), "On ground");
        assert_eq!(state(Channel::MotorsOn, 1.5), "On");
        assert_eq!(state(Channel::MotorsOn, 2.0), "Off");
        assert_eq!(state(Channel::Flag(Flag::LowBattery), 1.5), "On");
        assert_eq!(state(Channel::GnssUnused, 1.0), "Off");
        assert_eq!(state(Channel::GnssUnused, 1.5), "On");
        let messages: Vec<_> = flight
            .events()
            .iter()
            .filter(|event| event.kind == EventKind::Message)
            .map(|event| (event.t, event.message.as_deref().unwrap()))
            .collect();
        assert_eq!(
            messages,
            [
                (1.5, "Flip backward"),
                (2.0, "Motors stopped: a propeller is blocked")
            ]
        );
    }

    #[test]
    fn its_files_are_known_from_their_first_bytes() {
        let sniff = |head: &[u8]| ParrotImporter.sniff("flight.json", head);

        assert_eq!(sniff(&pud(&rows())), Confidence::Sure);
        assert_eq!(sniff(about().to_string().as_bytes()), Confidence::Sure);
        assert_eq!(sniff(b"{\"exchange\": {}}"), Confidence::No);
        assert_eq!(sniff(b"time,details_headers"), Confidence::No);
    }
}
