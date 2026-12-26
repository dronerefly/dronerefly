use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::FlightRow;

/// The filters, the same for the list, the totals and the map. Empty: all the flights.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    /// Each word is in the names, notes, tags, places, models or names of equipment
    pub text: String,
    /// All of them
    pub tags: Vec<String>,
    /// Any of them, by serial
    pub aircraft: Vec<String>,
    /// Any of them, by serial
    pub batteries: Vec<String>,
    /// Started at this time or later
    pub from: Option<Timestamp>,
    /// Started before this time
    pub to: Option<Timestamp>,
    /// Took off there
    pub bounds: Option<Bounds>,
    /// Those of the trash, and no other
    pub trash: bool,
}

/// Latitudes and longitudes. West is greater than east across the antimeridian.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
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
