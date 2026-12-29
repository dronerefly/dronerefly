//! The aircraft around the drone, as it received them: where each is at a time. The reports come
//! every second or two, but often repeat an aircraft's last position for several of them, and
//! leave out some aircraft of some reports: an aircraft glides from one position it was reported
//! at to the next different one, across the reports that left it out, however long; after its
//! last, it goes on along its heading at its speed, then is gone a few seconds after.

use std::collections::HashMap;

use dronerefly_model::{
    Channel, Flight, Severity, Traffic, TrafficId, TrafficReport, TrafficSource, TRAFFIC_HOLD,
};

/// Meters per degree of latitude
pub const METERS_PER_DEGREE: f64 = 111_320.0;
/// The farthest zoom the aircraft around are drawn at, in tiles of 512 points: a view of 1000
/// points some 240 km across at 40° of latitude, the aircraft reported tens of kilometers from
/// the drone still apart in it
pub const FARTHEST: f64 = 8.0;

/// An aircraft at a time, as drawn
#[derive(Debug, Clone, PartialEq)]
pub struct Plane {
    pub id: String,
    pub id_type: TrafficId,
    pub source: Option<TrafficSource>,
    pub latitude: f64,
    pub longitude: f64,
    /// Meters above the takeoff, as the log measures heights: the drone's when it isn't known
    pub height: f64,
    /// Meters above the drone at that time
    pub relative_altitude: Option<f64>,
    pub altitude: Option<f64>,
    pub heading: Option<f64>,
    pub speed: Option<f64>,
    pub distance: Option<f64>,
    pub severity: Option<Severity>,
}

/// What the drone's log tells at a time, to place the aircraft from it
struct Drone<'a> {
    /// Meters above the takeoff
    height: &'a dyn Fn(f64) -> f64,
    /// Meters above sea level
    altitude: &'a dyn Fn(f64) -> Option<f64>,
}

impl Drone<'_> {
    /// The height of an aircraft above the takeoff: from its height above the drone, else from
    /// both altitudes
    fn height_of(&self, t: f64, aircraft: &Traffic) -> Option<f64> {
        let above = aircraft
            .height_above_drone
            .or_else(|| Some(aircraft.altitude_msl? - (self.altitude)(t)?))?;
        Some((self.height)(t) + above)
    }
}

/// The aircraft at `t`: each between its report before and its report after, however far apart,
/// or carried on from its last one for a few seconds
pub fn planes(flight: &Flight, t: f64) -> Vec<Plane> {
    let value = |channel, t| {
        flight
            .value_guessed_at(channel, t)
            .filter(|value| value.is_finite())
    };
    let drone = Drone {
        height: &|t| value(Channel::HeightAboveTakeoff, t).unwrap_or(0.0),
        altitude: &|t| value(Channel::AltitudeMsl, t),
    };
    let mut planes = at(flight.traffic(), t, &drone);
    let position = value(Channel::Latitude, t).zip(value(Channel::Longitude, t));
    for plane in &mut planes {
        plane.distance = plane.distance.or_else(|| {
            let (north, east) = apart(position?, (plane.latitude, plane.longitude));
            Some(north.hypot(east))
        });
    }
    planes
}

/// Meters from a position to another, to the north and to the east
fn apart((lat1, lon1): (f64, f64), (lat2, lon2): (f64, f64)) -> (f64, f64) {
    let middle = ((lat1 + lat2) / 2.0).to_radians();
    (
        (lat2 - lat1) * METERS_PER_DEGREE,
        (lon2 - lon1) * METERS_PER_DEGREE * middle.cos(),
    )
}

/// As [`planes`], from what the drone's log tells
fn at(reports: &[TrafficReport], t: f64, drone: &Drone) -> Vec<Plane> {
    // Each aircraft's reports over the flight, in the order they were first received
    let mut tracks: Vec<Vec<(f64, &Traffic)>> = Vec::new();
    let mut index: HashMap<(TrafficId, &str), usize> = HashMap::new();
    for report in reports {
        for aircraft in &report.records {
            let key = (aircraft.id_type, aircraft.id.as_str());
            let track = *index.entry(key).or_insert_with(|| {
                tracks.push(Vec::new());
                tracks.len() - 1
            });
            tracks[track].push((report.t, aircraft));
        }
    }
    tracks
        .iter()
        .filter_map(|track| follow(track, t, drone))
        .collect()
}

/// An aircraft at `t` from its reports: between the positions it was reported at, each where it
/// first was, across the reports that left it out; else on from the last one, while it holds
fn follow(track: &[(f64, &Traffic)], t: f64, drone: &Drone) -> Option<Plane> {
    let index = track.partition_point(|(rt, _)| *rt <= t).checked_sub(1)?;
    // No longer received: gone once its last report no longer holds
    if index + 1 == track.len() && t - track[index].0 > TRAFFIC_HOLD {
        return None;
    }
    // Where its position changed: a repeated one is its last known, not where it is
    let moved = |i: usize| {
        i == 0
            || track[i].1.latitude != track[i - 1].1.latitude
            || track[i].1.longitude != track[i - 1].1.longitude
    };
    let keys: Vec<(f64, &Traffic)> = (0..track.len())
        .filter(|&i| moved(i))
        .map(|i| track[i])
        .collect();
    let key = keys.partition_point(|(kt, _)| *kt <= t).checked_sub(1)?;
    Some(match keys.get(key + 1) {
        Some(&next) => between(keys[key], next, t, drone),
        None => onward(keys[key], t, drone),
    })
}

/// An aircraft between two of its reports
fn between((t0, a): (f64, &Traffic), (t1, b): (f64, &Traffic), t: f64, drone: &Drone) -> Plane {
    let f = ((t - t0) / (t1 - t0).max(f64::EPSILON)).clamp(0.0, 1.0);
    let lerp = |x: f64, y: f64| x + (y - x) * f;
    let both = |x: Option<f64>, y: Option<f64>| x.zip(y).map(|(x, y)| lerp(x, y));
    let heading = match (a.heading, b.heading) {
        // The short way round
        (Some(from), Some(to)) => {
            let turn = (to - from + 540.0).rem_euclid(360.0) - 180.0;
            Some((from + turn * f).rem_euclid(360.0))
        }
        // Not told: toward its next position
        _ => {
            let (north, east) = apart((a.latitude, a.longitude), (b.latitude, b.longitude));
            Some(east.atan2(north).to_degrees().rem_euclid(360.0))
        }
    };
    let height = both(drone.height_of(t0, a), drone.height_of(t1, b));
    let here = (drone.height)(t);
    Plane {
        id: a.id.clone(),
        id_type: a.id_type,
        source: a.source,
        latitude: lerp(a.latitude, b.latitude),
        longitude: lerp(a.longitude, b.longitude),
        height: height.unwrap_or(here),
        relative_altitude: height.map(|height| height - here),
        altitude: both(a.altitude_msl, b.altitude_msl),
        heading,
        speed: both(a.horizontal_speed, b.horizontal_speed).or(a.horizontal_speed),
        distance: both(a.distance, b.distance),
        severity: if f < 0.5 { a.severity } else { b.severity },
    }
}

/// An aircraft after its last report: on along its heading at its speed, where known
fn onward((t0, a): (f64, &Traffic), t: f64, drone: &Drone) -> Plane {
    // Where it stays when its heading or its speed isn't known
    let (heading, speed) = a.heading.zip(a.horizontal_speed).unwrap_or_default();
    let meters = speed * (t - t0).max(0.0);
    let heading = heading.to_radians();
    let north = meters * heading.cos();
    let east = meters * heading.sin();
    let latitude = a.latitude + north / METERS_PER_DEGREE;
    let longitude =
        a.longitude + east / (METERS_PER_DEGREE * a.latitude.to_radians().cos().max(0.01));
    let height = drone.height_of(t0, a);
    let here = (drone.height)(t);
    Plane {
        id: a.id.clone(),
        id_type: a.id_type,
        source: a.source,
        latitude,
        longitude,
        height: height.unwrap_or(here),
        relative_altitude: height.map(|height| height - here),
        altitude: a.altitude_msl,
        heading: a.heading,
        speed: a.horizontal_speed,
        distance: a.distance,
        severity: a.severity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The aircraft at `t`, from a drone at a height
    fn seen(reports: &[TrafficReport], t: f64, height: &dyn Fn(f64) -> f64) -> Vec<Plane> {
        let altitude = |t| Some(500.0 + height(t));
        at(
            reports,
            t,
            &Drone {
                height,
                altitude: &altitude,
            },
        )
    }

    fn traffic(id: &str, latitude: f64, heading: f64, speed: Option<f64>) -> Traffic {
        Traffic {
            id: id.into(),
            id_type: TrafficId::Icao,
            source: None,
            latitude,
            longitude: 0.0,
            height_above_drone: Some(100.0),
            altitude_msl: None,
            heading: Some(heading),
            horizontal_speed: speed,
            distance: Some(1000.0),
            severity: None,
        }
    }

    fn report(t: f64, records: Vec<Traffic>) -> TrafficReport {
        TrafficReport { t, records }
    }

    #[test]
    fn an_aircraft_glides_between_its_reports_the_short_way_round() {
        let reports = [
            report(0.0, vec![traffic("a", 0.0, 350.0, None)]),
            report(1.0, vec![traffic("a", 0.001, 10.0, None)]),
        ];
        let planes = seen(&reports, 0.5, &|t| t * 10.0);
        assert_eq!(planes.len(), 1);
        let plane = &planes[0];
        assert!((plane.latitude - 0.0005).abs() < 1e-9);
        let heading = plane.heading.unwrap();
        assert!(heading < 1e-9 || (heading - 360.0).abs() < 1e-9);
        // Its height above the takeoff from the drone's at each report
        assert!((plane.height - 105.0).abs() < 1e-9);
        assert!((plane.relative_altitude.unwrap() - 100.0).abs() < 1e-9);
    }

    #[test]
    fn what_a_report_leaves_out_is_worked_out_or_left_out() {
        let bare = |longitude| Traffic {
            longitude,
            height_above_drone: None,
            heading: None,
            distance: None,
            ..traffic("a", 0.0, 0.0, None)
        };
        let reports = [report(0.0, vec![bare(0.0)]), report(1.0, vec![bare(0.001)])];
        // Toward its next position, the east; its height unknown, drawn at the drone's
        let plane = &seen(&reports, 0.5, &|_| 30.0)[0];
        assert!((plane.heading.unwrap() - 90.0).abs() < 1e-6);
        assert_eq!((plane.height, plane.relative_altitude), (30.0, None));
        assert_eq!(plane.distance, None);
        // After the last, nothing tells its heading
        assert_eq!(seen(&reports, 2.0, &|_| 30.0)[0].heading, None);
        // Its height from its altitude and the drone's, 530 m
        let mut high = bare(0.0);
        high.altitude_msl = Some(600.0);
        let plane = &seen(&[report(0.0, vec![high])], 0.0, &|_| 30.0)[0];
        assert_eq!((plane.height, plane.relative_altitude), (100.0, Some(70.0)));
    }

    #[test]
    fn after_its_last_report_an_aircraft_goes_on_then_is_gone() {
        let reports = [report(0.0, vec![traffic("a", 0.0, 0.0, Some(111.32))])];
        let planes = seen(&reports, 2.0, &|_| 0.0);
        assert!((planes[0].latitude - 0.002).abs() < 1e-9);
        assert!(seen(&reports, TRAFFIC_HOLD + 0.1, &|_| 0.0).is_empty());
        // Not before its first report
        let later = [report(3.0, vec![traffic("a", 0.0, 0.0, None)])];
        assert!(seen(&later, 2.0, &|_| 0.0).is_empty());
    }

    #[test]
    fn a_repeated_position_is_the_last_known_the_aircraft_glides_to_the_next() {
        let reports = [
            report(0.0, vec![traffic("a", 0.0, 0.0, None)]),
            report(1.0, vec![traffic("a", 0.0, 0.0, None)]),
            report(2.0, vec![traffic("a", 0.0, 0.0, None)]),
            report(3.0, vec![traffic("a", 0.003, 0.0, None)]),
        ];
        let planes = seen(&reports, 1.5, &|_| 0.0);
        assert!((planes[0].latitude - 0.0015).abs() < 1e-9);
    }

    #[test]
    fn an_aircraft_left_out_of_the_reports_glides_across_them() {
        // Left out of the reports from 1 to 19 s, with others in them
        let mut reports = vec![report(0.0, vec![traffic("a", 0.0, 0.0, None)])];
        for t in 1..20 {
            reports.push(report(f64::from(t), vec![traffic("b", 0.5, 0.0, None)]));
        }
        reports.push(report(20.0, vec![traffic("a", 0.02, 0.0, None)]));
        let planes = seen(&reports, 15.0, &|_| 0.0);
        let a = planes.iter().find(|p| p.id == "a").unwrap();
        assert!((a.latitude - 0.015).abs() < 1e-9);
        // However far apart
        let far = [
            report(0.0, vec![traffic("a", 0.0, 0.0, None)]),
            report(600.0, vec![traffic("a", 0.6, 0.0, None)]),
        ];
        assert!((seen(&far, 300.0, &|_| 0.0)[0].latitude - 0.3).abs() < 1e-9);
    }
}
