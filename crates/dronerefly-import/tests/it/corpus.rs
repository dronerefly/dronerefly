//! The flights of the corpus of the parser (see `tests/corpus/README.md` in dji-log-parser): run
//! the parser's corpus test first, which downloads the logs and their keychains into the cache, with
//! `DJI_LOG_CORPUS_DIR` naming the same folder in both repositories. `tests/corpus/sources.json` is
//! a copy of the parser's.
//!
//! ```sh
//! cargo test -p dronerefly-import --release -- --ignored --nocapture corpus
//! ```
//!
//! Checks relations every flight must keep, and writes the summaries to `flights.json` in the
//! cache: the corpus logs aren't part of the repository, so neither are their snapshots.

use std::env;
use std::fs;
use std::path::PathBuf;

use dronerefly_import::dji::{DjiImporter, Keychains};
use dronerefly_import::{ImportContext, Importer};
use dronerefly_model::cells::cell_health;
use dronerefly_model::performance::{efficiency, yaw_response};
use dronerefly_model::{BatteryId, Channel, FlightLog};
use serde_json::{json, Value};

fn cache() -> PathBuf {
    env::var_os("DJI_LOG_CORPUS_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/dji-log-corpus"),
        PathBuf::from,
    )
}

#[test]
#[ignore = "needs the corpus cache"]
fn corpus() {
    let cache = cache();
    let sources: Vec<Value> = serde_json::from_slice(
        &fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/sources.json"),
        )
        .unwrap(),
    )
    .unwrap();

    let mut flights = Vec::new();
    let mut failures = Vec::new();
    let mut skipped = 0;
    for source in &sources {
        let name = source["name"].as_str().unwrap();
        let Ok(bytes) = fs::read(cache.join("logs").join(name)) else {
            skipped += 1;
            continue;
        };
        let keychains: Option<Keychains> =
            fs::read(cache.join("keychains").join(format!("{name}.json")))
                .ok()
                .map(|data| serde_json::from_slice(&data).unwrap());
        let log = match DjiImporter.import(&bytes, &ImportContext { keychains }) {
            Ok(log) => log,
            Err(dronerefly_import::ImportError::NeedsKeychains) => {
                skipped += 1;
                continue;
            }
            Err(error) => {
                failures.push(format!("{name}: {error}"));
                continue;
            }
        };

        let s = &log.summary;
        let mut check = |ok: bool, what: &str| {
            if !ok {
                failures.push(format!("{name}: {what}"));
            }
        };
        check(s.duration >= 0.0, "negative duration");
        check(
            s.air_time.is_none_or(|a| a <= s.duration + 1e-6),
            "air time over the duration",
        );
        check(
            s.air_time.is_none_or(|a| a == 0.0) == (s.takeoffs == Some(0)) || s.takeoffs.is_none(),
            "air time without takeoff",
        );
        check(
            s.max_descent_speed.is_none_or(|v| v > 0.0),
            "descent speed not positive",
        );
        check(
            s.charge_used.is_none_or(|c| (-100.0..=100.0).contains(&c)),
            "charge used out of range",
        );
        check(
            s.lowest_cell_voltage.is_none_or(|v| v > 0.0 && v < 5.0),
            "cell voltage out of range",
        );
        if let Some(area) = s.area {
            check(
                area.south <= area.north && area.west <= area.east,
                "area inverted",
            );
        }

        // Built again from its own data, as from a file: nothing more, nothing less
        let again = FlightLog::try_new(log.data()).unwrap();
        check(
            again.channels().eq(log.channels()) && again.computed() == log.computed(),
            "other channels when built again",
        );
        check(
            again.events() == log.events(),
            "other events when built again",
        );
        check(
            again.summary == log.summary,
            "other summary when built again",
        );
        check(
            log.channels()
                .all(|channel| Channel::from_id(&channel.id()) == Some(channel)),
            "a channel its id doesn't give back",
        );

        if let Some(difference) = crate::flight_file::difference(&log) {
            check(
                false,
                &format!("{difference} when read back from its flight file"),
            );
        }

        // The cells of each battery: a pack's own, or the whole battery's
        let cells: Vec<_> = log
            .meta
            .batteries
            .iter()
            .map(|b| b.id)
            .chain([BatteryId::Total])
            .filter_map(|id| cell_health(&log, id).map(|health| (format!("{id:?}"), health)))
            .collect();
        flights.push(json!({
            "name": name,
            "version": log.meta.source.format_version,
            "summary": s,
            "cells": cells,
            "yaw": yaw_response(&log),
            "efficiency": efficiency(&log),
            "events": log.events().iter().fold(std::collections::BTreeMap::new(), |mut counts, e| {
                *counts.entry(format!("{:?}", e.kind)).or_insert(0) += 1;
                counts
            }),
        }));
    }

    fs::write(
        cache.join("flights.json"),
        serde_json::to_vec_pretty(&flights).unwrap(),
    )
    .unwrap();
    let takeoffs = |n: u32| {
        flights
            .iter()
            .filter(|f| f["summary"]["takeoffs"] == n)
            .count()
    };
    println!(
        "{} flights, {skipped} skipped; takeoffs: 0 → {}, 1 → {}, 2+ → {}",
        flights.len(),
        takeoffs(0),
        takeoffs(1),
        flights
            .iter()
            .filter(|f| f["summary"]["takeoffs"].as_u64().is_some_and(|n| n >= 2))
            .count(),
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
