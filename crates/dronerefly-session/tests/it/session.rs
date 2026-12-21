use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use dronerefly_import::{importer_for, ImportContext};
use dronerefly_model::FlightLog;
use dronerefly_session::{commands, Call, Caller, ErrorCode, Session};
use pollster::block_on;
use serde_json::{json, Value};

/// The flight of a log of the fixtures
fn flight(name: &str) -> Arc<FlightLog> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    let bytes = fs::read(path).unwrap();
    let importer = importer_for(name, &bytes).unwrap();
    Arc::new(importer.import(&bytes, &ImportContext::default()).unwrap())
}

fn session() -> Session {
    Session::new()
}

fn run(session: &mut Session, id: &str, params: Value) -> Value {
    block_on(session.run(Call::new(id, params).from(Caller::Host))).unwrap()
}

/// A session with the Spark fixture open: 304 s, one flight, tips and a warning
fn open() -> Session {
    let mut session = session();
    session.set_flight(flight("v11_spark.txt"));
    session
}

#[test]
fn commands_need_an_open_flight() {
    let mut session = session();
    let error = block_on(session.run(Call::new("playback_seek", json!({ "t": 3 })))).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
    assert!(error.fix.is_some());
    let spec = commands().find(|c| c.id == "channel_list").unwrap();
    assert!(session.availability(spec).is_err());

    let error = block_on(session.run(Call::new("no_such_command", json!({})))).unwrap_err();
    assert_eq!(error.code, ErrorCode::UnknownCommand);
}

#[test]
fn an_opened_flight_has_a_summary_and_channels_with_unique_ids() {
    let mut session = open();
    let summary = run(&mut session, "flight_summary", json!({}));
    assert_eq!(summary["summary"]["takeoffs"], 1);
    assert_eq!(summary["meta"]["aircraft"]["model"], "Spark");

    let channels = run(&mut session, "channel_list", json!({}));
    let ids: Vec<&str> = channels["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"height_above_takeoff"));
    assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len());
    // What the log has is recorded, what is worked out from it is told so
    let computed = |id: &str| {
        let channels = channels["channels"].as_array().unwrap();
        channels.iter().find(|c| c["id"] == id).unwrap()["computed"].clone()
    };
    assert_eq!(computed("height_above_takeoff"), false);
    assert_eq!(computed("vertical_speed"), false);
    assert_eq!(computed("horizontal_speed"), true);
    assert_eq!(computed("speed_3d"), true);
}

#[test]
fn channel_values_are_reduced_to_the_points_asked() {
    let mut session = open();
    let values = run(
        &mut session,
        "channel_values",
        json!({ "channel": "height_above_takeoff", "from": "10", "to": 200, "max_points": 100 }),
    );
    assert_eq!(values["unit"], "m");
    assert!(values["returned"].as_u64().unwrap() <= 100);
    assert_eq!(values["reduced"], true);
    let t = values["t"].as_array().unwrap();
    assert!(t.first().unwrap().as_f64().unwrap() >= 10.0);
    assert!(t.windows(2).all(|w| w[0].as_f64() <= w[1].as_f64()));
    // The maximum survives the reduction
    let max = values["values"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_f64)
        .fold(f64::MIN, f64::max);
    let all = run(
        &mut session,
        "channel_values",
        json!({ "channel": "height_above_takeoff", "from": 10, "to": 200, "max_points": 20000 }),
    );
    let all_max = all["values"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_f64)
        .fold(f64::MIN, f64::max);
    assert_eq!(max, all_max);

    let error = block_on(session.run(Call::new(
        "channel_values",
        json!({ "channel": "no_such_channel" }),
    )))
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[test]
fn the_playhead_moves_with_seek_play_and_events() {
    let mut session = open();
    assert_eq!(
        run(&mut session, "playback_seek", json!({ "t": 1e9 }))["t"],
        304.1
    );
    assert_eq!(
        run(&mut session, "playback_seek", json!({ "t": "100" }))["t"],
        100.0
    );

    run(&mut session, "playback_set_speed", json!({ "speed": 50 }));
    assert_eq!(session.speed(), 10.0);
    run(&mut session, "playback_play", json!({}));
    assert!(session.tick(1.0));
    assert_eq!(session.playhead(), 110.0);
    // Played to the end, the playback stops
    session.tick(100.0);
    assert!(!session.is_playing() && session.playhead() == 304.1);

    run(&mut session, "playback_seek", json!({ "t": 0 }));
    let step = run(
        &mut session,
        "playback_step_event",
        json!({ "direction": "next", "kind": "takeoff" }),
    );
    assert_eq!(step["event"]["kind"], "takeoff");
    assert_eq!(session.playhead(), step["t"].as_f64().unwrap());

    let mode = run(
        &mut session,
        "playback_step_flight_mode",
        json!({ "direction": "next" }),
    );
    assert_eq!(mode["flight_mode"], "Atti");
    assert_eq!(session.playhead(), mode["t"].as_f64().unwrap());
    let back = run(
        &mut session,
        "playback_step_flight_mode",
        json!({ "direction": "previous" }),
    );
    assert_eq!(back["flight_mode"], "Takeoff");
    assert!(back["t"].as_f64().unwrap() < mode["t"].as_f64().unwrap());
    assert_eq!(session.playhead(), back["t"].as_f64().unwrap());

    let telemetry = run(&mut session, "telemetry_at", json!({}));
    assert_eq!(telemetry["states"]["motors_on"], "On");
    assert!(telemetry["values"]["height_above_takeoff"].is_number());
}

#[test]
fn events_are_listed_by_page() {
    let mut session = open();
    let first = run(&mut session, "event_list", json!({ "limit": 3 }));
    let total = first["total"].as_u64().unwrap();
    assert!(total > 3);
    assert_eq!(first["events"].as_array().unwrap().len(), 3);
    assert_eq!(first["next_offset"], 3);

    let tips = run(
        &mut session,
        "event_list",
        json!({ "kind": "message", "limit": 1000 }),
    );
    assert!(tips["events"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e["kind"] == "message" && e["message"].is_string()));
    assert_eq!(tips["next_offset"], Value::Null);
}

#[test]
fn a_flight_file_opens_as_the_flight_it_was() {
    let flight = flight("v11_spark.txt");
    let file = dronerefly_parquet::write(&flight).unwrap();
    let mut session = session();
    block_on(session.run(Call::new("flight_open", json!({})).with_file(file))).unwrap();
    let opened = session.flight().unwrap();
    assert_eq!(opened.summary, flight.summary);
    assert_eq!(opened.events(), flight.events());
    assert_eq!(opened.meta, flight.meta);
}

#[test]
fn another_file_is_an_error_and_leaves_the_flight_open() {
    let mut session = open();
    let mut error = |call| block_on(session.run(call)).unwrap_err();
    let log = Call::new("flight_open", json!({})).with_file(b"# Notes".to_vec());
    assert_eq!(error(log).code, ErrorCode::UnknownFormat);
    let nothing = Call::new("flight_open", json!({}));
    assert_eq!(error(nothing).code, ErrorCode::InvalidParams);
    assert!(session.flight().is_some());
}

#[test]
fn a_flight_given_by_the_host_opens_without_a_file() {
    let mut session = open();
    let summary = run(&mut session, "flight_summary", json!({}));
    assert_eq!(summary["meta"]["aircraft"]["model"], "Spark");
    run(&mut session, "flight_close", json!({}));
    assert!(session.flight().is_none());
}

#[test]
fn read_only_commands_change_nothing() {
    for spec in commands() {
        let reads = spec.id.ends_with("_list")
            || spec.id.ends_with("_summary")
            || spec.id.ends_with("_values")
            || spec.id.ends_with("_at");
        assert_eq!(spec.effects.is_read_only(), reads, "{}", spec.id);
    }
}

#[test]
fn the_journal_tells_what_changed_once() {
    let mut session = open();
    let opened = session.changes();
    assert!(opened.flight);
    assert!(session.changes().is_empty());

    run(&mut session, "playback_seek", json!({ "t": 10 }));
    run(&mut session, "playback_seek", json!({ "t": 20 }));
    run(&mut session, "playback_set_speed", json!({ "speed": 2 }));
    let changes = session.changes();
    assert!(changes.playhead && changes.speed);
    assert!(!changes.playing && !changes.flight && !changes.selection);

    // The same value again is no change
    run(&mut session, "playback_set_speed", json!({ "speed": 2 }));
    assert!(session.changes().is_empty());

    run(&mut session, "playback_play", json!({}));
    session.tick(1.0);
    let changes = session.changes();
    assert!(changes.playing && changes.playhead);

    session.close_flight();
    assert!(session.changes().flight);
}

/// The channels of the ground under the open flight, as the viewer makes them: 12 m above the
/// ground at every frame, on a ground 3 m under the takeoff's
fn ground(session: &Session) -> Arc<dronerefly_model::FlightLog> {
    use dronerefly_model::{Channel, Derived, FlightData, FlightLog, Series, Stream};
    let flight = session.flight().unwrap();
    let t = flight.timeline(Channel::Latitude).unwrap().t.clone();
    let frames = t.len();
    let series = [
        (
            Channel::Derived(Derived::HeightAboveGround),
            Series::F32(vec![12.0; frames]),
        ),
        (
            Channel::Derived(Derived::GroundHeight),
            Series::F32(vec![-3.0; frames]),
        ),
    ];
    let mut data = FlightData::default();
    data.streams
        .push(Stream::sampled("ground", t, series.into_iter().collect()));
    Arc::new(FlightLog::new(data))
}

#[test]
fn the_ground_given_is_read_with_the_flight_until_it_closes() {
    use dronerefly_model::{Channel, Derived};
    let above = Channel::Derived(Derived::HeightAboveGround).id();
    let mut session = open();
    session.changes();
    let ids = |session: &mut Session| -> Vec<String> {
        run(session, "channel_list", json!({}))["channels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(!ids(&mut session).contains(&above));

    let given = ground(&session);
    assert!(session.set_ground(given));
    assert!(session.changes().ground);
    assert!(ids(&mut session).contains(&above));
    let now = run(&mut session, "telemetry_at", json!({ "t": 10 }));
    assert_eq!(now["values"][&above], 12.0);
    let values = run(&mut session, "channel_values", json!({ "channel": above }));
    assert_eq!(values["values"][0], 12.0);

    // Gone with its flight, and refused on another timeline
    run(&mut session, "flight_close", json!({}));
    assert!(session.ground().is_none());
    assert!(session.changes().ground);
    let mut other = open();
    let short = Arc::new(dronerefly_model::FlightLog::new(
        dronerefly_model::FlightData::default(),
    ));
    assert!(!other.set_ground(short));
    assert!(other.ground().is_none());
}

#[test]
fn the_aircraft_around_are_records_not_values() {
    let mut session = session();
    session.set_flight(flight("v8_mavic2enterprise.txt"));
    let list = run(&mut session, "channel_list", json!({}));
    let traffic = list["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|channel| channel["id"] == "traffic")
        .unwrap();
    assert_eq!(traffic["kind"], "records");

    let duration = run(&mut session, "flight_summary", json!({}))["summary"]["duration"]
        .as_f64()
        .unwrap();
    let seen = (0..duration as u32).find_map(|t| {
        let now = run(&mut session, "telemetry_at", json!({ "t": t }));
        let records = now["records"]["traffic"].as_array()?.clone();
        Some((records.first()?.clone(), records.len()))
    });
    // Counted from the records: no channel of their count
    let (aircraft, count) = seen.unwrap();
    assert_eq!(aircraft["id_type"], "icao");
    assert!(count >= 1);

    let values = Call::new("channel_values", json!({ "channel": "traffic" }));
    let error = block_on(session.run(values)).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParams);
}
