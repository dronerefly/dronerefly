//! The date and the place of an image, in the EXIF of its JPEG file: for the photo apps and the maps
//! to find them.

use jiff::tz::Offset;
use jiff::ZonedDateTime;

/// What is known of an image
#[derive(Default)]
pub(crate) struct Taken {
    /// In the local time of the flight
    pub date: Option<ZonedDateTime>,
    /// Latitude and longitude, in degrees
    pub position: Option<(f64, f64)>,
    /// Meters above sea level
    pub altitude: Option<f64>,
}

const ORIENTATION: u16 = 0x0112;
const EXIF_IFD: u16 = 0x8769;
const GPS_IFD: u16 = 0x8825;
const DATE_TIME_ORIGINAL: u16 = 0x9003;

const BYTE: u16 = 1;
const ASCII: u16 = 2;
const SHORT: u16 = 3;
const LONG: u16 = 4;
const RATIONAL: u16 = 5;
const UNDEFINED: u16 = 7;

/// What starts the EXIF among the segments of a JPEG
const HEADER: &[u8] = b"Exif\0\0";
/// The bytes before the first table: the order of the bytes, 42, and where the table is
const TIFF: usize = 8;

/// The JPEG file of an image with what is known of it. None when there is nothing to add: it isn't
/// a JPEG, nothing is known, or it tells its date or its place itself.
pub(crate) fn with(jpeg: &[u8], taken: &Taken) -> Option<Vec<u8>> {
    if taken.date.is_none() && taken.position.is_none() {
        return None;
    }
    let (at, old) = place(jpeg)?;
    let old = old.map(|end| (end, Old::read(&jpeg[at + 4 + HEADER.len()..end])));
    if old.as_ref().is_some_and(|(_, old)| old.tells) {
        return None;
    }
    let orientation = old.as_ref().and_then(|(_, old)| old.orientation);
    let tiff = tiff(taken, orientation);
    let length = u16::try_from(2 + HEADER.len() + tiff.len()).ok()?;
    let rest = old.map_or(at, |(end, _)| end);
    let mut file = Vec::with_capacity(jpeg.len() + tiff.len() + 16);
    file.extend(&jpeg[..at]);
    file.extend([0xff, 0xe1]);
    file.extend(length.to_be_bytes());
    file.extend(HEADER);
    file.extend(tiff);
    file.extend(&jpeg[rest..]);
    Some(file)
}

/// Where the EXIF of a JPEG goes, after its start and its JFIF segment, or where it is, with its end
fn place(jpeg: &[u8]) -> Option<(usize, Option<usize>)> {
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut at = 2;
    let mut free = at;
    // The segments of the applications, before those of the image
    while let Some(&[0xff, marker @ 0xe0..=0xef, high, low]) = jpeg.get(at..at + 4) {
        let end = at + 2 + usize::from(u16::from_be_bytes([high, low]));
        let content = jpeg.get(at + 4..end)?;
        if marker == 0xe1 && content.starts_with(HEADER) {
            return Some((at, Some(end)));
        }
        if marker == 0xe0 {
            free = end;
        }
        at = end;
    }
    Some((free, None))
}

/// What the EXIF of an image tells already
#[derive(Default)]
struct Old {
    orientation: Option<u16>,
    /// Its date or its place
    tells: bool,
}

impl Old {
    /// What can be read of it: nothing of one that is damaged
    fn read(tiff: &[u8]) -> Old {
        let mut old = Old::default();
        let little = tiff.starts_with(b"II");
        let u16_at = |at: usize| {
            let bytes: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
            Some(match little {
                true => u16::from_le_bytes(bytes),
                false => u16::from_be_bytes(bytes),
            })
        };
        let u32_at = |at: usize| {
            let bytes: [u8; 4] = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
            Some(match little {
                true => u32::from_le_bytes(bytes),
                false => u32::from_be_bytes(bytes),
            } as usize)
        };
        // The tags of a table, each with where its value is
        let table = |at: Option<usize>| {
            let at = at.filter(|&at| at < tiff.len());
            let count = at.and_then(u16_at).unwrap_or(0);
            let entries = (0..usize::from(count)).map(move |i| at.unwrap_or(0) + 2 + 12 * i);
            entries.map_while(move |entry| Some((u16_at(entry)?, entry + 8)))
        };
        for (tag, value) in table(u32_at(4)) {
            match tag {
                ORIENTATION => old.orientation = u16_at(value),
                GPS_IFD => old.tells = true,
                EXIF_IFD => {
                    old.tells |= table(u32_at(value)).any(|(tag, _)| tag == DATE_TIME_ORIGINAL);
                }
                _ => {}
            }
        }
        old
    }
}

/// A field of a table: its tag, its type, how many values and their bytes
type Field = (u16, u16, u32, Vec<u8>);

fn text(tag: u16, text: &str) -> Field {
    let bytes = [text.as_bytes(), b"\0"].concat();
    (tag, ASCII, bytes.len() as u32, bytes)
}

fn rationals(tag: u16, values: &[(u32, u32)]) -> Field {
    let bytes = values
        .iter()
        .flat_map(|(over, under)| [over.to_le_bytes(), under.to_le_bytes()].concat())
        .collect();
    (tag, RATIONAL, values.len() as u32, bytes)
}

fn long(tag: u16, value: usize) -> Field {
    (tag, LONG, 1, (value as u32).to_le_bytes().to_vec())
}

/// The tables of the EXIF: the main one, that of the date and that of the place
fn tiff(taken: &Taken, orientation: Option<u16>) -> Vec<u8> {
    let date = taken.date.as_ref().map(date_fields);
    let place = taken
        .position
        .map(|position| place_fields(position, taken.altitude, taken.date.as_ref()));
    let mut main: Vec<Field> = Vec::new();
    if let Some(orientation) = orientation {
        let bytes = orientation.to_le_bytes().to_vec();
        main.push((ORIENTATION, SHORT, 1, bytes));
    }
    let tables = usize::from(date.is_some()) + usize::from(place.is_some());
    let mut at = TIFF + 2 + 12 * (main.len() + tables) + 4;
    let mut others = Vec::new();
    for (tag, fields) in [(EXIF_IFD, date), (GPS_IFD, place)] {
        if let Some(fields) = fields {
            main.push(long(tag, at));
            let table = table(&fields, at);
            at += table.len();
            others.extend(table);
        }
    }
    let mut tiff = b"II\x2a\0\x08\0\0\0".to_vec();
    tiff.extend(table(&main, TIFF));
    tiff.extend(others);
    tiff
}

/// A table that stands at `at`, its fields by tag, with their longer values after it
fn table(fields: &[Field], at: usize) -> Vec<u8> {
    let mut entries = (fields.len() as u16).to_le_bytes().to_vec();
    let mut values = Vec::new();
    let after = at + 2 + 12 * fields.len() + 4;
    for (tag, kind, count, bytes) in fields {
        entries.extend(tag.to_le_bytes());
        entries.extend(kind.to_le_bytes());
        entries.extend(count.to_le_bytes());
        if bytes.len() <= 4 {
            let mut short = bytes.clone();
            short.resize(4, 0);
            entries.extend(short);
        } else {
            entries.extend(((after + values.len()) as u32).to_le_bytes());
            values.extend(bytes);
            if values.len() % 2 == 1 {
                values.push(0);
            }
        }
    }
    // No table follows
    entries.extend([0; 4]);
    entries.extend(values);
    entries
}

fn date_fields(date: &ZonedDateTime) -> Vec<Field> {
    vec![
        (0x9000, UNDEFINED, 4, b"0232".to_vec()),
        text(
            DATE_TIME_ORIGINAL,
            &date.strftime("%Y:%m:%d %H:%M:%S").to_string(),
        ),
        text(0x9011, &date.strftime("%:z").to_string()),
        text(0x9291, &date.strftime("%3f").to_string()),
    ]
}

fn place_fields(
    (latitude, longitude): (f64, f64),
    altitude: Option<f64>,
    date: Option<&ZonedDateTime>,
) -> Vec<Field> {
    let side = |degrees: f64, positive, negative| if degrees < 0.0 { negative } else { positive };
    let mut fields = vec![
        (0x0000, BYTE, 4, vec![2, 3, 0, 0]),
        text(0x0001, side(latitude, "N", "S")),
        rationals(0x0002, &sexagesimal(latitude)),
        text(0x0003, side(longitude, "E", "W")),
        rationals(0x0004, &sexagesimal(longitude)),
    ];
    if let Some(altitude) = altitude.filter(|altitude| altitude.is_finite()) {
        fields.push((0x0005, BYTE, 1, vec![u8::from(altitude < 0.0)]));
        let millimeters = (altitude.abs() * 1000.0).round() as u32;
        fields.push(rationals(0x0006, &[(millimeters, 1000)]));
    }
    // In UTC, whatever the date's own zone
    let utc = date.map(|date| Offset::UTC.to_datetime(date.timestamp()));
    if let Some(utc) = utc {
        let part = |format: &str| (utc.strftime(format).to_string().parse().unwrap_or(0), 1);
        fields.push(rationals(0x0007, &[part("%H"), part("%M"), part("%S")]));
    }
    fields.push(text(0x0012, "WGS-84"));
    if let Some(utc) = utc {
        fields.push(text(0x001d, &utc.strftime("%Y:%m:%d").to_string()));
    }
    fields
}

/// Degrees, minutes and seconds, to a ten-thousandth of a second: 3 mm
fn sexagesimal(degrees: f64) -> [(u32, u32); 3] {
    const PARTS: u64 = 10_000;
    let parts = (degrees.abs() * 3600.0 * PARTS as f64).round() as u64;
    let seconds = parts % (60 * PARTS);
    let minutes = parts / (60 * PARTS);
    [
        ((minutes / 60) as u32, 1),
        ((minutes % 60) as u32, 1),
        (seconds as u32, PARTS as u32),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken() -> Taken {
        Taken {
            date: "2016-12-03T23:30:05.250-03:30[-03:30]".parse().ok(),
            position: Some((-48.5, 7.999_999_999_9)),
            altitude: Some(-12.5),
        }
    }

    /// A JPEG of its first segments alone, with this EXIF
    fn jpeg(exif: Option<&[u8]>) -> Vec<u8> {
        let mut file = b"\xff\xd8\xff\xe0\x00\x07JFIF\0".to_vec();
        if let Some(tiff) = exif {
            file.extend([0xff, 0xe1]);
            file.extend(((2 + HEADER.len() + tiff.len()) as u16).to_be_bytes());
            file.extend(HEADER);
            file.extend(tiff);
        }
        file.extend(b"\xff\xdb\x00\x03\x00the image");
        file
    }

    #[test]
    fn an_image_gets_its_date_and_its_place_and_keeps_the_rest() {
        let file = with(&jpeg(None), &taken()).unwrap();
        assert!(file.starts_with(b"\xff\xd8\xff\xe0\x00\x07JFIF\0\xff\xe1"));
        assert!(file.ends_with(b"\xff\xdb\x00\x03\x00the image"));
        let has = |text: &[u8]| file.windows(text.len()).any(|bytes| bytes == text);
        assert!(has(b"2016:12:03 23:30:05\0") && has(b"-03:30\0") && has(b"250\0"));
        // The next day in UTC
        assert!(has(b"2016:12:04\0"));
        // It tells its own now: left as it is
        assert!(with(&file, &taken()).is_none());
    }

    #[test]
    fn the_exif_it_had_is_replaced_but_for_its_orientation() {
        let old = tiff(&Taken::default(), Some(6));
        let file = with(&jpeg(Some(&old)), &taken()).unwrap();
        let (at, end) = place(&file).unwrap();
        let read = Old::read(&file[at + 4 + HEADER.len()..end.unwrap()]);
        assert!(read.tells && read.orientation == Some(6));
        assert_eq!(file.windows(6).filter(|bytes| *bytes == HEADER).count(), 1);
        // A damaged one tells nothing, and goes
        for damaged in [&b"II"[..], b"II\x2a\0\xff\xff\xff\xff", b""] {
            assert!(with(&jpeg(Some(damaged)), &taken()).is_some());
        }
    }

    #[test]
    fn nothing_is_added_without_something_known_nor_to_another_file() {
        assert!(with(&jpeg(None), &Taken::default()).is_none());
        assert!(with(b"\x89PNG", &taken()).is_none());
        // Cut within a segment
        assert!(with(b"\xff\xd8\xff\xe0\x10\x00JF", &taken()).is_none());
    }

    #[test]
    fn degrees_round_to_the_next_minute_without_sixty_seconds() {
        assert_eq!(sexagesimal(-48.5), [(48, 1), (30, 1), (0, 10_000)]);
        assert_eq!(sexagesimal(7.999_999_999_9), [(8, 1), (0, 1), (0, 10_000)]);
    }
}
