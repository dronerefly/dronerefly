//! The list of the flights: the filters, and a page.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use super::stats::day;
use super::{serials, Held, HeldFlight, Names, Result};
use dronerefly_library::making::fold;
use dronerefly_library::{
    making, EquipmentKind, FlightPage, FlightRow, LibraryError, Page, Query, Sort, MAX_PAGE,
};

/// What a flight is sorted by, if it tells it
#[derive(Debug, Clone, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(untagged)]
enum Value {
    Number(f64),
    Text(String),
}

/// Where a flight is in the list: its value, and its key
type Place = (Option<Value>, u64);

/// The filters, ready for many flights
struct Filter<'a> {
    query: &'a Query,
    words: Vec<String>,
    tags: Vec<String>,
    names: &'a Names,
}

impl Filter<'_> {
    fn fits(&self, flight: &HeldFlight) -> bool {
        let (row, query) = (&flight.row, self.query);
        let any = |wanted: &[String], serial: &str| wanted.iter().any(|one| one == serial);
        let aircraft = row.aircraft.serial.as_deref();
        let batteries = serials(row);
        let start = row.start.map(|start| start.as_millisecond());
        let named = |kind, serial: &str, word: &str| {
            let name = self.names.get(&(kind, serial.to_owned()));
            name.is_some_and(|(_, text)| text.contains(word))
        };
        let has = |word: &String| {
            flight.text.contains(word)
                || aircraft.is_some_and(|one| named(EquipmentKind::Aircraft, one, word))
                || (batteries.iter()).any(|one| named(EquipmentKind::Battery, one, word))
        };
        self.words.iter().all(has)
            && self.tags.iter().all(|tag| row.tags.contains(tag))
            && (query.aircraft.is_empty() && query.models.is_empty()
                || match aircraft {
                    Some(serial) => any(&query.aircraft, serial),
                    None => (row.aircraft.model.as_ref())
                        .is_some_and(|model| query.models.contains(model)),
                })
            && (query.batteries.is_empty()
                || batteries.iter().any(|serial| any(&query.batteries, serial)))
            && (query.colors.is_empty()
                || row.color.as_ref().is_some_and(|color| {
                    query.colors.iter().any(|one| one.eq_ignore_ascii_case(color))
                }))
            // Nobody else adds here
            && query.people.is_empty()
            && (query.from)
                .is_none_or(|from| start.is_some_and(|start| start >= from.as_millisecond()))
            && (query.to).is_none_or(|to| start.is_some_and(|start| start < to.as_millisecond()))
            && (query.days)
                .is_none_or(|(first, last)| day(row).is_some_and(|day| first <= day && day <= last))
            && (query.bounds)
                .is_none_or(|bounds| row.takeoff.is_some_and(|at| bounds.contains(at)))
            && !(query.unplaced && row.takeoff.is_some())
            && !(query.undated && row.start.is_some())
    }
}

impl Held {
    /// The one place where the filters are read: whatever counts or shows flights uses it
    pub(super) fn fitting(&self, query: &Query) -> Vec<&HeldFlight> {
        // There is no trash
        if query.trash {
            return Vec::new();
        }
        let words = fold(&query.text);
        let filter = Filter {
            query,
            words: words.split_whitespace().map(str::to_owned).collect(),
            tags: making::tags(&query.tags),
            names: &self.names,
        };
        self.shown().filter(|flight| filter.fits(flight)).collect()
    }

    pub(super) fn page(&self, query: &Query, page: &Page) -> Result<FlightPage> {
        let fitting = self.fitting(query);
        let total = fitting.len() as u64;
        let place = |flight: &HeldFlight| (value(&flight.row, page.sort), flight.key);
        let mut flights: Vec<(Place, &FlightRow)> = (fitting.into_iter())
            .map(|flight| (place(flight), &flight.row))
            .collect();
        // After the last flight of the page before, by its value and its key: a flight added or
        // deleted since neither hides one nor shows one twice
        if let Some(after) = &page.after {
            let after: Place = serde_json::from_str(after)
                .map_err(|_| LibraryError::Other("this page isn't one of the list".into()))?;
            flights.retain(|(place, _)| order(place, &after, page.descending).is_gt());
        }
        flights.sort_by(|(a, _), (b, _)| order(a, b, page.descending));
        let limit = page.limit.clamp(1, MAX_PAGE) as usize;
        let more = flights.len() > limit;
        flights.truncate(limit);
        let last = flights.last().filter(|_| more);
        let next = last.map(|(place, _)| serde_json::to_string(place));
        let next = next.transpose();
        Ok(FlightPage {
            next: next.map_err(|error| LibraryError::Other(error.to_string()))?,
            flights: flights.into_iter().map(|(_, row)| row.clone()).collect(),
            total: Some(total),
        })
    }
}

fn value(row: &FlightRow, sort: Sort) -> Option<Value> {
    let date = |at: jiff::Timestamp| at.as_millisecond() as f64;
    let number = match sort {
        Sort::Name => return row.title().map(|title| Value::Text(fold(title))),
        Sort::Start => row.start.map(date),
        Sort::Added => row.added_at.map(date),
        Sort::AirTime => row.air_time.or(row.duration),
        Sort::Distance => row.distance,
        Sort::MaxHeight => row.max_height,
    };
    number.map(Value::Number)
}

/// Those that don't tell come last, both ways
fn order(a: &Place, b: &Place, descending: bool) -> Ordering {
    let turned = |order: Ordering| if descending { order.reverse() } else { order };
    let values = match (&a.0, &b.0) {
        (Some(a), Some(b)) => turned(a.partial_cmp(b).unwrap_or(Ordering::Equal)),
        (a, b) => a.is_none().cmp(&b.is_none()),
    };
    values.then_with(|| turned(a.1.cmp(&b.1)))
}
