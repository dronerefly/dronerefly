//! The flights as they are listed, and the examples to try.

use dronerefly_flight_display::Units;
use dronerefly_flight_display::format::number;
use dronerefly_library::{FlightRow, FlightState, track};
use dronerefly_model::{LogMeta, Quantity};
use nsh_core::prelude::*;

use crate::held::Held;

/// A flight that comes with the app
pub struct Example {
    pub title: &'static str,
    pub aircraft: &'static str,
    /// Of `assets/examples`: the flight, and its picture
    pub file: &'static str,
    pub bytes: &'static [u8],
    pub seconds: f64,
    pub meters: f64,
}

macro_rules! example {
    ($file:literal, $title:literal, $aircraft:literal, $seconds:literal, $meters:literal) => {
        Example {
            title: $title,
            aircraft: $aircraft,
            file: $file,
            bytes: include_bytes!(concat!("../assets/examples/", $file, ".refly")),
            seconds: $seconds,
            meters: $meters,
        }
    };
}

pub static EXAMPLES: [Example; 3] = [
    example!(
        "foothills",
        "Front Range foothills",
        "Mavic 2 Enterprise",
        182.0,
        2000.0
    ),
    example!("rockies", "Rocky Mountains", "Phantom 4 Pro", 484.0, 2990.0),
    example!("plains", "High Plains", "Mavic 2", 390.0, 4150.0),
];

/// The box a track is drawn in, beside its flight's name
pub const MARK: [f32; 2] = [44.0, 30.0];
/// Points of a track drawn that small
const MARK_POINTS: usize = 90;

/// A flight of the list
#[derive(PartialEq)]
pub struct Entry {
    pub id: usize,
    pub title: SharedString,
    pub row: FlightRow,
    /// The library it is in
    pub home: Option<Held>,
}

/// What an encrypted flight waits for, and whether only another key can help
#[cfg(not(target_arch = "wasm32"))]
pub fn waiting() -> (String, bool) {
    use crate::key::{Trouble, Unread, is_set, trouble};

    match trouble() {
        Some(Trouble::Refused) => ("DJI rejected the key".to_owned(), true),
        Some(trouble) => (trouble.to_string(), false),
        None if is_set() => ("DJI returned no key".to_owned(), false),
        None if global::<Unread>().with(|unread| unread.0.is_some()) => {
            ("Couldn't read the DJI key".to_owned(), false)
        }
        None => ("Needs a DJI key".to_owned(), false),
    }
}

/// The server has the key
#[cfg(target_arch = "wasm32")]
pub fn waiting() -> (String, bool) {
    ("Missing keys".to_owned(), false)
}

/// What a flight is called, in any case
fn title(row: &FlightRow) -> String {
    row.title().unwrap_or("Flight").to_owned()
}

impl Entry {
    pub fn new(id: usize, row: FlightRow) -> Entry {
        Entry {
            id,
            title: title(&row).into(),
            row,
            home: None,
        }
    }

    /// Its library is on a server, which reads the logs with a key of its own
    pub fn is_on_server(&self) -> bool {
        self.home.as_ref().is_some_and(Held::is_on_server)
    }

    /// Only another key can open it
    pub fn is_refused(&self) -> bool {
        self.row.state == FlightState::Waiting && !self.is_on_server() && waiting().1
    }

    /// `18 Dec, Phantom 4 Pro`, or why it can't be opened
    pub fn subtitle(&self, with_year: bool) -> String {
        match self.row.state {
            FlightState::Ready => {}
            FlightState::Waiting if self.is_on_server() => {
                return "The server can't open this flight".to_owned();
            }
            FlightState::Waiting => return waiting().0,
            FlightState::Failed => return "Unreadable file".to_owned(),
        }
        let date = match with_year {
            true => "%-d %b %Y",
            false => "%-d %b",
        };
        [self.start(date), self.row.aircraft.model.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// In its own local time
    pub fn start(&self, format: &str) -> Option<String> {
        let meta = LogMeta {
            utc_offset: self.row.utc_offset,
            ..LogMeta::default()
        };
        let local = meta.local_time(self.row.start?);
        Some(local.strftime(format).to_string())
    }

    /// Its track as a drawing, from above, north up; none without a position
    pub fn mark(&self) -> Option<String> {
        mark(&track::decode(self.row.track.as_deref()?)?)
    }

    /// Seconds in the air, or of the log when it can't tell
    pub fn air_time(&self) -> Option<f64> {
        self.row.air_time.or(self.row.duration)
    }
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

/// The SVG path of a track, of latitudes and longitudes
fn mark(track: &[[f64; 2]]) -> Option<String> {
    let &[north, west] = track.first()?;
    let shrink = north.to_radians().cos();
    let step = track.len().div_ceil(MARK_POINTS);
    let points = track.iter().step_by(step);
    let points: Vec<[f64; 2]> = points
        .map(|[lat, lon]| [(lon - west) * shrink, north - lat])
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
    use dronerefly_library::{FlightFile, Form};

    use super::*;

    fn row(name: Option<&str>, place: Option<&str>, file: &str) -> FlightRow {
        FlightRow {
            name: name.map(str::to_owned),
            place: place.map(str::to_owned),
            files: vec![FlightFile {
                form: Form::Log,
                name: Some(file.to_owned()),
                size: None,
                url: None,
            }],
            ..FlightRow::default()
        }
    }

    #[test]
    fn a_flight_is_called_by_its_name_its_place_or_its_file() {
        let named = row(Some("Bridge"), Some("Lyon"), "a.b.txt");
        assert_eq!(title(&named), "Bridge");
        assert_eq!(title(&row(None, Some("Lyon"), "a.b.txt")), "Lyon");
        assert_eq!(title(&row(None, None, "a.b.txt")), "a.b");
        assert_eq!(title(&FlightRow::default()), "Flight");
    }

    #[test]
    fn a_track_is_drawn_in_its_box() {
        assert_eq!(mark(&[]), None);
        // A point has no shape
        assert_eq!(mark(&[[45.0, 5.0]]), None);
        let path = mark(&[[45.0, 5.0], [45.001, 5.0]]).unwrap();
        assert_eq!(path, "M22.0 28.0L22.0 2.0");
    }
}
