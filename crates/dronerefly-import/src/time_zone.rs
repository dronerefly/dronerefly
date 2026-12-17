//! The local time of a flight, which few logs tell: found from where it took off and when, with a
//! map of the time zones and their rules, daylight saving time included. Nothing is asked to any
//! server.
//!
//! The map is data of about 3.5 MB: in the program with the `time-zones-bundled` feature, else
//! given by the caller, as a page that downloads it once.

use std::borrow::Cow;

use chrono::{DateTime, Utc};
use dronerefly_model::FlightLog;
use jiff::tz::TimeZoneDatabase;
use jiff::Timestamp;
use tzf_rs::EmbeddedFinder;

/// The map of the time zones, and their rules
pub struct TimeZones {
    map: EmbeddedFinder,
    rules: TimeZoneDatabase,
}

impl std::fmt::Debug for TimeZones {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("TimeZones")
            .field(&self.map.data_version())
            .finish()
    }
}

impl TimeZones {
    /// Reads the map from the bytes of its file (`.tzb`), as `cargo xtask time-zones` writes it
    pub fn from_bytes(bytes: impl Into<Cow<'static, [u8]>>) -> Result<Self, String> {
        Ok(TimeZones {
            map: EmbeddedFinder::from_tzb(bytes).map_err(|error| error.to_string())?,
            // The same rules on every system, rather than its own
            rules: TimeZoneDatabase::bundled(),
        })
    }

    /// The map in the program, read once
    #[cfg(feature = "time-zones-bundled")]
    pub fn bundled() -> &'static TimeZones {
        static BUNDLED: std::sync::OnceLock<TimeZones> = std::sync::OnceLock::new();
        BUNDLED.get_or_init(|| {
            TimeZones::from_bytes(tzf_dist::load_lite_tzb()).expect("the map is checked by a test")
        })
    }

    /// Seconds the local time is ahead of UTC at a position and a date
    pub fn utc_offset(&self, latitude: f64, longitude: f64, at: DateTime<Utc>) -> Option<i32> {
        let zone = self.map.get_tz_name(longitude, latitude);
        let zone = self.rules.get(zone).ok()?;
        let at = Timestamp::from_second(at.timestamp()).ok()?;
        Some(zone.to_offset(at).seconds())
    }
}

/// Where and when to find the local time of a flight: none when its log tells it, or when it has
/// no position or no date
fn unknown(flight: &FlightLog) -> Option<(f64, f64, DateTime<Utc>)> {
    if flight.meta.utc_offset.is_some() {
        return None;
    }
    let [latitude, longitude] = flight.summary.takeoff_position?;
    Some((latitude, longitude, flight.summary.start?))
}

/// Whether [`find_local_time`] would look for the local time of this flight
pub fn needs_local_time(flight: &FlightLog) -> bool {
    unknown(flight).is_some()
}

/// Finds the local time of a flight whose log doesn't tell it
pub fn find_local_time(flight: &mut FlightLog, zones: &TimeZones) {
    if let Some((latitude, longitude, at)) = unknown(flight) {
        flight.meta.utc_offset = zones.utc_offset(latitude, longitude, at);
    }
}

#[cfg(all(test, feature = "time-zones-bundled"))]
mod tests {
    use super::*;

    #[test]
    fn the_local_time_follows_the_place_and_the_season() {
        let zones = TimeZones::bundled();
        let hours = |lat, lon, at: &str| {
            let offset = zones.utc_offset(lat, lon, at.parse().unwrap());
            offset.map(|seconds| f64::from(seconds) / 3600.0)
        };
        // Paris, in summer and in winter
        assert_eq!(hours(48.8566, 2.3522, "2026-06-26T15:00:00Z"), Some(2.0));
        assert_eq!(hours(48.8566, 2.3522, "2026-12-17T15:00:00Z"), Some(1.0));
        // Phoenix keeps its time all year, the Navajo Nation beside it doesn't
        assert_eq!(hours(33.4484, -112.074, "2026-07-01T12:00:00Z"), Some(-7.0));
        assert_eq!(hours(36.1539, -109.552, "2026-07-01T12:00:00Z"), Some(-6.0));
        // Kathmandu, 5 hours and 45 minutes ahead
        assert_eq!(hours(27.7172, 85.324, "2026-07-01T12:00:00Z"), Some(5.75));
        // London in winter: known, and the same as UTC
        assert_eq!(hours(51.5074, -0.1278, "2026-01-01T12:00:00Z"), Some(0.0));
        // Off the map
        assert_eq!(hours(f64::NAN, f64::NAN, "2026-01-01T12:00:00Z"), None);
    }

    #[test]
    fn what_is_no_map_is_an_error() {
        assert!(TimeZones::from_bytes(&b"<!DOCTYPE html>"[..]).is_err());
    }
}
