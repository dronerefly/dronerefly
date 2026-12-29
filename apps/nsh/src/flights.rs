//! The flights of the list: the examples and the logs opened, until libraries can be.

use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_display::Units;
use dronerefly_flight_display::format::number;
use dronerefly_model::{Flight, Quantity};
use nsh_core::prelude::*;

macro_rules! examples {
    ($($title:literal: $file:literal),* $(,)?) => {
        [$(($title, include_bytes!(concat!("../../app/assets/examples/", $file, ".refly")) as &[u8])),*]
    };
}

const EXAMPLES: [(&str, &[u8]); 7] = examples![
    "Front Range foothills": "foothills",
    "Rocky Mountains": "rockies",
    "High Plains": "plains",
    "Came home": "came-home",
    "Good battery": "good-battery",
    "No brakes": "no-brakes",
    "Tip over": "tip-over",
];

/// The box a track is drawn in, beside its flight's name
pub const MARK: [f32; 2] = [44.0, 30.0];
/// Points of a track drawn that small
const MARK_POINTS: usize = 90;

/// A flight of the list
pub struct Entry {
    pub id: usize,
    pub title: SharedString,
    pub flight: Arc<Flight>,
    /// Its track as a drawing, from above, north up; none without a position
    pub mark: Option<String>,
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Entry {
    pub fn new(id: usize, title: impl Into<SharedString>, flight: Arc<Flight>) -> Entry {
        Entry {
            id,
            title: title.into(),
            mark: mark(&flight),
            flight,
        }
    }

    /// Whether it is the flight of the same log
    pub fn is_of(&self, flight: &Flight) -> bool {
        let of = |flight: &Flight| flight.meta.source.sha256.clone();
        of(&self.flight).is_some_and(|log| of(flight) == Some(log))
    }

    /// `18 Dec, Phantom 4 Pro`
    pub fn subtitle(&self) -> String {
        [self.start("%-d %b"), self.aircraft()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Its model, or else the name its pilot gave it
    pub fn aircraft(&self) -> Option<String> {
        let aircraft = &self.flight.meta.aircraft;
        aircraft.model.clone().or(aircraft.name.clone())
    }

    pub fn start(&self, format: &str) -> Option<String> {
        let start = self.flight.summary.start?;
        let local = self.flight.meta.local_time(start);
        Some(local.strftime(format).to_string())
    }

    /// Seconds in the air, or of the log when it can't tell
    pub fn air_time(&self) -> f64 {
        let summary = &self.flight.summary;
        summary.air_time.unwrap_or(summary.duration)
    }

    pub fn matches(&self, search: &str) -> bool {
        let (search, of) = (search.trim().to_lowercase(), |text: &str| {
            text.to_lowercase()
        });
        of(&self.title).contains(&search) || of(&self.subtitle()).contains(&search)
    }
}

/// The flights, the last flown first
pub fn all() -> Vec<Rc<Entry>> {
    let mut flights: Vec<Rc<Entry>> = EXAMPLES
        .iter()
        .enumerate()
        .map(|(id, (title, file))| {
            let flight = dronerefly_format::read(file).expect("an example is a flight file");
            Rc::new(Entry::new(id, *title, Arc::new(flight)))
        })
        .collect();
    sort(&mut flights);
    flights
}

/// The last flown first
pub fn sort(flights: &mut [Rc<Entry>]) {
    flights.sort_by_key(|entry| std::cmp::Reverse(entry.flight.summary.start));
}

/// `1.95 km`, `240 m`
pub fn distance(meters: f64, units: Units) -> String {
    match units.distance(meters) {
        (far, unit) if far >= 1.0 => format!("{} {unit}", number(far, 2)),
        _ => measure(meters, Quantity::Length, 0, units),
    }
}

pub fn measure(value: f64, quantity: Quantity, precision: usize, units: Units) -> String {
    let shown = number(units.convert(quantity, value), precision);
    format!("{shown} {}", units.unit(quantity))
}

/// The SVG path of a track
fn mark(flight: &Flight) -> Option<String> {
    let track = flight.track();
    let first = track.first()?;
    let shrink = first.latitude.to_radians().cos();
    let step = track.len().div_ceil(MARK_POINTS);
    let points: Vec<[f64; 2]> = track
        .iter()
        .step_by(step)
        .map(|p| {
            [
                (p.longitude - first.longitude) * shrink,
                first.latitude - p.latitude,
            ]
        })
        .collect();
    let ends = |axis: usize| {
        let values = points.iter().map(|p| p[axis]);
        (
            values.clone().fold(f64::INFINITY, f64::min),
            values.fold(f64::NEG_INFINITY, f64::max),
        )
    };
    let ((left, right), (top, bottom)) = (ends(0), ends(1));
    let [w, h] = MARK.map(f64::from);
    let scale = ((w - 4.0) / (right - left)).min((h - 4.0) / (bottom - top));
    if !scale.is_finite() {
        return None;
    }
    let path = points.iter().map(|[x, y]| {
        let x = w / 2.0 + (x - (left + right) / 2.0) * scale;
        let y = h / 2.0 + (y - (top + bottom) / 2.0) * scale;
        format!("{x:.1} {y:.1}")
    });
    Some(format!("M{}", path.collect::<Vec<_>>().join("L")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_opens_the_last_flown_first() {
        let flights = all();
        assert_eq!(flights.len(), EXAMPLES.len());
        let starts: Vec<_> = flights.iter().map(|f| f.flight.summary.start).collect();
        assert!(starts.is_sorted_by(|a, b| a >= b));
        assert!(flights.iter().all(|f| !f.subtitle().is_empty()));
    }

    #[test]
    fn a_search_finds_a_name_or_an_aircraft() {
        let flights = all();
        let found = |search: &str| flights.iter().filter(|f| f.matches(search)).count();
        assert_eq!(found("ROCKY"), 1);
        assert_eq!(found(""), flights.len());
        assert_eq!(found("no such flight"), 0);
    }
}
