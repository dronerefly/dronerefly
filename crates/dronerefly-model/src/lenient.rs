//! Reads what someone else wrote, or a later version: what can't be read is left out, and the
//! rest is kept.

use serde::de::DeserializeOwned;
use serde_json::Value;
use serde_path_to_error::Segment;

/// Parts left out at most, for a value made to take long
const MAX_LEFT_OUT: usize = 100;
/// The integers a number holds exactly
const EXACT: f64 = 9_007_199_254_740_992.0;

/// Reads a value of JSON, without its parts that don't read as those of a `T`: a choice of a
/// later version, a number too large, a field without what it needs. A null is a field left out,
/// and a whole number written `10.0` is `10`. None when nothing of it can be read.
pub fn read<T: DeserializeOwned>(mut json: Value) -> Option<T> {
    // As we write it, the most often
    if let Ok(read) = T::deserialize(&json) {
        return Some(read);
    }
    tidy(&mut json);
    for _ in 0..MAX_LEFT_OUT {
        let error = match serde_path_to_error::deserialize(&json) {
            Ok(read) => return Some(read),
            Err(error) => error,
        };
        let path: Vec<&Segment> = error.path().iter().collect();
        if !leave_out(&mut json, &path) {
            return None;
        }
    }
    None
}

/// Without the nulls of its objects, and its whole numbers as integers
fn tidy(json: &mut Value) {
    match json {
        Value::Object(fields) => {
            fields.retain(|_, value| !value.is_null());
            fields.values_mut().for_each(tidy);
        }
        Value::Array(values) => values.iter_mut().for_each(tidy),
        Value::Number(number) if number.is_f64() => {
            let whole = number.as_f64().filter(|v| v.fract() == 0.0);
            if let Some(whole) = whole.filter(|v| v.abs() <= EXACT) {
                *json = Value::from(whole as i64);
            }
        }
        _ => {}
    }
}

/// Takes out what is at a path, or what holds it when the path leads to nothing. Whether
/// something was.
fn leave_out(json: &mut Value, path: &[&Segment]) -> bool {
    let Some((last, parents)) = path.split_last() else {
        return false;
    };
    let parent = parents
        .iter()
        .try_fold(&mut *json, |value, segment| match segment {
            Segment::Map { key } => value.get_mut(key.as_str()),
            Segment::Seq { index } => value.get_mut(*index),
            _ => None,
        });
    let out = match (parent, last) {
        (Some(Value::Object(fields)), Segment::Map { key }) => fields.remove(key).is_some(),
        (Some(Value::Array(values)), Segment::Seq { index }) if *index < values.len() => {
            values.remove(*index);
            true
        }
        _ => false,
    };
    out || leave_out(json, parents)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{Airframe, Event, EventOrigin, FilterKind, LogMeta, Severity, Summary};

    #[test]
    fn what_a_later_version_adds_is_left_out_and_the_rest_kept() {
        let filter = |kind: &str, shape: &str| json!({ "input": "gyro", "kind": kind, "shape": shape, "hz": 100 });
        let meta: LogMeta = read(json!({
            "aircraft": { "model": "Falcon 2", "airframe": "blimp" },
            "cameras": null,
            "batteries": [{ "pack": 1, "cell_count": 300, "cycle_count": 10.0 }],
            "utc_offset": -21600.0,
            "tuning": { "filters": [
                filter("comb", "pt1"),
                filter("notch", "pt9"),
                filter("lowpass", "pt1"),
            ] },
        }))
        .unwrap();
        assert_eq!(meta.aircraft.model.as_deref(), Some("Falcon 2"));
        assert_eq!(meta.aircraft.airframe, None);
        assert_eq!(meta.utc_offset, Some(-21_600));
        let battery = &meta.batteries[0];
        assert_eq!((battery.cell_count, battery.cycle_count), (None, Some(10)));
        let filters = meta.tuning.unwrap().filters;
        let kinds: Vec<FilterKind> = filters.iter().map(|filter| filter.kind).collect();
        assert_eq!(kinds, [FilterKind::Notch, FilterKind::Lowpass]);
        assert_eq!(filters[0].shape, None);
    }

    #[test]
    fn a_shape_of_this_version_is_read() {
        let meta: LogMeta = read(json!({ "aircraft": { "airframe": "vtol" } })).unwrap();
        assert_eq!(meta.aircraft.airframe, Some(Airframe::Vtol));
    }

    #[test]
    fn a_total_that_is_null_is_none() {
        let summary: Summary = read(json!({ "photos": null, "duration": 12.5 })).unwrap();
        assert_eq!((summary.photos, summary.duration), (0, 12.5));
        // A pair cut short isn't half of it
        let summary: Summary = read(json!({ "home_position": [45.0, null], "videos": 2 })).unwrap();
        assert_eq!((summary.home_position, summary.videos), (None, 2));
    }

    #[test]
    fn an_event_keeps_what_it_says() {
        let event: Event = read(json!({
            "t": 1.5, "kind": "message", "severity": "emergency", "origin": "merged",
            "message": "Strong wind", "count": 2.0,
        }))
        .unwrap();
        assert_eq!(event.severity, Severity::Info);
        assert_eq!(event.origin, EventOrigin::Recorded);
        assert_eq!(
            (event.message.as_deref(), event.count),
            (Some("Strong wind"), 2)
        );
        // Not without its time
        assert_eq!(read::<Event>(json!({ "kind": "message" })), None);
    }

    #[test]
    fn what_isnt_an_object_is_nothing() {
        assert_eq!(read::<LogMeta>(json!("text")), None);
        assert_eq!(read::<LogMeta>(json!(vec![1; 1000])), None);
    }
}
