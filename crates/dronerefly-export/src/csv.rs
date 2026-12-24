//! The flight's channels in CSV, as the data table shows them: a row per step of time at a rate
//! chosen, every channel's value then, or a row per record of one stream, its channels as recorded.
//! The time first, then the sampled channels in the units of the model (meters, meters per second,
//! degrees, volts…), then the states as their labels. A value the row doesn't have is an empty
//! field. The channels of records are left out: several at a time don't fit in a row.

use dronerefly_model::table::{Cell, Rows, Table};
use dronerefly_model::{Channel, FlightLog, Quantity};

use crate::ExportError;

/// The CSV of the flight's channels, at the default rate
pub fn csv(flight: &FlightLog) -> Result<Vec<u8>, ExportError> {
    csv_of(flight, None, &Rows::default(), (None, None))
}

/// The CSV of some of the flight's channels, in their order, those the rows have; all of them
/// with none. Only the rows from a time to another, of those given
pub fn csv_of(
    flight: &FlightLog,
    channels: Option<&[Channel]>,
    rows: &Rows,
    (from, to): (Option<f64>, Option<f64>),
) -> Result<Vec<u8>, ExportError> {
    let table = Table::new(flight, rows);
    let columns: Vec<Channel> = match channels {
        Some(channels) => channels
            .iter()
            .copied()
            .filter(|&channel| table.has(channel))
            .collect(),
        None => table
            .channels()
            .into_iter()
            .filter(|&channel| {
                flight.states(channel).is_some()
                    || flight.series(channel).is_some_and(|s| s.has_values())
            })
            .collect(),
    };
    let dated = flight.start.is_some();

    let mut writer = csv::Writer::from_writer(Vec::new());
    let mut header = vec!["time_s".to_owned()];
    if dated {
        header.push("date_time".to_owned());
    }
    header.extend(columns.iter().map(|&channel| {
        if flight.states(channel).is_some() {
            channel.id()
        } else {
            column(channel)
        }
    }));
    writer.write_record(&header)?;

    let mut row = Vec::with_capacity(header.len());
    for index in table.within(from, to) {
        let t = table.times()[index];
        row.clear();
        row.push(format!("{t:.3}"));
        if dated {
            row.push(
                flight
                    .date_time(t)
                    .map(|time| time.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                    .unwrap_or_default(),
            );
        }
        row.extend(
            columns
                .iter()
                .map(|&channel| match table.cell(channel, index) {
                    Some(Cell::State(value)) => value.label.clone(),
                    Some(Cell::Number(value)) if value.is_finite() => value.to_string(),
                    _ => String::new(),
                }),
        );
        writer.write_record(&row)?;
    }
    writer
        .into_inner()
        .map_err(|error| csv::Error::from(error.into_error()).into())
}

/// The name of a sampled channel's column: its id, then its unit in words
fn column(channel: Channel) -> String {
    let info = channel.info();
    let unit = match info.quantity {
        Quantity::Coordinate | Quantity::Angle => "deg",
        Quantity::Length => "m",
        Quantity::Speed => "m_s",
        Quantity::AngularSpeed => "deg_s",
        Quantity::RotationSpeed => "rpm",
        Quantity::Acceleration => "m_s2",
        Quantity::Voltage => "v",
        Quantity::Current => "a",
        Quantity::Temperature => "c",
        Quantity::MagneticField => "mg",
        Quantity::Charge => "mah",
        Quantity::Power => "w",
        Quantity::Energy => "wh",
        Quantity::Duration => "s",
        Quantity::Percent => "percent",
        Quantity::Ratio | Quantity::Count | Quantity::State | Quantity::Records => "",
        Quantity::Other => info.unit,
    };
    let id = channel.id();
    if unit.is_empty() {
        id
    } else {
        format!("{id}_{unit}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::flight;

    #[test]
    fn one_row_per_record_of_a_stream_with_units_in_the_header() {
        let flight = flight(
            &[(0.0, 0.0, 0.0), (48.8566, 2.3522, 0.1)],
            Some("2024-09-08T12:54:46.050Z"),
        );
        let frames = Rows::Stream("frames".into());
        let csv = String::from_utf8(csv_of(&flight, None, &frames, (None, None)).unwrap()).unwrap();
        let mut lines = csv.lines();
        let header: Vec<&str> = lines.next().unwrap().split(',').collect();
        assert_eq!(&header[..2], ["time_s", "date_time"]);
        assert!(header.contains(&"latitude_deg"));
        assert!(header.contains(&"altitude_msl_m"));
        let latitude = header.iter().position(|h| *h == "latitude_deg").unwrap();
        let rows: Vec<Vec<&str>> = lines.map(|line| line.split(',').collect()).collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][latitude], "");
        assert_eq!(rows[1][latitude], "48.8566");
        assert_eq!(rows[1][1], "2024-09-08T12:54:46.150Z");
    }

    #[test]
    fn the_sticks_have_no_unit() {
        use dronerefly_model::Stick;
        assert_eq!(column(Channel::Stick(Stick::Roll)), "stick_roll");
    }

    #[test]
    fn no_date_column_without_a_date() {
        let csv = String::from_utf8(csv(&flight(&[(1.0, 2.0, 0.0)], None)).unwrap()).unwrap();
        assert!(!csv.lines().next().unwrap().contains("date_time"));
    }
}
