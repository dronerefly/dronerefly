//! Snapshots of the flights of the parser's fixture logs: their summary, metadata, channels,
//! phases and events, to catch any change when the parser or the model changes.

use std::fs;
use std::path::PathBuf;

use dronerefly_import::dji::{DjiImporter, Keychains};
use dronerefly_import::{ImportContext, ImportError, Importer, Needs};
use dronerefly_model::{Channel, EventKind, FlightLog, Phase, Severity};
use serde_json::{json, Value};

pub fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

pub fn import(name: &str) -> FlightLog {
    let bytes = fs::read(fixtures().join(format!("{name}.txt"))).unwrap();
    let keychains: Option<Keychains> = fs::read(fixtures().join(format!("{name}.keychains.json")))
        .ok()
        .map(|data| serde_json::from_slice(&data).unwrap());
    DjiImporter
        .import(&bytes, &ImportContext { keychains })
        .unwrap()
}

/// What a snapshot keeps of a flight
fn digest(log: &FlightLog) -> Value {
    let count = |kind: EventKind| log.events().iter().filter(|e| e.kind == kind).count();
    // The messages of the app, by their severity
    let messages = |severity: Severity| {
        let messages = log.events().iter().filter(|e| e.kind == EventKind::Message);
        messages.filter(|e| e.severity == severity).count()
    };
    json!({
        "summary": log.summary,
        "meta": log.meta,
        "frames": log.main_timeline().map_or(0, |t| t.len()),
        "gaps": log.main_timeline().map_or(0, |t| t.gaps().len()),
        "series": log.channels().filter(|c| log.series(*c).is_some()).map(|c| format!("{c:?}")).collect::<Vec<_>>(),
        "states": log.channels().filter(|c| *c != Channel::Phase).filter_map(|c| Some((c, log.states(c)?))).map(|(c, s)| {
            (format!("{c:?}"), s.values.iter().map(|v| format!("{} ({:?})", v.label, v.category)).collect::<Vec<_>>())
        }).collect::<std::collections::BTreeMap<_, _>>(),
        "phases": log.states(Channel::Phase).into_iter().flat_map(|s| s.runs(log.end())).filter(|(start, end, _)| end > start)
            .map(|(start, end, value)| format!("{:?} {start:.1}–{end:.1}", Phase::of(value))).collect::<Vec<_>>(),
        "events": {
            "tips": messages(Severity::Info),
            "warnings": messages(Severity::Warning),
            "photos": count(EventKind::Photo),
            "snapshots": count(EventKind::Snapshot),
            "videos": count(EventKind::VideoStart),
            "takeoffs": count(EventKind::Takeoff),
            "landings": count(EventKind::Landing),
        },
        // The events the model finds in the channels, as the reader sees them in meters
        "found": log.events().iter().filter(|e| matches!(e.kind,
            EventKind::FlightMode | EventKind::ReturnHome | EventKind::HomePoint
            | EventKind::Setting | EventKind::BatteryLevel | EventKind::Farthest
            | EventKind::GnssUnused | EventKind::SignalLost | EventKind::AutomaticAction))
            .map(|e| format!("{:.1} {:?} {}", e.t, e.severity,
                e.text(|_, v| format!("{v:.0} m")).unwrap_or_default()))
            .collect::<Vec<_>>(),
        // The images: their time, when it is found, their size and their weight
        "images": log.media().iter().map(|m| format!("{:.1} {:?} {}×{} {} bytes", m.t, m.time,
            m.width.unwrap_or(0), m.height.unwrap_or(0), m.data.len())).collect::<Vec<_>>(),
        // The ADS-B reports, and the aircraft by their addresses: each of 6 hexadecimal digits
        "traffic": {
            "reports": log.traffic().len(),
            "aircraft": log.traffic().iter().flat_map(|r| r.records.iter().map(|a| a.id.clone()))
                .collect::<std::collections::BTreeSet<_>>(),
        },
    })
}

macro_rules! fixture {
    ($($name:ident),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                // Sorted keys: serde_json keeps the insertion order when another crate of the
                // build enables its `preserve_order` feature
                insta::with_settings!({ sort_maps => true }, {
                    insta::assert_json_snapshot!(digest(&import(stringify!($name))));
                });
            }
        )*
    };
}

fixture!(
    v4,
    v8,
    v8_mavic2enterprise,
    v8_mavicpro,
    v8_mavicpro_2017,
    v8_phantom3,
    v9_inspire1,
    v10_phantom4pro,
    v11_mavic2,
    v11_mavic2enterprise,
    v11_spark,
    v14_mini4pro,
);

#[test]
fn encrypted_logs_need_their_keychains() {
    let bytes = fs::read(fixtures().join("v14_mini4pro.txt")).unwrap();
    assert!(matches!(DjiImporter.needs(&bytes), Ok(Needs::Keychains(_))));
    assert!(matches!(
        DjiImporter.import(&bytes, &ImportContext::default()),
        Err(ImportError::NeedsKeychains)
    ));

    let bytes = fs::read(fixtures().join("v10_phantom4pro.txt")).unwrap();
    assert!(matches!(DjiImporter.needs(&bytes), Ok(Needs::Nothing)));
}

#[test]
fn the_importer_is_found_from_the_file() {
    let bytes = fs::read(fixtures().join("v11_spark.txt")).unwrap();
    let importer = dronerefly_import::importer_for("DJIFlightRecord.txt", &bytes[..100]).unwrap();
    assert_eq!(importer.format(), "DJI flight record");
    assert!(dronerefly_import::importer_for("notes.txt", b"hello").is_none());
}

#[test]
fn values_follow_the_model_conventions() {
    for name in ["v10_phantom4pro", "v14_mini4pro"] {
        let log = import(name);
        let yaws = log
            .series(dronerefly_model::Channel::Attitude(
                dronerefly_model::Angle::Yaw,
            ))
            .unwrap();
        assert!(yaws.iter().all(|v| (0.0..360.0).contains(&v)), "{name}");
        // Vertical speed positive up: it agrees with the change of height
        let h = log
            .series(dronerefly_model::Channel::HeightAboveTakeoff)
            .unwrap();
        let v = log
            .series(dronerefly_model::Channel::VerticalSpeed)
            .unwrap();
        let t = &log
            .timeline(dronerefly_model::Channel::HeightAboveTakeoff)
            .unwrap()
            .t;
        let agreement: f64 = (10..t.len())
            .filter(|&i| t[i] - t[i - 10] > 0.0)
            .map(|i| (h.get(i) - h.get(i - 10)) / (t[i] - t[i - 10]) * v.get(i))
            .filter(|x| !x.is_nan())
            .sum();
        assert!(agreement > 0.0, "{name}");
        let s = &log.summary;
        assert!(s.air_time.unwrap() <= s.duration, "{name}");
    }
}
