//! What a flight's metadata, totals, channels and events are in JSON: the keys in camel case, as JavaScript writes
//! them. The package and the CLI give the same.

use dronerefly_model::{ChannelKind, FlightLog, LogMeta, Summary};
use serde_json::{json, Map, Value};

/// What a log says once
pub fn meta(meta: &LogMeta) -> Value {
    let mut json = camel(serde_json::to_value(meta).unwrap_or_default());
    if let Value::Object(fields) = &mut json {
        fields.remove("source");
        fields.remove("reported");
        let source = &meta.source;
        fields.insert("id".into(), source.sha256.clone().into());
        fields.insert("format".into(), source.format.clone().into());
        fields.insert("formatName".into(), source.format_name.clone().into());
        fields.insert("importer".into(), source.importer.clone().into());
        if source.rounded {
            fields.insert("rounded".into(), true.into());
        }
    }
    json
}

/// The totals of a flight: the dates are still text
pub fn summary(summary: &Summary) -> Value {
    camel(serde_json::to_value(summary).unwrap_or_default())
}

/// The channels of a flight, as a program lists them
pub fn channels(flight: &FlightLog) -> Value {
    let channels = flight.channels().map(|channel| {
        let info = channel.info();
        let kind = match info.kind {
            ChannelKind::Sampled => "number",
            ChannelKind::State => "state",
            ChannelKind::Records => "records",
        };
        json!({
            "id": channel.id(),
            "label": channel.label(),
            "description": channel.description(),
            "kind": kind,
            "unit": (!info.unit.is_empty()).then_some(info.unit),
            "precision": info.precision,
            "computed": flight.is_computed(channel),
            "stream": flight.stream(channel).map(|stream| stream.name.as_str()),
        })
    });
    channels.collect()
}

/// The events of a flight, their values written in their message
pub fn events(flight: &FlightLog) -> Value {
    let events = flight.events().iter().map(|event| {
        let message = event.text(|quantity, value| {
            let unit = quantity.unit();
            match unit {
                "" | "°" | "%" => format!("{value:.0}{unit}"),
                _ => format!("{value:.0} {unit}"),
            }
        });
        json!({
            "t": event.t,
            "kind": event.kind,
            "severity": event.severity,
            "message": message,
            "count": event.count,
        })
    });
    events.collect()
}

/// The keys in camel case
fn camel(json: Value) -> Value {
    match json {
        Value::Object(fields) => {
            let fields = fields.into_iter();
            Value::Object(
                fields
                    .map(|(k, v)| (camel_key(&k), camel(v)))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(values) => values.into_iter().map(camel).collect(),
        other => other,
    }
}

fn camel_key(key: &str) -> String {
    let mut words = key.split('_');
    let mut camel = words.next().unwrap_or_default().to_owned();
    for word in words {
        let (first, rest) = word.split_at(word.len().min(1));
        camel.push_str(&first.to_ascii_uppercase());
        camel.push_str(rest);
    }
    camel
}

#[cfg(test)]
mod tests {
    use crate::Log;

    use super::*;

    #[test]
    fn the_keys_are_in_camel_case() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");
        let bytes = std::fs::read(format!("{folder}/v11_spark.txt")).unwrap();
        let flight = Log::new("spark.txt", bytes).unwrap().import(None).unwrap();
        let meta = meta(&flight.meta);
        assert_eq!(meta["aircraft"]["model"], "Spark");
        assert_eq!(meta["id"].as_str().map(str::len), Some(64));
        assert!(meta["batteries"][0].get("cellCount").is_some());
        assert!(meta.get("source").is_none() && meta.get("utcOffset").is_some());
        let summary = summary(&flight.summary);
        assert!(summary["takeoffPosition"][0].is_number());
        assert!(summary["maxHorizontalSpeed"].is_number());
    }

    #[test]
    fn the_channels_and_the_events_are_listed() {
        let flight = crate::tests::spark();
        let channels = super::channels(&flight);
        let channels = channels.as_array().unwrap();
        let of = |id: &str| channels.iter().find(|channel| channel["id"] == id).unwrap();
        assert_eq!(of("height_above_takeoff")["unit"], "m");
        assert_eq!(of("flight_mode")["kind"], "state");
        assert!(of("flight_mode")["unit"].is_null());
        let events = super::events(&flight);
        let events = events.as_array().unwrap();
        assert!(events.iter().any(|event| event["kind"] == "takeoff"));
        let mut messages = events.iter().filter_map(|event| event["message"].as_str());
        assert!(messages.all(|message| !message.contains("{}")));
    }
}
