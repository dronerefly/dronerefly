//! The catalog row of a flight, computed from the model.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::build::Streams;
use crate::phases::Airborne;
use crate::{BatteryChannel, BatteryId, Channel, EventKind, FlightLog, Phase, Series, Severity};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Summary {
    pub start: Option<DateTime<Utc>>,
    pub end: Option<DateTime<Utc>>,
    /// Seconds from the first to the last record
    pub duration: f64,
    /// Seconds in the air, none when the log can't tell
    pub air_time: Option<f64>,
    pub takeoffs: Option<u32>,
    /// Latitude and longitude of the first position in the air, or else the first position
    pub takeoff_position: Option<[f64; 2]>,
    /// Latitude and longitude of the first home point
    pub home_position: Option<[f64; 2]>,
    /// Latitude and longitude of the last home point, when it moved during the flight
    pub last_home_position: Option<[f64; 2]>,
    /// Meters, the lowest and highest return home heights set during the flight
    pub return_home_height: Option<[f64; 2]>,
    /// Meters, the lowest and highest height limits set during the flight
    pub height_limit: Option<[f64; 2]>,
    /// The fewest and most satellites seen, once some were
    pub satellites: Option<[f64; 2]>,
    pub area: Option<Area>,
    /// Meters
    pub max_distance_to_home: Option<f64>,
    /// Meters, horizontal, from where it took off, in the logs that don't tell the distance to home
    pub max_distance_to_takeoff: Option<f64>,
    /// Meters, horizontal, from the pilot's device
    pub max_distance_to_pilot: Option<f64>,
    /// Meters
    pub distance_traveled: Option<f64>,
    /// Meters above takeoff
    pub max_height: Option<f64>,
    /// Meters per second
    pub max_horizontal_speed: Option<f64>,
    /// Meters per second
    pub max_ascent_speed: Option<f64>,
    /// Meters per second, positive
    pub max_descent_speed: Option<f64>,
    /// Percentage points of charge used
    pub charge_used: Option<f64>,
    /// Volts
    pub lowest_cell_voltage: Option<f64>,
    /// The photos found in the log, or the app's own count when it is higher: some aircraft don't
    /// log each photo
    pub photos: u32,
    pub videos: u32,
    /// Events of warning severity or higher
    pub warnings: u32,
}

/// Bounding box of the positions, in degrees
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

/// The times of the positions, and their latitude and longitude
pub(crate) fn positions(streams: &Streams) -> Vec<(f64, [f64; 2])> {
    let Some(s) = streams.stream_of(Channel::Latitude) else {
        return Vec::new();
    };
    let (Some(lat), Some(lon)) = (
        streams.on(s, Channel::Latitude),
        streams.on(s, Channel::Longitude),
    ) else {
        return Vec::new();
    };
    let t = &streams.timeline(s).t;
    (0..t.len())
        .map(|i| (t[i], [lat.get(i), lon.get(i)]))
        .filter(|(_, [lat, lon])| !lat.is_nan() && !lon.is_nan())
        .collect()
}

/// The first position in the air, or else the first one
pub(crate) fn takeoff_position(
    positions: &[(f64, [f64; 2])],
    airborne: Option<&[Airborne]>,
) -> Option<[f64; 2]> {
    let first = airborne.and_then(|segments| segments.first());
    first
        .and_then(|segment| positions.iter().find(|(t, _)| *t >= segment.span.start))
        .or(positions.first())
        .map(|(_, position)| *position)
}

pub(crate) fn summary(log: &FlightLog, airborne: Option<&[Airborne]>) -> Summary {
    let series = |channel| log.series(channel);
    let max = |channel| series(channel).and_then(|s| fold(s, f64::max));
    let min = |channel| series(channel).and_then(|s| fold(s, f64::min));

    let positions = positions(&log.streams);
    let takeoff_position = takeoff_position(&positions, airborne);
    let area = positions
        .iter()
        .fold(None, |area: Option<Area>, (_, [lat, lon])| {
            Some(match area {
                None => Area {
                    south: *lat,
                    west: *lon,
                    north: *lat,
                    east: *lon,
                },
                Some(a) => Area {
                    south: a.south.min(*lat),
                    west: a.west.min(*lon),
                    north: a.north.max(*lat),
                    east: a.east.max(*lon),
                },
            })
        });

    let homes: Vec<[f64; 2]> = match (
        series(Channel::HomeLatitude),
        series(Channel::HomeLongitude),
    ) {
        (Some(lat), Some(lon)) => (0..lat.len().min(lon.len()))
            .map(|i| [lat.get(i), lon.get(i)])
            .filter(|[lat, lon]| !lat.is_nan() && !lon.is_nan())
            .collect(),
        _ => Vec::new(),
    };
    let home_position = homes.first().copied();
    let last_home_position = homes
        .last()
        .copied()
        .filter(|last| home_position.is_some_and(|first| meters_apart(first, *last) > HOME_MOVED));
    let range = |channel, keep: fn(f64) -> bool| {
        let values = series(channel)?;
        let mut kept = values.iter().filter(|v| !v.is_nan() && keep(*v));
        let first = kept.next()?;
        Some(kept.fold([first, first], |[low, high], v| [low.min(v), high.max(v)]))
    };

    let air_time = airborne.map(|_| {
        let phases = log.states(Channel::Phase);
        phases
            .into_iter()
            .flat_map(|phases| phases.runs(log.end()))
            .filter(|(_, _, value)| Phase::of(value) != Phase::Ground)
            .map(|(start, end, _)| end - start)
            // `sum` of no f64 is -0.0
            .fold(0.0, |total, time| total + time)
    });

    let charge = series(Channel::Battery(
        BatteryId::Total,
        BatteryChannel::ChargeLevel,
    ));
    let charge_used = charge.and_then(|charge| {
        let mut values = charge.iter().filter(|v| !v.is_nan());
        let first = values.next()?;
        Some(first - values.last().unwrap_or(first))
    });
    let lowest_cell_voltage = log
        .channels()
        .filter(|channel| matches!(channel, Channel::Battery(_, BatteryChannel::CellVoltage(_))))
        .filter_map(|channel| fold(log.series(channel)?, f64::min))
        .reduce(f64::min);

    let count = |kind| log.events().iter().filter(|e| e.kind == kind).count() as u32;

    Summary {
        start: log.date_time(0.0),
        end: log.date_time(log.end()),
        duration: log.end(),
        air_time,
        takeoffs: airborne.map(|segments| segments.len() as u32),
        takeoff_position,
        home_position,
        last_home_position,
        return_home_height: range(Channel::ReturnHomeHeight, |_| true),
        height_limit: range(Channel::HeightLimit, |_| true),
        satellites: range(Channel::Satellites, |v| v > 0.0),
        area,
        max_distance_to_home: max(Channel::DistanceToHome),
        max_distance_to_takeoff: max(Channel::Derived(crate::Derived::DistanceToTakeoff)),
        max_distance_to_pilot: max(Channel::Derived(crate::Derived::DistanceToPilot)),
        distance_traveled: series(Channel::DistanceTraveled).and_then(last_value),
        max_height: max(Channel::HeightAboveTakeoff),
        max_horizontal_speed: max(Channel::HorizontalSpeed),
        max_ascent_speed: max(Channel::VerticalSpeed).filter(|v| *v > 0.0),
        max_descent_speed: min(Channel::VerticalSpeed).filter(|v| *v < 0.0).map(|v| -v),
        charge_used,
        lowest_cell_voltage,
        photos: log
            .events()
            .iter()
            .filter(|e| e.kind == EventKind::Photo)
            .map(|e| e.count)
            .sum::<u32>()
            .max(
                log.meta
                    .reported
                    .as_ref()
                    .and_then(|r| r.photos)
                    .unwrap_or(0),
            ),
        videos: count(EventKind::VideoStart),
        warnings: log
            .events()
            .iter()
            .filter(|e| e.severity >= Severity::Warning)
            .count() as u32,
    }
}

/// Meters a home point moves before the summary tells it moved: more than its noise
const HOME_MOVED: f64 = 10.0;

/// Meters between two latitudes and longitudes close to each other
pub(crate) fn meters_apart([lat1, lon1]: [f64; 2], [lat2, lon2]: [f64; 2]) -> f64 {
    const EARTH_RADIUS: f64 = 6_371_000.0;
    let x = (lon2 - lon1).to_radians() * ((lat1 + lat2) / 2.0).to_radians().cos();
    let y = (lat2 - lat1).to_radians();
    x.hypot(y) * EARTH_RADIUS
}

/// Folds the values that aren't missing
fn fold(series: &Series, f: fn(f64, f64) -> f64) -> Option<f64> {
    series.iter().filter(|v| !v.is_nan()).reduce(f)
}

fn last_value(series: &Series) -> Option<f64> {
    (0..series.len())
        .rev()
        .map(|i| series.get(i))
        .find(|v| !v.is_nan())
}
