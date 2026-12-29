//! The track of a flight as the map draws it: without the noise of the position, and colored by
//! what the user picks, along a gradient.

use std::sync::Arc;

use dronerefly_flight_map::ground;
use dronerefly_model::{BatteryChannel, BatteryId, Channel, Flight, Link, Quantity};
use dronerefly_session::Channels;
use serde::{Deserialize, Serialize};

use crate::format::{clock, number};
use crate::units::Units;

/// Seconds of the Gaussian that smooths the track: the noise of the position, a meter or so
/// back and forth, goes away, and the turns stay
const SMOOTHING: f64 = 0.6;

/// What the track is colored by
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorBy {
    #[default]
    Speed,
    /// Above the takeoff
    Height,
    /// Above the ground under the aircraft
    Agl,
    /// The distance flown since the start
    Distance,
    /// The charge left
    Battery,
    /// The strength of the link with the remote
    Signal,
    Satellites,
    /// The time since the start, from the first color to the last
    Time,
}

impl ColorBy {
    pub const ALL: [ColorBy; 8] = [
        ColorBy::Speed,
        ColorBy::Height,
        ColorBy::Agl,
        ColorBy::Distance,
        ColorBy::Battery,
        ColorBy::Signal,
        ColorBy::Satellites,
        ColorBy::Time,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ColorBy::Speed => "Speed",
            ColorBy::Height => "Height",
            ColorBy::Agl => "Above ground",
            ColorBy::Distance => "Distance",
            ColorBy::Battery => "Battery",
            ColorBy::Signal => "Signal",
            ColorBy::Satellites => "Satellites",
            ColorBy::Time => "Time",
        }
    }

    /// The channels to read, the first one the flight has
    fn channels(self) -> &'static [Channel] {
        const CHARGE: Channel = Channel::Battery(BatteryId::Total, BatteryChannel::ChargeLevel);
        match self {
            ColorBy::Speed => &[Channel::HorizontalSpeed],
            ColorBy::Height => &[Channel::HeightAboveTakeoff, Channel::AltitudeMsl],
            ColorBy::Agl => &[ground::ABOVE_GROUND],
            ColorBy::Distance => &[Channel::DistanceTraveled],
            ColorBy::Battery => &[CHARGE],
            ColorBy::Signal => &[
                Channel::Signal(Link::Uplink),
                Channel::Signal(Link::Downlink),
            ],
            ColorBy::Satellites => &[Channel::GnssSatellites],
            ColorBy::Time => &[],
        }
    }

    /// Whether its low values are the ones to see: a weak signal, a low battery, few
    /// satellites. They take the gradient's last colors, the red ones, and the high values
    /// its first.
    pub fn low_matters(self) -> bool {
        matches!(
            self,
            ColorBy::Battery | ColorBy::Signal | ColorBy::Satellites
        )
    }

    /// What colors the track of a flight that has nothing of this: the satellites for the radio
    /// link, both of what the aircraft receives, else the speed. A view's colors are its
    /// subject's, which not every log has.
    fn fallback(self) -> Option<ColorBy> {
        match self {
            ColorBy::Signal => Some(ColorBy::Satellites),
            ColorBy::Speed | ColorBy::Time => None,
            _ => Some(ColorBy::Speed),
        }
    }

    /// A value of it as the legend writes it, in the units shown: `72 m`, `4.0 km`, `86%`,
    /// `12:40`
    pub fn text(self, value: f32, units: Units) -> String {
        let value = f64::from(value);
        let of = |quantity: Quantity| {
            let shown = number(units.convert(quantity, value), 0);
            format!("{shown} {}", units.unit(quantity))
        };
        match self {
            ColorBy::Speed => of(Quantity::Speed),
            ColorBy::Height | ColorBy::Agl => of(Quantity::Length),
            ColorBy::Distance => {
                let (far, unit) = units.distance(value);
                let precision = if far == 0.0 { 0 } else { 1 };
                format!("{} {unit}", number(far, precision))
            }
            ColorBy::Battery | ColorBy::Signal => format!("{}%", number(value, 0)),
            ColorBy::Satellites => number(value, 0),
            ColorBy::Time => clock(value),
        }
    }

    /// What can color the track of a flight and its ground: the time always, the others with
    /// values in the flight
    pub fn offered(channels: &Channels) -> Vec<ColorBy> {
        ColorBy::ALL
            .into_iter()
            .filter(|by| *by == ColorBy::Time || by.channel(channels).is_some())
            .collect()
    }

    /// The channel it reads of a flight and its ground: the first with values; none for the
    /// time, or when they have none of them
    fn channel(self, channels: &Channels) -> Option<Channel> {
        self.channels()
            .iter()
            .copied()
            .find(|&c| channels.values(c).is_some_and(|s| s.has_values()))
    }
}

/// The track of a flight, ready to draw
pub struct Track {
    flight: Arc<Flight>,
    /// Its ground's channels, by where they are: none, until they come
    ground: Option<*const Flight>,
    /// What its colors are asked to show, and what they show: the next the flight has, when it
    /// has nothing of what is asked
    pub color_by: ColorBy,
    pub drawn_by: ColorBy,
    /// What the flight has to color it by
    pub offered: Vec<ColorBy>,
    /// Without the noise of the position
    pub points: Vec<TrackPoint>,
    /// The lowest and highest values, for the gradient
    pub range: Option<(f32, f32)>,
}

pub struct TrackPoint {
    pub t: f64,
    pub lat: f64,
    pub lon: f64,
    /// Meters above the takeoff, NaN when unknown
    pub height: f32,
    /// NaN when unknown
    pub value: f32,
    /// The line breaks before this point: a gap in the log or frames without position
    pub breaks: bool,
}

impl Track {
    pub fn new(flight: &Arc<Flight>, ground: Option<&Flight>, color_by: ColorBy) -> Self {
        let channels = Channels { flight, ground };
        let drawn_by = std::iter::successors(Some(color_by), |by| by.fallback())
            .find(|by| *by == ColorBy::Time || by.channel(&channels).is_some())
            .unwrap_or(color_by);
        let drawn = drawn_by
            .channel(&channels)
            .filter(|c| channels.values(*c).is_some());
        let offered = ColorBy::offered(&channels);
        // At the records of the position
        let heights = flight
            .values_on(Channel::HeightAboveTakeoff, Channel::Latitude)
            .filter(|s| s.has_values());
        let value = |t: f64| match drawn_by {
            ColorBy::Time => t as f32,
            _ => drawn
                .and_then(|channel| channels.value_at(channel, t))
                .map_or(f32::NAN, |v| v as f32),
        };
        let positions = flight.timeline(Channel::Latitude);
        let mut previous: Option<usize> = None;
        let mut points: Vec<TrackPoint> = flight
            .track()
            .into_iter()
            .map(|p| {
                let gap = |f| positions.is_some_and(|timeline| timeline.is_gap(f));
                let breaks = previous.is_none_or(|f| f + 1 != p.frame || gap(f));
                previous = Some(p.frame);
                TrackPoint {
                    t: p.t,
                    lat: p.latitude,
                    lon: p.longitude,
                    height: heights.as_ref().map_or(f32::NAN, |s| s.get(p.frame) as f32),
                    value: value(p.t),
                    breaks,
                }
            })
            .collect();
        smoothed(&mut points);
        let range = points.iter().map(|p| p.value).filter(|v| !v.is_nan()).fold(
            None,
            |range: Option<(f32, f32)>, v| {
                Some(range.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))))
            },
        );
        Track {
            flight: flight.clone(),
            ground: ground.map(std::ptr::from_ref),
            color_by,
            drawn_by,
            offered,
            points,
            range,
        }
    }

    /// What its colors show at `t`: the value of its nearest point, none when the aircraft has
    /// no position within two seconds, or no value there
    pub fn at(&self, t: f64) -> Option<f32> {
        let after = self.points.partition_point(|p| p.t < t);
        [after.checked_sub(1), Some(after)]
            .into_iter()
            .flatten()
            .filter_map(|index| self.points.get(index))
            .min_by(|a, b| (a.t - t).abs().total_cmp(&(b.t - t).abs()))
            .filter(|p| (p.t - t).abs() <= 2.0 && !p.value.is_nan())
            .map(|p| p.value)
    }

    /// Whether it is still what is to be drawn: with the ground's channels, which come later,
    /// there is more to color it by
    pub fn is_of(&self, flight: &Arc<Flight>, ground: Option<&Flight>, color_by: ColorBy) -> bool {
        Arc::ptr_eq(&self.flight, flight)
            && self.ground == ground.map(std::ptr::from_ref)
            && self.color_by == color_by
    }

    /// What tells its line and its colors from another's
    pub fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (Arc::as_ptr(&self.flight) as usize).hash(&mut hasher);
        (self.drawn_by as u8).hash(&mut hasher);
        // Its colors change with the ground's channels only when they are read
        if self.drawn_by == ColorBy::Agl {
            self.ground.hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Where the value falls on the gradient, from 0 to 1: between the lowest and the highest,
    /// or the other way where the low values are the ones to see
    pub fn level(&self, value: f32) -> Option<f32> {
        let (lo, hi) = self.range?;
        if value.is_nan() {
            return None;
        }
        let level = if hi > lo {
            (value - lo) / (hi - lo)
        } else {
            0.5
        };
        Some(if self.drawn_by.low_matters() {
            1.0 - level
        } else {
            level
        })
    }
}

/// The positions and heights fitted by a line over a Gaussian in time, run by run between the
/// breaks: in a run, the mean of the points around; at its ends, where only one side is there, the
/// line goes on as the aircraft did, where a mean would lag behind it, and the aircraft would seem
/// to slow down before the break and to rush across it
fn smoothed(points: &mut [TrackPoint]) {
    let reach = 3.0 * SMOOTHING;
    let weight = |dt: f64| (-dt * dt / (2.0 * SMOOTHING * SMOOTHING)).exp();
    let mut start = 0;
    while start < points.len() {
        let end = (start + 1..points.len())
            .find(|&i| points[i].breaks)
            .unwrap_or(points.len());
        let run = &points[start..end];
        let fitted: Vec<(f64, f64, f32)> = (0..run.len())
            .map(|i| {
                let (t, lat, lon) = (run[i].t, run[i].lat, run[i].lon);
                let from = run.partition_point(|p| p.t < t - reach);
                let near = run[from..].iter().take_while(|p| p.t <= t + reach);
                // From the point itself, for the precision of the sums
                let fit_lat = Fit::of(
                    near.clone()
                        .map(|p| (p.t - t, p.lat - lat, weight(p.t - t))),
                );
                let fit_lon = Fit::of(
                    near.clone()
                        .map(|p| (p.t - t, p.lon - lon, weight(p.t - t))),
                );
                let height = Fit::of(
                    near.filter(|p| p.height.is_finite())
                        .map(|p| (p.t - t, f64::from(p.height), weight(p.t - t))),
                );
                (
                    lat + fit_lat.map_or(0.0, |f| f.at(0.0)),
                    lon + fit_lon.map_or(0.0, |f| f.at(0.0)),
                    height.map_or(f32::NAN, |f| f.at(0.0) as f32),
                )
            })
            .collect();
        for (point, (lat, lon, height)) in points[start..end].iter_mut().zip(fitted) {
            (point.lat, point.lon, point.height) = (lat, lon, height);
        }
        start = end;
    }
}

/// A line fitted to weighted values by least squares
struct Fit {
    mean_t: f64,
    mean_v: f64,
    slope: f64,
}

impl Fit {
    /// The line through `(t, value, weight)`; flat through a single time, none without weight
    fn of(points: impl Iterator<Item = (f64, f64, f64)> + Clone) -> Option<Fit> {
        let sum: f64 = points.clone().map(|(_, _, w)| w).sum();
        if sum <= 0.0 {
            return None;
        }
        let mean_t = points.clone().map(|(t, _, w)| t * w).sum::<f64>() / sum;
        let mean_v = points.clone().map(|(_, v, w)| v * w).sum::<f64>() / sum;
        let (mut covariance, mut variance) = (0.0, 0.0);
        for (t, v, w) in points {
            covariance += w * (t - mean_t) * (v - mean_v);
            variance += w * (t - mean_t) * (t - mean_t);
        }
        let slope = if variance > 1e-12 * sum {
            covariance / variance
        } else {
            0.0
        };
        Some(Fit {
            mean_t,
            mean_v,
            slope,
        })
    }

    fn at(&self, t: f64) -> f64 {
        self.mean_v + self.slope * (t - self.mean_t)
    }
}

/// Stops of the track gradient: a rainbow from blue to red, after Google's turbo without its
/// dark ends, as flight maps color their tracks. Its many hues tell near values apart, where a
/// gradient of one or two hues leaves them alike; its greens, close to the imagery's, stand
/// out from it by the track's dark edge.
const RAMP: [[u8; 3]; 8] = [
    [0x46, 0x62, 0xd7],
    [0x36, 0xaa, 0xf9],
    [0x1a, 0xe4, 0xb6],
    [0x72, 0xfe, 0x5e],
    [0xc7, 0xef, 0x34],
    [0xfa, 0xba, 0x39],
    [0xf6, 0x6b, 0x19],
    [0xd2, 0x31, 0x05],
];

/// The color of a level of the gradient, from 0 to 1
pub fn ramp(level: f32) -> [u8; 3] {
    let x = level.clamp(0.0, 1.0) * (RAMP.len() - 1) as f32;
    let i = (x as usize).min(RAMP.len() - 2);
    lerp(RAMP[i], RAMP[i + 1], x - i as f32)
}

fn lerp(a: [u8; 3], b: [u8; 3], f: f32) -> [u8; 3] {
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * f).round() as u8;
    [mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2])]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_the_flight_has_nothing_of_ends_at_one_every_flight_has() {
        for by in ColorBy::ALL {
            let last = std::iter::successors(Some(by), |by| by.fallback())
                .take(ColorBy::ALL.len() + 1)
                .last();
            assert!(matches!(last, Some(ColorBy::Speed | ColorBy::Time)));
        }
        // What the aircraft receives, before how it flew
        assert_eq!(ColorBy::Signal.fallback(), Some(ColorBy::Satellites));
    }

    #[test]
    fn a_track_is_colored_by_what_its_flight_and_its_ground_have() {
        use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

        let frames = 4;
        let log = |series: Vec<(Channel, Vec<f32>)>| {
            Flight::new(FlightData::from_frames(
                LogMeta::default(),
                FrameData {
                    t: (0..frames).map(f64::from).collect(),
                    series: series
                        .into_iter()
                        .map(|(channel, values)| (channel, Values::F32(values)))
                        .collect(),
                    ..FrameData::default()
                },
            ))
        };
        let flight = Arc::new(log(vec![
            (Channel::Latitude, vec![45.0, 45.001, 45.002, 45.003]),
            (Channel::Longitude, vec![6.0; 4]),
            (Channel::HorizontalSpeed, vec![0.0, 4.0, 8.0, 2.0]),
            (
                Channel::Signal(Link::Downlink),
                vec![100.0, 80.0, 40.0, 90.0],
            ),
            // Logged, but never known
            (Channel::GnssSatellites, vec![f32::NAN; 4]),
        ]));
        let ground = log(vec![(ground::ABOVE_GROUND, vec![0.0, 10.0, 30.0, 20.0])]);

        // Without its ground yet: what the flight has, the distance its speed tells, and the time
        let track = Track::new(&flight, None, ColorBy::Signal);
        assert_eq!(
            track.offered,
            [
                ColorBy::Speed,
                ColorBy::Distance,
                ColorBy::Signal,
                ColorBy::Time
            ]
        );
        // By the link it has: the weakest in the last color, the red, as what to look at
        assert_eq!(track.range, Some((40.0, 100.0)));
        assert_eq!(track.level(100.0).map(ramp), Some(RAMP[0]));
        assert_eq!(track.level(40.0).map(ramp), Some(RAMP[RAMP.len() - 1]));
        // By the speed: the fastest
        let by_speed = Track::new(&flight, None, ColorBy::Speed);
        assert_eq!(by_speed.level(8.0).map(ramp), Some(RAMP[RAMP.len() - 1]));
        // What the legend marks at the playhead: the value of the nearest point, none far
        // from them all
        assert_eq!(by_speed.at(1.2), Some(4.0));
        assert_eq!(by_speed.at(-0.4), Some(0.0));
        assert_eq!(by_speed.at(9.0), None);
        // By what it has none of: by the speed, until its ground comes
        let track = Track::new(&flight, None, ColorBy::Agl);
        assert_eq!(
            (track.color_by, track.drawn_by),
            (ColorBy::Agl, ColorBy::Speed)
        );
        assert_eq!(track.range, Some((0.0, 8.0)));
        // Once its ground came
        let track = Track::new(&flight, Some(&ground), ColorBy::Agl);
        assert!(track.offered.contains(&ColorBy::Agl));
        assert_eq!(track.range, Some((0.0, 30.0)));
        // Their names, as the settings keep them
        let names = ColorBy::ALL.map(|by| serde_json::to_value(by).unwrap());
        assert_eq!(names[2], "agl");
        assert_eq!(names[4], "battery");
    }

    #[test]
    fn the_legend_writes_a_value_in_the_units_shown() {
        assert_eq!(ColorBy::Height.text(72.4, Units::METRIC), "72 m");
        assert_eq!(ColorBy::Height.text(72.4, Units::IMPERIAL), "238 ft");
        assert_eq!(ColorBy::Speed.text(10.0, Units::METRIC_KMH), "36 km/h");
        assert_eq!(ColorBy::Distance.text(0.0, Units::METRIC), "0 km");
        assert_eq!(ColorBy::Distance.text(3980.0, Units::METRIC), "4.0 km");
        assert_eq!(ColorBy::Signal.text(86.0, Units::METRIC), "86%");
        assert_eq!(ColorBy::Satellites.text(15.0, Units::METRIC), "15");
        assert_eq!(ColorBy::Time.text(760.0, Units::METRIC), "12:40");
    }

    #[test]
    fn smoothing_takes_the_noise_away_but_not_across_a_break() {
        // Along a parallel, back and forth across it at each frame, and a jump after a break
        let mut points: Vec<TrackPoint> = (0..100)
            .map(|i| TrackPoint {
                t: f64::from(i) * 0.1,
                lat: 45.0 + if i % 2 == 0 { 1e-5 } else { -1e-5 },
                lon: f64::from(i) * 1e-5 + if i >= 50 { 1.0 } else { 0.0 },
                height: if i % 2 == 0 { 11.0 } else { 9.0 },
                value: 0.0,
                breaks: i == 0 || i == 50,
            })
            .collect();
        smoothed(&mut points);
        for p in &points[10..40] {
            assert!((p.lat - 45.0).abs() < 1e-6, "{}", p.lat);
            assert!((p.height - 10.0).abs() < 0.1, "{}", p.height);
        }
        // Each side of the break keeps its place, and its ends stay where the aircraft was: a
        // mean would pull them back into their runs, by about half a second of flight
        assert!(points[49].lon < 0.1 && points[50].lon > 0.9);
        assert!((points[49].lon - 49e-5).abs() < 2e-7, "{}", points[49].lon);
        assert!((points[50].lon - (1.0 + 50e-5)).abs() < 2e-7);
        assert!(
            (points[49].height - 10.0).abs() < 1.0,
            "{}",
            points[49].height
        );
    }
}
