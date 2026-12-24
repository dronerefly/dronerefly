use std::collections::BTreeMap;

use dronerefly_model::{
    Channel, ChannelKind, Event, EventKind, EventOrigin, Flight, FlightData, FrameData, LogMeta,
    Media, MediaKind, MediaTime, Quantity, Severity, StateCategory, StateValue, States, Traffic,
    TrafficId, TrafficReport, Values,
};

use crate::{read, read_header, write, FileError, VERSION};

/// A flight with a bit of everything a file must keep
fn data() -> FlightData {
    let mut meta = LogMeta::default();
    meta.aircraft.model = Some("Mini 4 Pro".into());
    meta.source.format = "dji".into();
    meta.source.format_name = Some("DJI flight record".into());
    let mut data = FlightData::from_frames(meta, frames());
    let image = |t, time, latitude, data: &[u8]| Media {
        t,
        time,
        kind: MediaKind::Snapshot,
        mime: "image/jpeg".into(),
        width: Some(1280),
        height: Some(720),
        latitude,
        longitude: latitude,
        data: data.into(),
    };
    // Bytes that are no text
    data.push_media(vec![
        image(0.2, MediaTime::Taken, Some(45.5), &[0xFF, 0xD8, 0, 0xFF]),
        image(5.0, MediaTime::Written, None, &[0xFF, 0xD8, 1]),
    ]);
    data
}

fn frames() -> FrameData {
    let event = |t, message: &str, value| Event {
        t,
        kind: EventKind::Message,
        severity: Severity::Warning,
        message: Some(message.into()),
        value,
        count: 1,
        origin: EventOrigin::Recorded,
    };
    let aircraft = Traffic {
        id: "4aca94".into(),
        id_type: TrafficId::Icao,
        source: None,
        latitude: 45.1,
        longitude: 6.2,
        height_above_drone: Some(-12.5),
        altitude_msl: None,
        heading: None,
        horizontal_speed: None,
        distance: None,
        severity: Some(Severity::Caution),
    };
    let report = |t, records| TrafficReport { t, records };
    let radar = Channel::custom("x_radar", "Radar", "dB", ChannelKind::Sampled).unwrap();
    let mode = |code| StateValue::new("Automatic", StateCategory::Automatic).with_code(code);
    let t = vec![0.0, 0.1, 0.2, 0.30000000000000004, 5.0];
    FrameData {
        // Finer than a millisecond
        start: Some("2024-09-01T12:55:49.479123Z".parse().unwrap()),
        series: BTreeMap::from([
            (
                Channel::Latitude,
                Values::F64(vec![f64::NAN, 45.471866878987406, 45.5, 45.5, 45.5]),
            ),
            (
                Channel::HeightAboveTakeoff,
                Values::F32(vec![0.0, 1.0, f32::NAN, 3.0, 0.0]),
            ),
            (radar, Values::F32(vec![1.0, 2.0, 3.0, 4.0, 5.0])),
        ]),
        states: BTreeMap::from([
            // Nothing before the third frame, and a value never reached
            (
                Channel::MotorsOn,
                States {
                    t: vec![t[2], t[4]],
                    changes: vec![1, 0],
                    values: vec![StateValue::bool(false), StateValue::bool(true)],
                },
            ),
            // Two values with the same label
            (
                Channel::FlightMode,
                States {
                    t: vec![t[0], t[1], t[3]],
                    changes: vec![0, 1, 0],
                    values: vec![mode(3), mode(7), mode(9)],
                },
            ),
        ]),
        events: vec![
            event(-1.0, "Before the first frame", None),
            event(0.1, "Height limit {}", Some((Quantity::Length, 120.0))),
            event(0.15, "Été", None),
            event(9.0, "After the last", None),
        ],
        traffic: vec![
            report(0.1, vec![aircraft.clone(), aircraft]),
            report(0.25, Vec::new()),
        ],
        t,
    }
}

fn same(a: &Flight, b: &Flight) {
    assert_eq!(a.meta, b.meta);
    assert_eq!(a.start, b.start);
    assert_eq!(a.computed(), b.computed());
    // Debug writes the missing values too, which are equal to none
    assert_eq!(format!("{:?}", a.streams()), format!("{:?}", b.streams()));
    assert_eq!(a.events(), b.events());
    assert_eq!(a.traffic(), b.traffic());
    assert_eq!(a.media(), b.media());
    assert_eq!(a.summary, b.summary);
}

#[test]
fn a_flight_is_read_back_as_it_was() {
    let flight = Flight::new(data());
    let bytes = write(&flight).unwrap();
    same(&flight, &read(&bytes).unwrap());
}

#[test]
fn a_flight_without_a_date_events_nor_traffic_too() {
    let frames = FrameData {
        start: None,
        events: Vec::new(),
        traffic: Vec::new(),
        ..frames()
    };
    let flight = Flight::new(FlightData::from_frames(LogMeta::default(), frames));
    same(&flight, &read(&write(&flight).unwrap()).unwrap());
}

#[test]
fn the_header_tells_the_flight_without_its_rows() {
    let flight = Flight::new(data());
    let header = read_header(&write(&flight).unwrap()).unwrap();
    assert_eq!(header.version, VERSION);
    // The records of what the log recorded
    let streams = flight.data().streams;
    assert_eq!(header.rows, streams.iter().map(|s| s.len()).sum::<usize>());
    assert_eq!(header.start, flight.start);
    assert_eq!(header.meta, flight.meta);
    assert_eq!(header.summary, flight.summary);
}

#[test]
fn a_flight_without_records_is_refused() {
    let flight = Flight::new(FlightData::default());
    assert_eq!(write(&flight), Err(FileError::NoRecords));
}

#[test]
fn another_file_is_not_a_flight() {
    assert_eq!(read(b"").unwrap_err(), FileError::NotAFlight);
    assert_eq!(read(b"[Flight log]").unwrap_err(), FileError::NotAFlight);
    assert!(matches!(read(b"PAR1"), Err(FileError::Invalid(_))));
}

#[test]
fn a_file_of_a_later_major_version_is_refused() {
    let mut bytes = write(&Flight::new(data())).unwrap();
    let key = b"dronerefly.format";
    let place = bytes.windows(key.len()).position(|w| w == key).unwrap();
    let version = bytes[place..].windows(3).position(|w| w == b"1.0").unwrap() + place;
    bytes[version] = b'2';
    assert_eq!(
        read(&bytes).unwrap_err(),
        FileError::TooRecent {
            found: (2, 0),
            supported: VERSION
        }
    );
    // A later minor only adds
    bytes[version..version + 3].copy_from_slice(b"1.9");
    assert!(read(&bytes).is_ok());
}

#[test]
fn a_damaged_file_is_an_error_at_worst() {
    let bytes = write(&Flight::new(data())).unwrap();
    for end in 0..bytes.len() {
        assert!(read(&bytes[..end]).is_err());
    }
    for place in 0..bytes.len() {
        for flip in [0x01, 0x80, 0xff] {
            let mut damaged = bytes.clone();
            damaged[place] ^= flip;
            let _ = read(&damaged);
        }
    }
}

#[test]
fn streams_at_their_own_rates_are_read_back_at_them() {
    let mut data = data();
    let gps: Vec<f64> = (0..4).map(f64::from).collect();
    let attitude: Vec<f64> = (0..16).map(|i| f64::from(i) * 0.2).collect();
    data.streams.push(dronerefly_model::Stream::sampled(
        "gps",
        gps,
        BTreeMap::from([(
            Channel::GnssSatellites,
            Values::F32(vec![9.0, 10.0, 11.0, 12.0]),
        )]),
    ));
    data.streams.push(dronerefly_model::Stream::sampled(
        "attitude",
        attitude.clone(),
        BTreeMap::from([(
            Channel::Attitude(dronerefly_model::Angle::Roll),
            Values::F32(attitude.iter().map(|&t| t as f32).collect()),
        )]),
    ));
    // Thinned to fit in memory: the rate of the log is kept
    data.streams.last_mut().unwrap().original_rate = Some(500.0);
    let flight = Flight::new(data);
    let back = read(&write(&flight).unwrap()).unwrap();
    same(&flight, &back);
    let attitude = back
        .streams()
        .iter()
        .find(|s| s.name == "attitude")
        .unwrap();
    assert_eq!(attitude.original_rate, Some(500.0));
    let roll = Channel::Attitude(dronerefly_model::Angle::Roll);
    assert_eq!(back.timeline(roll).unwrap().t.len(), 16);
    assert_eq!(back.timeline(Channel::GnssSatellites).unwrap().t.len(), 4);
}

#[test]
fn other_tools_read_a_row_per_record_of_a_stream() {
    use parquet::file::reader::{FileReader, SerializedFileReader};
    use parquet::record::Field;

    let flight = Flight::new(data());
    let bytes = bytes::Bytes::from(write(&flight).unwrap());
    let reader = SerializedFileReader::new(bytes).unwrap();
    let rows: Vec<BTreeMap<String, Field>> = reader
        .get_row_iter(None)
        .unwrap()
        .map(|row| {
            row.unwrap()
                .get_column_iter()
                .map(|(n, f)| (n.clone(), f.clone()))
                .collect()
        })
        .collect();
    let of = |stream: &str| {
        let name = Field::Str(stream.to_owned());
        rows.iter().filter(move |row| row["stream"] == name)
    };
    // The frames, a row each, with their latitude, and nothing of the other streams
    assert_eq!(of("frames").count(), 5);
    assert!(of("frames").all(|row| row["flight_mode"] == Field::Null));
    assert!(of("flight_mode").all(|row| row["latitude"] == Field::Null));
    // A state once per change, by its label, made unique by its code
    let modes: Vec<&Field> = of("flight_mode").map(|row| &row["flight_mode"]).collect();
    let label = |text: &str| Field::Str(text.to_owned());
    assert_eq!(
        modes,
        [
            &label("Automatic (3)"),
            &label("Automatic (7)"),
            &label("Automatic (3)")
        ]
    );
    // A record per row, as a struct; a report of no aircraft as a row without one
    let traffic: Vec<&Field> = of("traffic").map(|row| &row["traffic"]).collect();
    assert_eq!(traffic.len(), 3);
    assert!(matches!(traffic[0], Field::Group(_)));
    assert_eq!(traffic[2], &Field::Null);
    // The events the log recorded, not those the model finds
    assert_eq!(of("events").count(), 4);
    // Microseconds since time 0, the first record of any stream, an event here
    let first = of("events").next().unwrap();
    assert_eq!(first["t"], Field::Long(0));
    let frame = of("frames").next().unwrap();
    assert_eq!(frame["t"], Field::Long(1_000_000));
    assert!(!rows[0].contains_key("time"));
}

#[test]
fn what_is_computed_is_left_out() {
    use parquet::file::reader::{FileReader, SerializedFileReader};

    let flight = Flight::new(data());
    assert!(flight.is_computed(Channel::Phase));
    let bytes = bytes::Bytes::from(write(&flight).unwrap());
    let reader = SerializedFileReader::new(bytes).unwrap();
    let schema = reader.metadata().file_metadata().schema_descr();
    let names: Vec<String> = schema.columns().iter().map(|c| c.path().string()).collect();
    for channel in flight.computed() {
        assert!(
            !names.iter().any(|n| *n == channel.id()),
            "{}",
            channel.id()
        );
    }
    // The labels and units of the specification's channels are in it, not in the file
    let columns: crate::footer::Columns = serde_json::from_str(
        reader
            .metadata()
            .file_metadata()
            .key_value_metadata()
            .unwrap()
            .iter()
            .find(|e| e.key == crate::footer::COLUMNS)
            .and_then(|e| e.value.as_deref())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(columns["latitude"].label, "");
    assert_eq!(columns["x_radar"].label, "Radar");
    assert_eq!(columns["x_radar"].unit, "dB");
    assert!(columns["traffic"].fields.is_empty());
}

#[test]
fn a_footer_of_the_format_reads_as_ours() {
    // With the channels of someone else, and their fields
    let columns = r#"{
  "attitude_roll": { "kind": "sampled", "stream": "attitude" },
  "x_acme_radar_height": { "kind": "sampled", "stream": "radar", "label": "Radar height", "unit": "m" },
  "flight_mode": {
    "kind": "state",
    "values": [{ "label": "Loiter", "category": "positioning" }, { "label": "RTL", "category": "return_home" }]
  },
  "traffic": { "kind": "records" },
  "x_acme_obstacles": {
    "kind": "records",
    "label": "Obstacles",
    "fields": {
      "distance": { "label": "Distance", "unit": "m" },
      "bearing": { "label": "Bearing", "unit": "°" }
    }
  }
}"#;
    let streams = r#"{ "main": { "label": "Main frames", "original_rate": 2000 } }"#;
    let columns: crate::footer::Columns = serde_json::from_str(columns).unwrap();
    assert_eq!(columns["attitude_roll"].stream, "attitude");
    assert_eq!(columns["flight_mode"].values.len(), 2);
    assert_eq!(columns["x_acme_radar_height"].unit, "m");
    assert_eq!(columns["x_acme_obstacles"].fields["distance"].unit, "m");
    let streams: crate::footer::Streams = serde_json::from_str(streams).unwrap();
    assert_eq!(streams["main"].original_rate, Some(2000.0));
}

/// The files of the site's example in Python, but for their compression
#[test]
fn a_file_written_in_python_is_read_in_snappy_and_refused_in_another() {
    let flight = read(include_bytes!("../fixtures/python-snappy.refly")).unwrap();
    assert_eq!(flight.meta.aircraft.model.as_deref(), Some("Falcon 2"));
    let height = flight.value_at(Channel::HeightAboveTakeoff, 2.0).unwrap();
    assert!((height - 9.8).abs() < 1e-5, "{height}");
    let mode = flight.state_at(Channel::FlightMode, 1.9).unwrap();
    assert_eq!(mode.label, "RTL");
    let mut messages = flight.events().iter().filter_map(|e| e.message.as_deref());
    assert!(messages.any(|message| message == "Strong wind"));

    let other = include_bytes!("../fixtures/python-zstd.refly");
    let error = read(other).unwrap_err();
    assert_eq!(error, FileError::Compression("Zstandard".into()));
    // What its footer says is still known
    let header = read_header(other).unwrap();
    assert_eq!(header.meta.aircraft.model.as_deref(), Some("Falcon 2"));
}

/// That of the example in Python, as a version 1.7 could write it: a shape of aircraft, a severity
/// and an origin of events that this one doesn't have, a kind of column too, a null list, a number
/// written as a float, a count as integers and a state the footer doesn't describe
#[test]
fn a_file_of_a_later_minor_version_loses_only_what_is_new() {
    let flight = read(include_bytes!("../fixtures/later-minor.refly")).unwrap();
    assert_eq!(flight.meta.aircraft.model.as_deref(), Some("Falcon 2"));
    assert_eq!(flight.meta.aircraft.airframe, None);
    assert_eq!(flight.meta.utc_offset, Some(7200));
    assert_eq!(flight.value_at(Channel::GnssSatellites, 1.0), Some(12.0));
    let mode = flight.state_at(Channel::FlightMode, 1.9).unwrap();
    assert_eq!(
        (mode.label.as_str(), mode.category),
        ("RTL", StateCategory::Other)
    );
    let mut events = flight.events().iter();
    let wind = events.find(|e| e.message.as_deref() == Some("Strong wind"));
    assert_eq!(wind.unwrap().severity, Severity::Info);
}
