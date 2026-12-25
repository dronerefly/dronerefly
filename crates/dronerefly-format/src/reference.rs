//! The reference files: what a version of the format wrote, read the same by every later one.
//!
//! `fixtures/v1.0/everything.refly` holds all that version 1.0 has, and `everything.json` what is
//! read of it. Once a version is released, its files never change: a test that fails here is a
//! change of the format to undo. To add to the format, raise [`VERSION`]'s minor, add to
//! [`everything`], and write the files of the new version beside the others:
//!
//! ```sh
//! cargo test -p dronerefly-format write_the_reference -- --ignored
//! ```

use std::collections::BTreeMap;
use std::path::PathBuf;

use bytes::Bytes;
use dronerefly_model::{
    Aircraft, Airframe, App, BatteryChannel, BatteryId, BatteryInfo, Channel, ChannelKind, Device,
    Event, EventKind, EventOrigin, Field, Filter, FilterInput, FilterKind, FilterShape, Flight,
    FlightData, LogMeta, Media, MediaKind, MediaTime, MotorChannel, Quantity, RecordedBy, Records,
    Reported, Severity, Source, StateCategory, StateValue, States, Stream, StreamData, Traffic,
    TrafficId, TrafficReport, TrafficSource, Tuning, Values,
};
use parquet::file::reader::{FileReader, SerializedFileReader};
use serde_json::{json, Map, Value};

use crate::{read, read_header, write, VERSION};

/// The versions that have reference files
const VERSIONS: &[&str] = &["1.0"];

fn folder(version: &str) -> PathBuf {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    fixtures.join(format!("v{version}"))
}

/// The file of a version that holds all it has
fn reference(version: &str) -> Vec<u8> {
    std::fs::read(folder(version).join("everything.refly")).unwrap()
}

#[test]
fn every_version_is_read_as_it_was() {
    for version in VERSIONS {
        assert_same(version, "everything.json", &reference(version));
    }
    // Written by another tool
    let python = include_bytes!("../fixtures/python-snappy.refly");
    assert_same("1.0", "python.json", python);
}

/// The files of today too are read by the readers of before: the same columns, of the same types,
/// and the same footer
#[test]
fn every_version_is_written_as_it_was() {
    for version in VERSIONS {
        let file = reference(version);
        let again = layout(&write(&read(&file).unwrap()).unwrap());
        if let Some(difference) = missing(&layout(&file), &again, "") {
            panic!("a flight of version {version} is written otherwise: {difference}");
        }
    }
}

#[test]
fn the_reference_of_this_version_has_every_channel() {
    let version = format!("{}.{}", VERSION.0, VERSION.1);
    assert_eq!(VERSIONS.last(), Some(&version.as_str()));
    let flight = read(&reference(&version)).unwrap();
    for channel in recorded() {
        assert!(
            flight.has(channel) && !flight.is_computed(channel),
            "`{}` isn't in the reference: a new channel is for a new minor version",
            channel.id()
        );
    }
}

/// Those a flight has one of only
#[test]
fn the_names_of_the_choices_stay() {
    let shapes = [
        (Airframe::Quad, "quad"),
        (Airframe::Hexa, "hexa"),
        (Airframe::Octo, "octo"),
        (Airframe::OctoQuad, "octo_quad"),
        (Airframe::Wing, "wing"),
        (Airframe::Tri, "tri"),
        (Airframe::Plane, "plane"),
        (Airframe::Vtol, "vtol"),
        (Airframe::Helicopter, "helicopter"),
        (Airframe::Rover, "rover"),
    ];
    for (shape, name) in shapes {
        assert_eq!(json!(shape), name);
        assert_eq!(
            serde_json::from_value::<Airframe>(json!(name)).unwrap(),
            shape
        );
    }
    for (by, name) in [(RecordedBy::App, "app"), (RecordedBy::Aircraft, "aircraft")] {
        assert_eq!(json!(by), name);
        assert_eq!(
            serde_json::from_value::<RecordedBy>(json!(name)).unwrap(),
            by
        );
    }
}

/// Writes the files of this version, never over those there
#[test]
#[ignore = "writes the reference files of a new version"]
fn write_the_reference() {
    let folder = folder(&format!("{}.{}", VERSION.0, VERSION.1));
    let file = write(&Flight::new(everything())).unwrap();
    std::fs::create_dir(&folder).expect("the files of a version are written once");
    let write = |name: &str, file: &[u8]| {
        let told = serde_json::to_string(&told(file)).unwrap() + "\n";
        std::fs::write(folder.join(name), told).unwrap();
    };
    write("everything.json", &file);
    write(
        "python.json",
        include_bytes!("../fixtures/python-snappy.refly"),
    );
    std::fs::write(folder.join("everything.refly"), file).unwrap();
}

/// Reads a file, and compares it with what a version read of it
fn assert_same(version: &str, expected: &str, file: &[u8]) {
    let json = std::fs::read_to_string(folder(version).join(expected)).unwrap();
    let json = serde_json::from_str(&json).unwrap();
    if let Some(difference) = missing(&json, &told(file), "") {
        panic!("version {version}, {expected}: read otherwise, {difference}");
    }
}

/// Where a value isn't what was expected. Of an object, only what was expected counts: a later
/// version adds to them.
fn missing(expected: &Value, found: &Value, place: &str) -> Option<String> {
    match (expected, found) {
        (Value::Object(expected), Value::Object(found)) => {
            expected.iter().find_map(|(key, value)| {
                missing(
                    value,
                    found.get(key).unwrap_or(&Value::Null),
                    &format!("{place}/{key}"),
                )
            })
        }
        (Value::Array(expected), Value::Array(found)) if expected.len() == found.len() => {
            let pairs = expected.iter().zip(found).enumerate();
            let mut pairs = pairs.map(|(i, (a, b))| missing(a, b, &format!("{place}/{i}")));
            pairs.find_map(|difference| difference)
        }
        _ if expected == found => None,
        _ => Some(format!("{place}: {found} instead of {expected}")),
    }
}

/// All that is read of a file, but what is computed from it
fn told(file: &[u8]) -> Value {
    let flight = read(file).unwrap();
    let streams = flight.data().streams;
    json!({
        "start": flight.start,
        "meta": flight.meta,
        // As its writer worked it out
        "summary": read_header(file).unwrap().summary,
        "streams": streams.iter().map(stream).collect::<Vec<_>>(),
    })
}

fn stream(stream: &Stream) -> Value {
    let content = match &stream.data {
        StreamData::Sampled { series, .. } => {
            let channels = series.iter().map(|(channel, values)| {
                let values: Vec<f64> = values.iter().collect();
                let told = json!({ "unit": channel.info().unit, "values": values });
                (channel.id(), told)
            });
            Value::Object(channels.collect())
        }
        StreamData::State { channel, states } => {
            let values = states
                .changes
                .iter()
                .map(|&i| &states.values[usize::from(i)]);
            json!({ channel.id(): values.collect::<Vec<_>>() })
        }
        StreamData::Records { channel, records } => {
            let told = match channel {
                Channel::Events => json!(records.events()),
                Channel::Traffic => json!(records.reports::<Traffic>()),
                Channel::Media => {
                    let media = records.media().into_iter();
                    media
                        .map(|image| json!({ "image": image, "data": *image.data }))
                        .collect()
                }
                _ => fields(records),
            };
            json!({ channel.id(): told })
        }
    };
    json!({
        "name": stream.name,
        "original_rate": stream.original_rate,
        "t": stream.t(),
        "channels": content,
    })
}

/// The records of someone else's channel, field by field
fn fields(records: &Records) -> Value {
    let fields = records.fields.iter().map(|(name, field)| {
        let values = match field {
            Field::Number(values) => json!(values),
            Field::Integer(values) => json!(values),
            Field::Text(values) => values.iter().map(|text| json!(text.as_deref())).collect(),
            Field::Bytes(values) => values.iter().map(|bytes| json!(bytes.as_deref())).collect(),
        };
        (name.clone(), values)
    });
    Value::Object(fields.collect())
}

/// What a file is made of, for the readers of another version or of another tool: the type of
/// each column, and the footer
fn layout(file: &[u8]) -> Value {
    let reader = SerializedFileReader::new(Bytes::copy_from_slice(file)).unwrap();
    let metadata = reader.metadata().file_metadata();
    let columns = metadata.schema_descr().columns().iter().map(|column| {
        let told = format!(
            "{:?} {:?} {}",
            column.physical_type(),
            column.logical_type_ref(),
            column.max_def_level()
        );
        (column.path().string(), json!(told))
    });
    let columns: Map<String, Value> = columns.collect();
    let footer = metadata.key_value_metadata().unwrap().iter();
    // The summary is worked out again: the way to can change, not its names, which its reading tells
    let footer = footer.filter(|entry| entry.key != crate::footer::SUMMARY);
    let footer = footer
        .filter(|entry| entry.key.starts_with("dronerefly.") && entry.key != crate::footer::FORMAT);
    let footer: Map<String, Value> = footer
        .map(|entry| {
            let text = entry.value.clone().unwrap();
            let json = serde_json::from_str(&text).unwrap_or(json!(text));
            (entry.key.clone(), json)
        })
        .collect();
    json!({ "columns": columns, "footer": footer })
}

/// The channels a file can have, a few of those with a number
fn recorded() -> Vec<Channel> {
    let pack = |channel| Channel::Battery(BatteryId::Pack(2), channel);
    let numbered = [
        Channel::Battery(BatteryId::Total, BatteryChannel::CellVoltage(1)),
        pack(BatteryChannel::Voltage),
        pack(BatteryChannel::CellVoltage(12)),
        Channel::Motor(1, MotorChannel::Output),
        Channel::Motor(8, MotorChannel::Rpm),
        Channel::Servo(1),
    ];
    Channel::catalog()
        .filter(|channel| !matches!(channel, Channel::Derived(_) | Channel::Phase))
        .chain(numbered)
        .collect()
}

/// A flight with all the format has: each channel, each kind of value, each choice
fn everything() -> FlightData {
    let mut data = FlightData {
        meta: meta(),
        start: Some("2026-06-26T10:30:00.123456Z".parse().unwrap()),
        streams: Vec::new(),
    };
    let of_kind = |kind| {
        let channels = recorded().into_iter();
        channels.filter(move |channel| channel.info().kind == kind)
    };
    let own = |id, label, unit, kind| Channel::custom(id, label, unit, kind).unwrap();

    // Each its own values, one missing
    let mut series = BTreeMap::new();
    let radar = own(
        "x_acme_radar_height",
        "Radar height",
        "m",
        ChannelKind::Sampled,
    );
    for (i, channel) in of_kind(ChannelKind::Sampled).chain([radar]).enumerate() {
        let value = i as f64 / 2.0;
        let values = [value, f64::NAN, value + 0.25];
        let values = match channel.info().quantity {
            Quantity::Coordinate => Values::F64(values.to_vec()),
            _ => Values::F32(values.iter().map(|&v| v as f32).collect()),
        };
        series.insert(channel, values);
    }
    // In two streams, the second thinned, of the battery alone
    let battery = |channel: &Channel| matches!(channel, Channel::Battery(..));
    let mut others = series.clone();
    others.retain(|channel, _| battery(channel));
    series.retain(|channel, _| !battery(channel));
    data.streams
        .push(Stream::sampled("main", vec![0.0, 0.1, 0.200_001], series));
    data.streams.push(Stream {
        original_rate: Some(2000.0),
        ..Stream::sampled("battery", vec![0.05, 1.05, 2.05], others)
    });

    let categories = [
        StateCategory::On,
        StateCategory::Off,
        StateCategory::Manual,
        StateCategory::Attitude,
        StateCategory::Positioning,
        StateCategory::Sport,
        StateCategory::Automatic,
        StateCategory::Takeoff,
        StateCategory::Landing,
        StateCategory::ReturnHome,
        StateCategory::Other,
    ];
    let light = own("x_acme_light", "Light", "", ChannelKind::State);
    for (i, channel) in of_kind(ChannelKind::State).chain([light]).enumerate() {
        let value = |at: usize| {
            let category = categories[(i + at) % categories.len()];
            StateValue::new(format!("Été {at}"), category)
        };
        let states = States {
            t: vec![0.0, 1.5, 2.0],
            changes: vec![0, 1, 0],
            values: vec![value(0), value(1).with_code(i as i64)],
        };
        data.push_state(channel, states);
    }

    data.push_events(events());
    data.push_traffic(traffic());
    let image = |t, time, kind, mime: &str, size: Option<u32>, position| Media {
        t,
        time,
        kind,
        mime: mime.into(),
        width: size,
        height: size,
        latitude: position,
        longitude: position,
        data: [0xFF, 0xD8, 0x00].into(),
    };
    data.push_media(vec![
        image(
            0.5,
            MediaTime::Taken,
            MediaKind::Snapshot,
            "image/jpeg",
            Some(640),
            Some(45.5),
        ),
        image(
            1.5,
            MediaTime::Written,
            MediaKind::Photo,
            "image/png",
            None,
            None,
        ),
    ]);
    let obstacles = Records {
        t: vec![0.5, 0.5, 1.5],
        fields: BTreeMap::from([
            (
                "distance".into(),
                Field::Number(vec![Some(12.5), None, None]),
            ),
            ("count".into(), Field::Integer(vec![None, Some(-3), None])),
            (
                "name".into(),
                Field::Text(vec![Some("Arbre é".into()), None, None]),
            ),
            (
                "shape".into(),
                Field::Bytes(vec![Some([0, 255].into()), None, None]),
            ),
        ]),
        // At the last time, none
        none: vec![false, false, true],
    };
    let channel = own("x_acme_obstacles", "Obstacles", "", ChannelKind::Records);
    data.streams.push(Stream::records(channel, obstacles));
    data
}

fn events() -> Vec<Event> {
    let kinds = [
        EventKind::Message,
        EventKind::Photo,
        EventKind::Snapshot,
        EventKind::VideoStart,
        EventKind::VideoStop,
        EventKind::Takeoff,
        EventKind::Landing,
        EventKind::LowBattery,
        EventKind::CriticalBattery,
        EventKind::FlightMode,
        EventKind::ReturnHome,
        EventKind::HomePoint,
        EventKind::Setting,
        EventKind::BatteryLevel,
        EventKind::Farthest,
        EventKind::GnssUnused,
        EventKind::SignalLost,
        EventKind::AutomaticAction,
    ];
    let severities = [
        Severity::Info,
        Severity::Caution,
        Severity::Warning,
        Severity::Critical,
    ];
    let events = kinds.into_iter().enumerate().map(|(i, kind)| Event {
        t: i as f64 / 8.0,
        kind,
        severity: severities[i % severities.len()],
        message: (i % 2 == 0).then(|| format!("Événement {i} à {{}}")),
        value: (i % 4 == 0).then_some((Quantity::Length, 120.5)),
        count: 1 + i as u32 % 3,
        origin: EventOrigin::Recorded,
    });
    events.collect()
}

fn traffic() -> Vec<TrafficReport> {
    let full = Traffic {
        id: "4aca94".into(),
        id_type: TrafficId::Icao,
        source: Some(TrafficSource::AdsB),
        latitude: 45.123_456_789,
        longitude: 6.25,
        height_above_drone: Some(-12.5),
        altitude_msl: Some(1500.5),
        heading: Some(270.5),
        horizontal_speed: Some(60.5),
        distance: Some(2500.5),
        severity: Some(Severity::Caution),
    };
    let bare = |id_type, source| Traffic {
        id: "x1".into(),
        id_type,
        source,
        height_above_drone: None,
        altitude_msl: None,
        heading: None,
        horizontal_speed: None,
        distance: None,
        severity: None,
        ..full.clone()
    };
    vec![
        TrafficReport {
            t: 0.5,
            records: vec![
                full.clone(),
                bare(TrafficId::Flarm, Some(TrafficSource::Flarm)),
                bare(TrafficId::Serial, Some(TrafficSource::RemoteId)),
                bare(TrafficId::Other, Some(TrafficSource::Other)),
                bare(TrafficId::Other, None),
            ],
        },
        // None any more
        TrafficReport {
            t: 1.5,
            records: Vec::new(),
        },
    ]
}

fn meta() -> LogMeta {
    let text = |text: &str| Some(text.to_owned());
    let device = |name: &str| Device {
        model: Some(format!("{name} model")),
        serial: Some(format!("{name} serial")),
        firmware: Some(format!("{name} firmware")),
    };
    let filter = |input, kind, shape| Filter {
        input,
        kind,
        hz: 100.5,
        max_hz: Some(500.5),
        expo: Some(5.5),
        harmonics: Some(3),
        cutoff_hz: Some(80.5),
        shape,
    };
    LogMeta {
        source: Source {
            format: "acme".into(),
            format_name: text("ACME flight log"),
            format_version: text("3"),
            importer: "acme-import 1.2.0".into(),
            sha256: text("5f70bf18a086007016e948b04aed3b82103a36bea41755b6cddfaf10ace3c6ef"),
            recorded_by: Some(RecordedBy::Aircraft),
            rounded: true,
        },
        aircraft: Aircraft {
            name: text("Bleue été"),
            manufacturer: text("ACME"),
            model: text("Falcon 2"),
            serial: text("AC20419"),
            firmware: text("1.0.4"),
            airframe: Some(Airframe::OctoQuad),
        },
        remote: Some(device("Remote")),
        cameras: vec![device("Wide"), device("Zoom")],
        gimbals: vec![device("Gimbal")],
        batteries: [BatteryId::Total, BatteryId::Pack(2)]
            .map(|id| BatteryInfo {
                id,
                serial: text("B0417"),
                cell_count: Some(6),
                cycle_count: Some(380),
                full_capacity: Some(5870),
                health: Some(97),
                firmware: text("2.0"),
            })
            .into(),
        app: Some(App {
            name: text("ACME Pilot"),
            platform: text("Android"),
            version: text("5.2"),
        }),
        address: text("Annecy, France"),
        utc_offset: Some(-12_600),
        reported: Some(Reported {
            duration: Some(1260.5),
            distance_traveled: Some(5400.5),
            max_height: Some(120.5),
            max_horizontal_speed: Some(15.5),
            max_vertical_speed: Some(5.5),
            photos: Some(12),
            video_time: Some(60.5),
        }),
        tuning: Some(Tuning {
            pid_sum_limit: Some(50.5),
            pid_sum_limit_yaw: Some(40.5),
            filters: vec![
                filter(
                    FilterInput::Gyro,
                    FilterKind::Lowpass,
                    Some(FilterShape::Pt1),
                ),
                filter(
                    FilterInput::DTerm,
                    FilterKind::Notch,
                    Some(FilterShape::Pt2),
                ),
                filter(
                    FilterInput::Yaw,
                    FilterKind::DynamicNotch,
                    Some(FilterShape::Pt3),
                ),
                filter(
                    FilterInput::Gyro,
                    FilterKind::MotorNotch,
                    Some(FilterShape::Biquad),
                ),
                filter(FilterInput::Gyro, FilterKind::MotorNotch, None),
            ],
        }),
    }
}
