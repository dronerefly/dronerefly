use std::collections::BTreeMap;

use dronerefly_model::{
    Channel, ChannelKind, Event, EventKind, EventOrigin, FlightData, FlightLog, Quantity, Series,
    Severity, StateCategory, StateValue, States, Timeline, Traffic, TrafficId, TrafficReport,
};

use crate::{read, read_header, write, FileError, VERSION};

/// A flight with a bit of everything a file must keep
fn data() -> FlightData {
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
    let mut data = FlightData {
        // Finer than a millisecond
        timeline: Timeline::new(
            Some("2024-09-01T12:55:49.479123Z".parse().unwrap()),
            vec![0.0, 0.1, 0.2, 0.30000000000000004, 5.0],
        ),
        series: BTreeMap::from([
            (
                Channel::Latitude,
                Series::F64(vec![f64::NAN, 45.471866878987406, 45.5, 45.5, 45.5]),
            ),
            (
                Channel::HeightAboveTakeoff,
                Series::F32(vec![0.0, 1.0, f32::NAN, 3.0, 0.0]),
            ),
            (radar, Series::F32(vec![1.0, 2.0, 3.0, 4.0, 5.0])),
        ]),
        states: BTreeMap::from([
            // Nothing before the third frame, and a value never reached
            (
                Channel::MotorsOn,
                States {
                    transitions: vec![(2, 1), (4, 0)],
                    values: vec![StateValue::bool(false), StateValue::bool(true)],
                },
            ),
            // Two values with the same label
            (
                Channel::FlightMode,
                States {
                    transitions: vec![(0, 0), (1, 1), (3, 0)],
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
        ..FlightData::default()
    };
    data.meta.aircraft.model = Some("Mini 4 Pro".into());
    data.meta.source.format = "DJI flight record".into();
    data
}

fn same(a: &FlightLog, b: &FlightLog) {
    assert_eq!(a.meta, b.meta);
    assert_eq!(a.timeline.start, b.timeline.start);
    assert_eq!(a.timeline.t, b.timeline.t);
    assert_eq!(a.computed, b.computed);
    // Debug writes the missing values too, which are equal to none
    assert_eq!(format!("{:?}", a.series), format!("{:?}", b.series));
    assert_eq!(a.states, b.states);
    assert_eq!(a.events, b.events);
    assert_eq!(a.traffic, b.traffic);
    assert_eq!(a.phases, b.phases);
    assert_eq!(a.summary, b.summary);
}

#[test]
fn a_flight_is_read_back_as_it_was() {
    let flight = FlightLog::new(data());
    let bytes = write(&flight).unwrap();
    same(&flight, &read(&bytes).unwrap());
}

#[test]
fn a_flight_without_a_date_events_nor_traffic_too() {
    let mut data = data();
    data.timeline.start = None;
    data.events.clear();
    data.traffic.clear();
    let flight = FlightLog::new(data);
    same(&flight, &read(&write(&flight).unwrap()).unwrap());
}

#[test]
fn the_header_tells_the_flight_without_its_rows() {
    let flight = FlightLog::new(data());
    let header = read_header(&write(&flight).unwrap()).unwrap();
    assert_eq!(header.version, VERSION);
    assert_eq!(header.frames, 5);
    assert_eq!(header.start, flight.timeline.start);
    assert_eq!(header.meta, flight.meta);
    assert_eq!(header.summary, flight.summary);
}

#[test]
fn a_flight_without_frames_is_refused() {
    let flight = FlightLog::new(FlightData::default());
    assert_eq!(write(&flight), Err(FileError::NoFrames));
}

#[test]
fn another_file_is_not_a_flight() {
    assert_eq!(read(b"").unwrap_err(), FileError::NotAFlight);
    assert_eq!(read(b"[Flight log]").unwrap_err(), FileError::NotAFlight);
    assert!(matches!(read(b"PAR1"), Err(FileError::Invalid(_))));
}

#[test]
fn a_file_of_a_later_major_version_is_refused() {
    let mut bytes = write(&FlightLog::new(data())).unwrap();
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
    let bytes = write(&FlightLog::new(data())).unwrap();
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
