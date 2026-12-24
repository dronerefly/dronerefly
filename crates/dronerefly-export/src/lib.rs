//! Exports of a flight of the model: whole in a flight file, to open again, and for other tools its
//! track in GPX, KML and GeoJSON, and all its channels in CSV. They read the model only, whatever the log's format, and are shared by the
//! CLI and the viewer.

mod csv;
mod error;
mod format;
mod geojson;
mod gpx;
mod kml;
mod options;
mod refly;

pub use csv::{csv, csv_of};
pub use error::ExportError;
pub use format::Format;
pub use geojson::{geojson, leave_out_serials, properties};
pub use gpx::gpx;
pub use kml::kml;
pub use options::Export;
pub use refly::{refly, without_serials};

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;

    use dronerefly_model::{Axis, Channel, FlightData, FlightLog, Frames, LogMeta, Series};

    /// A flight of positions (latitude, longitude, time), 0, 0 for no position, at 152.25 m above
    /// sea level and 5 m/s
    pub(crate) fn flight(points: &[(f64, f64, f64)], start: Option<&str>) -> FlightLog {
        let position = |get: fn(&(f64, f64, f64)) -> f64| {
            Series::F64(
                points
                    .iter()
                    .map(|p| {
                        if p.0 == 0.0 && p.1 == 0.0 {
                            f64::NAN
                        } else {
                            get(p)
                        }
                    })
                    .collect(),
            )
        };
        let constant = |value: f32| Series::F32(vec![value; points.len()]);
        let series = BTreeMap::from([
            (Channel::Latitude, position(|p| p.0)),
            (Channel::Longitude, position(|p| p.1)),
            (Channel::AltitudeMsl, constant(152.25)),
            (Channel::Velocity(Axis::North), constant(3.0)),
            (Channel::Velocity(Axis::East), constant(-4.0)),
        ]);
        let frames = Frames {
            start: start.map(|start| start.parse().unwrap()),
            t: points.iter().map(|p| p.2).collect(),
            series,
            ..Frames::default()
        };
        FlightLog::new(FlightData::from_frames(LogMeta::default(), frames))
    }
}

/// The example of the README compiles
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
