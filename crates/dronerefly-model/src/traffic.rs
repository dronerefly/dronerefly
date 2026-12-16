//! The aircraft around the drone, as it received them, by ADS-B for example: a report every
//! second or so, each with all the aircraft received then. Like a channel with several records at
//! a time, beside the channels, which have one: each aircraft is followed by its identifier. Kept
//! as reported: where an aircraft is between two reports is for whoever draws it to work out.

use serde::{Deserialize, Serialize};

use crate::Severity;

/// The records of a channel received at a time
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report<R> {
    /// Seconds since the first frame
    pub t: f64,
    pub records: Vec<R>,
}

/// The aircraft received at a time
pub type TrafficReport = Report<Traffic>;

/// An aircraft of a report
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Traffic {
    /// What tells it from the others: the same aircraft from report to report has the same, with
    /// the same `id_type`. In lower case for an ICAO or a FLARM address.
    pub id: String,
    pub id_type: TrafficId,
    /// How it was received, when the log tells
    #[serde(default)]
    pub source: Option<TrafficSource>,
    /// Degrees
    pub latitude: f64,
    /// Degrees
    pub longitude: f64,
    /// Meters above the drone, negative under it
    #[serde(default)]
    pub height_above_drone: Option<f64>,
    /// Meters above sea level
    #[serde(default)]
    pub altitude_msl: Option<f64>,
    /// Degrees clockwise from north
    #[serde(default)]
    pub heading: Option<f64>,
    /// Meters per second over the ground
    #[serde(default)]
    pub horizontal_speed: Option<f64>,
    /// Meters from the drone, horizontally
    #[serde(default)]
    pub distance: Option<f64>,
    /// The risk of a collision, as the drone judges it
    #[serde(default)]
    pub severity: Option<Severity>,
}

/// What the identifier of an aircraft is
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrafficId {
    /// Its ICAO address, 6 hexadecimal digits
    Icao,
    /// The address of its FLARM device, 6 hexadecimal digits
    Flarm,
    /// Its serial number, as drones broadcast it
    Serial,
    /// Any other, good within this flight only, or one of a later version
    #[serde(other)]
    Other,
}

/// How an aircraft was received
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrafficSource {
    #[serde(rename = "adsb")]
    AdsB,
    Flarm,
    RemoteId,
    /// Any other, or one of a later version
    #[serde(other)]
    Other,
}

/// How long a report still tells the aircraft around, in seconds: the reports come every second
/// or so, and an aircraft no longer received is left out of the next one
pub const TRAFFIC_HOLD: f64 = 5.0;

/// The last report at or before `t`, while it holds
pub(crate) fn report_at(reports: &[TrafficReport], t: f64) -> Option<&TrafficReport> {
    let index = reports.partition_point(|r| r.t <= t).checked_sub(1)?;
    let report = &reports[index];
    (t - report.t <= TRAFFIC_HOLD).then_some(report)
}

/// The count of aircraft at each time, from the last report while it holds; none without any
pub(crate) fn counts(reports: &[TrafficReport], t: &[f64]) -> Option<Vec<f32>> {
    if reports.is_empty() {
        return None;
    }
    Some(
        t.iter()
            .map(|&t| report_at(reports, t).map_or(0.0, |r| r.records.len() as f32))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(t: f64, count: usize) -> TrafficReport {
        let traffic = Traffic {
            id: "abc123".into(),
            id_type: TrafficId::Icao,
            source: None,
            latitude: 0.0,
            longitude: 0.0,
            height_above_drone: None,
            altitude_msl: None,
            heading: None,
            horizontal_speed: None,
            distance: None,
            severity: None,
        };
        TrafficReport {
            t,
            records: vec![traffic; count],
        }
    }

    #[test]
    fn a_position_and_an_identifier_are_enough() {
        let json = r#"{"id":"x","id_type":"balloon","source":"radar","latitude":1,"longitude":2}"#;
        let traffic: Traffic = serde_json::from_str(json).unwrap();
        assert_eq!(traffic.id_type, TrafficId::Other);
        assert_eq!(traffic.source, Some(TrafficSource::Other));
        assert_eq!((traffic.heading, traffic.severity), (None, None));
    }

    #[test]
    fn a_report_holds_a_few_seconds() {
        let reports = [report(1.0, 2), report(2.0, 3)];
        assert!(report_at(&reports, 0.5).is_none());
        assert_eq!(report_at(&reports, 1.5).unwrap().t, 1.0);
        assert_eq!(report_at(&reports, 6.9).unwrap().t, 2.0);
        assert!(report_at(&reports, 7.1).is_none());
        assert_eq!(
            counts(&reports, &[0.0, 1.0, 2.5, 8.0]),
            Some(vec![0.0, 2.0, 3.0, 0.0])
        );
        assert_eq!(counts(&[], &[0.0]), None);
    }
}
