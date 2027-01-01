use jiff::civil::Date;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::FlightRow;

/// The filters, the same for the list, the totals and the map. Empty: all the flights.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    /// Each word is in the names, notes, tags, places, models, names of equipment or of files
    pub text: String,
    /// All of them
    pub tags: Vec<String>,
    /// Any of them, by serial
    pub aircraft: Vec<String>,
    /// Or any of them, by model, for the flights that tell no serial
    pub models: Vec<String>,
    /// Any of them, by serial
    pub batteries: Vec<String>,
    /// Any of them, as `#rrggbb`
    pub colors: Vec<String>,
    /// Added by any of them, by name
    pub people: Vec<String>,
    /// Started at this time or later
    pub from: Option<Timestamp>,
    /// Started before this time
    pub to: Option<Timestamp>,
    /// Started one of these days, the first and the last, in the local time of each flight
    pub days: Option<(Date, Date)>,
    /// Took off there
    pub bounds: Option<Bounds>,
    /// Those that don't tell where they took off, and no other
    pub unplaced: bool,
    /// Those that don't tell when they were, and no other
    pub undated: bool,
    /// Those of the trash, and no other
    pub trash: bool,
}

/// Latitudes and longitudes. West is greater than east across the antimeridian.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

impl Bounds {
    pub const WORLD: Bounds = Bounds {
        south: -90.0,
        west: -180.0,
        north: 90.0,
        east: 180.0,
    };

    /// The smallest around places, latitudes and longitudes: across the antimeridian when it is
    /// the shorter way. None without a place.
    pub fn around(places: &[[f64; 2]]) -> Option<Bounds> {
        let mut columns: Vec<f64> = places.iter().map(|place| place[1]).collect();
        columns.sort_by(f64::total_cmp);
        let (first, last) = (*columns.first()?, *columns.last()?);
        // All around the world but the widest way between two places next to each other
        let (mut west, mut east, mut gap) = (first, last, first + 360.0 - last);
        for pair in columns.windows(2) {
            if pair[1] - pair[0] > gap {
                (west, east, gap) = (pair[1], pair[0], pair[1] - pair[0]);
            }
        }
        let rows = || places.iter().map(|place| place[0]);
        Some(Bounds {
            south: rows().fold(f64::INFINITY, f64::min),
            west,
            north: rows().fold(f64::NEG_INFINITY, f64::max),
            east,
        })
    }

    pub fn contains(&self, [lat, lon]: [f64; 2]) -> bool {
        let east = match self.west <= self.east {
            true => self.west <= lon && lon <= self.east,
            false => lon >= self.west || lon <= self.east,
        };
        east && self.south <= lat && lat <= self.north
    }
}

/// The most flights of a page
pub const MAX_PAGE: u32 = 1000;

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// Flights that don't tell it come last, both ways
    pub sort: Sort,
    pub descending: bool,
    /// The `next` of the page before, asked with the same sort
    pub after: Option<String>,
    /// [`MAX_PAGE`] at most
    pub limit: u32,
}

impl Default for Page {
    /// The latest flights
    fn default() -> Self {
        Page {
            sort: Sort::Start,
            descending: true,
            after: None,
            limit: 100,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Start,
    Added,
    /// The title shown: see [`crate::FlightRow::title`]
    Name,
    AirTime,
    Distance,
    MaxHeight,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlightPage {
    pub flights: Vec<FlightRow>,
    /// Of all the pages, when known
    pub total: Option<u64>,
    /// None on the last page
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagCount {
    pub tag: String,
    pub flights: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonCount {
    pub name: String,
    /// Those of the trash left out
    pub flights: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_go_the_short_way_around_the_world() {
        let of = |places: &[[f64; 2]]| Bounds::around(places).unwrap();
        let bounds = |south, west, north, east| Bounds {
            south,
            west,
            north,
            east,
        };
        assert_eq!(Bounds::around(&[]), None);
        assert_eq!(of(&[[45.0, 6.0]]), bounds(45.0, 6.0, 45.0, 6.0));
        let near = of(&[[45.0, 6.0], [48.0, -2.0], [46.0, 3.0]]);
        assert_eq!(near, bounds(45.0, -2.0, 48.0, 6.0));
        assert!(near.contains([46.0, 0.0]) && !near.contains([46.0, 7.0]));
        let across = of(&[[-17.0, 178.0], [-18.0, -179.0]]);
        assert_eq!(across, bounds(-18.0, 178.0, -17.0, -179.0));
        assert!(across.contains([-17.5, 180.0]) && !across.contains([-17.5, 0.0]));
    }
}
