//! An export as the user asks for it: a format, and what to put in the file.

use dronerefly_model::table::Rows;
use dronerefly_model::{Channel, FlightLog};

use crate::Format;

/// What to export, and how
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    pub format: Format,
    /// Name of the track, in GPX and KML: the aircraft's with none
    pub name: Option<String>,
    /// In CSV, only these channels, in this order, those the flight has: all of them with none
    pub channels: Option<Vec<Channel>>,
    /// In CSV, the rows: every channel at a rate, or one stream as recorded
    pub rows: Rows,
    /// Whether the serial numbers are in the file, in a flight file and in GeoJSON
    pub serials: bool,
}

impl Export {
    /// Everything the format holds
    pub fn new(format: Format) -> Self {
        Export {
            format,
            name: None,
            channels: None,
            rows: Rows::default(),
            serials: true,
        }
    }

    /// The content of the file of a flight
    pub fn content(&self, flight: &FlightLog) -> Result<Vec<u8>, String> {
        match (self.format, &self.channels) {
            (Format::Csv, channels) => crate::csv_of(flight, channels.as_deref(), &self.rows)
                .map_err(|error| error.to_string()),
            (Format::Refly, _) if !self.serials => {
                crate::refly(&crate::without_serials(flight)).map_err(|error| error.to_string())
            }
            (Format::GeoJson, _) if !self.serials => {
                let mut properties = crate::properties(flight);
                crate::leave_out_serials(&mut properties);
                Ok(crate::geojson(flight, properties).to_string().into_bytes())
            }
            _ => {
                let aircraft = flight.meta.aircraft.name.as_deref();
                let name = self.name.as_deref().or(aircraft).unwrap_or("Flight");
                self.format.content(flight, name)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::flight;

    fn a_flight() -> FlightLog {
        let mut flight = flight(&[(45.0, 6.0, 0.0), (45.1, 6.1, 1.0)], None);
        flight.meta.aircraft.name = Some("Kestrel".into());
        flight.meta.aircraft.serial = Some("SECRET".into());
        flight
    }

    fn text(export: &Export) -> String {
        String::from_utf8(export.content(&a_flight()).unwrap()).unwrap()
    }

    #[test]
    fn each_format_has_its_content() {
        for (format, has) in [
            (Format::Gpx, "<trkpt"),
            (Format::Kml, "<LineString>"),
            (Format::GeoJson, "\"LineString\""),
            (Format::Csv, "time_s,"),
        ] {
            assert!(text(&Export::new(format)).contains(has), "{format:?}");
        }
        let file = Export::new(Format::Refly).content(&a_flight()).unwrap();
        assert!(file.starts_with(b"PAR1"));
    }

    #[test]
    fn the_track_is_named_after_the_aircraft_unless_told() {
        let mut export = Export::new(Format::Gpx);
        assert!(text(&export).contains("<name>Kestrel</name>"));
        export.name = Some("Alps".into());
        assert!(text(&export).contains("<name>Alps</name>"));
    }

    #[test]
    fn only_the_channels_asked_are_in_the_csv() {
        let mut export = Export::new(Format::Csv);
        // One the flight doesn't have is left out, and the air traffic has no column
        export.channels = Some(vec![
            Channel::Longitude,
            Channel::Traffic,
            Channel::Latitude,
            Channel::HeightAboveTakeoff,
        ]);
        let csv = text(&export);
        assert_eq!(
            csv.lines().next(),
            Some("time_s,longitude_deg,latitude_deg")
        );
    }

    #[test]
    fn the_serial_numbers_are_left_out_when_asked() {
        for format in [Format::Refly, Format::GeoJson] {
            let mut export = Export::new(format);
            let has = |export: &Export| {
                let file = export.content(&a_flight()).unwrap();
                file.windows(6).any(|bytes| bytes == b"SECRET")
            };
            assert!(has(&export), "{format:?}");
            export.serials = false;
            assert!(!has(&export), "{format:?}");
        }
    }
}
