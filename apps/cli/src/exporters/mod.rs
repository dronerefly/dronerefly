mod csv;
mod geojson;
mod gpx;
mod image;
mod json;
mod kml;
mod refly;
mod rrd;

pub use csv::CSVExporter;
pub use geojson::GeoJsonExporter;
pub use gpx::GpxExporter;
pub use image::ImageExporter;
pub use json::JsonExporter;
pub use kml::KmlExporter;
pub use refly::ReflyExporter;
pub use rrd::RrdExporter;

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
        FlightLog::new(FlightData::from_frames(
            LogMeta::default(),
            Frames {
                start: start.map(|start| start.parse().unwrap()),
                t: points.iter().map(|p| p.2).collect(),
                series,
                ..Frames::default()
            },
        ))
    }
}
