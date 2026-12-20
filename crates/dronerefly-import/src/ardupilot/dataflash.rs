//! The DataFlash logs, in binary (`.bin`) or in text (`.log`): each record starts with the number
//! of its type, which a record `FMT` describes before, with the names of its fields and a letter
//! for the type of each.
//!
//! - A binary record starts with the bytes `A3 95`, then the number of its type: the reader looks
//!   for the next record past bytes it can't read, in a file cut or damaged.
//! - The letters `c`, `C`, `e` and `E` are integers in hundredths, `L` a coordinate in ten
//!   millionths of a degree: their values are read in the unit, as the text logs write them.
//! - The letter `a` is an array of 32 integers of 16 bits: in a binary log, a field of its own
//!   for each, `x[0]` to `x[31]`. The text logs' are not read.

use std::collections::HashMap;

const HEAD: [u8; 2] = [0xa3, 0x95];
const FMT: u8 = 128;
/// Bytes of a record `FMT`, its head included
const FMT_LENGTH: usize = 89;

/// The records of some types, by name, with the fields kept of each
pub(crate) struct Log {
    pub(crate) messages: HashMap<String, Messages>,
}

/// The records of a type, in columns
#[derive(Default)]
pub(crate) struct Messages {
    columns: HashMap<String, Column>,
    len: usize,
}

enum Column {
    Numbers(Vec<f64>),
    Texts(Vec<String>),
}

impl Messages {
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// The numbers of a field, none without that field
    pub(crate) fn numbers(&self, field: &str) -> Option<&[f64]> {
        match self.columns.get(field)? {
            Column::Numbers(numbers) => Some(numbers),
            Column::Texts(_) => None,
        }
    }

    /// The texts of a field, none without that field
    pub(crate) fn texts(&self, field: &str) -> Option<&[String]> {
        match self.columns.get(field)? {
            Column::Texts(texts) => Some(texts),
            Column::Numbers(_) => None,
        }
    }

    /// Microseconds since the autopilot started, of each record: the oldest logs count
    /// milliseconds
    pub(crate) fn times(&self) -> Option<Vec<f64>> {
        if let Some(times) = self.numbers("TimeUS") {
            return Some(times.to_vec());
        }
        let millis = self.numbers("TimeMS")?;
        Some(millis.iter().map(|ms| ms * 1000.0).collect())
    }

    fn push(&mut self, field: &str, value: Value) {
        // Its column found without a new name, but for the first record
        if !self.columns.contains_key(field) {
            self.columns.insert(field.to_owned(), value.column());
        }
        let column = self.columns.get_mut(field).expect("inserted");
        match (column, value) {
            (Column::Numbers(numbers), Value::Number(number)) => numbers.push(number),
            (Column::Texts(texts), Value::Text(text)) => texts.push(text),
            (Column::Numbers(numbers), Value::Text(text)) => {
                numbers.push(text.trim().parse().unwrap_or(f64::NAN))
            }
            (Column::Texts(texts), Value::Number(number)) => texts.push(number.to_string()),
        }
    }

    /// Fills the columns a record didn't have, so that all keep the same length
    fn close(&mut self) {
        self.len += 1;
        for column in self.columns.values_mut() {
            match column {
                Column::Numbers(numbers) => numbers.resize(self.len, f64::NAN),
                Column::Texts(texts) => texts.resize(self.len, String::new()),
            }
        }
    }
}

enum Value {
    Number(f64),
    Text(String),
}

impl Value {
    fn column(&self) -> Column {
        match self {
            Value::Number(_) => Column::Numbers(Vec::new()),
            Value::Text(_) => Column::Texts(Vec::new()),
        }
    }
}

/// The types of records to keep, each with the fields to keep of it
pub(crate) type Keep<'a> = &'a [(&'a str, &'a [&'a str])];

/// Where each kept field of a record starts, its type and its place in the format
type Kept = Vec<(usize, u8, usize)>;

struct Format {
    name: String,
    /// Bytes of a record, its head included
    length: usize,
    types: Vec<u8>,
    fields: Vec<String>,
}

impl Format {
    /// Where each kept field starts in a record, and its type, none for a format this reader
    /// can't decode
    fn kept(&self, keep: Keep) -> Option<Kept> {
        let (_, wanted) = keep.iter().find(|(name, _)| *name == self.name)?;
        let mut offset = 3;
        let mut kept = Vec::new();
        for (index, &kind) in self.types.iter().enumerate() {
            if self
                .fields
                .get(index)
                .is_some_and(|f| wanted.contains(&f.as_str()))
            {
                kept.push((offset, kind, index));
            }
            offset += size(kind)?;
        }
        (offset == self.length).then_some(kept)
    }
}

/// Bytes of a value of a type
fn size(kind: u8) -> Option<usize> {
    Some(match kind {
        b'b' | b'B' | b'M' => 1,
        b'h' | b'H' | b'c' | b'C' => 2,
        b'i' | b'I' | b'f' | b'e' | b'E' | b'L' | b'n' => 4,
        b'd' | b'q' | b'Q' => 8,
        b'N' => 16,
        b'Z' | b'a' => 64,
        _ => return None,
    })
}

fn decode(kind: u8, bytes: &[u8]) -> Value {
    let array = |n: usize| -> [u8; 8] {
        let mut array = [0; 8];
        array[..n].copy_from_slice(&bytes[..n]);
        array
    };
    let number = match kind {
        b'b' => bytes[0] as i8 as f64,
        b'B' | b'M' => bytes[0] as f64,
        b'h' => i16::from_le_bytes([bytes[0], bytes[1]]) as f64,
        b'H' => u16::from_le_bytes([bytes[0], bytes[1]]) as f64,
        b'c' => i16::from_le_bytes([bytes[0], bytes[1]]) as f64 / 100.0,
        b'C' => u16::from_le_bytes([bytes[0], bytes[1]]) as f64 / 100.0,
        b'i' => i32::from_le_bytes(bytes[..4].try_into().unwrap()) as f64,
        b'I' => u32::from_le_bytes(bytes[..4].try_into().unwrap()) as f64,
        b'e' => i32::from_le_bytes(bytes[..4].try_into().unwrap()) as f64 / 100.0,
        b'E' => u32::from_le_bytes(bytes[..4].try_into().unwrap()) as f64 / 100.0,
        b'L' => i32::from_le_bytes(bytes[..4].try_into().unwrap()) as f64 / 1e7,
        b'f' => f32::from_le_bytes(bytes[..4].try_into().unwrap()) as f64,
        b'd' => f64::from_le_bytes(array(8)),
        b'q' => i64::from_le_bytes(array(8)) as f64,
        b'Q' => u64::from_le_bytes(array(8)) as f64,
        b'n' | b'N' | b'Z' => return Value::Text(text(&bytes[..size(kind).unwrap()])),
        _ => f64::NAN,
    };
    Value::Number(number)
}

/// A text of a fixed size, which a zero ends before
fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_owned()
}

/// Whether a file starts as a binary log
pub(crate) fn is_binary(head: &[u8]) -> bool {
    head.starts_with(&[HEAD[0], HEAD[1], FMT])
}

/// Whether a file starts as a text log
pub(crate) fn is_text(head: &[u8]) -> bool {
    let head = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
    let start = head.iter().position(|b| !b.is_ascii_whitespace());
    start.is_some_and(|start| head[start..].starts_with(b"FMT,"))
}

/// The records kept of a binary log
pub(crate) fn read_binary(bytes: &[u8], keep: Keep) -> Log {
    let mut formats: HashMap<u8, (Format, Option<Kept>)> = HashMap::new();
    let mut messages: HashMap<String, Messages> = HashMap::new();
    // The names of the integers of the arrays, `x[0]` to `x[31]`, made once each
    let mut arrays: HashMap<String, Vec<String>> = HashMap::new();
    let mut at = 0;
    while at + 3 <= bytes.len() {
        if bytes[at..at + 2] != HEAD {
            at += 1;
            continue;
        }
        let kind = bytes[at + 2];
        if kind == FMT {
            let Some(record) = bytes.get(at..at + FMT_LENGTH) else {
                break;
            };
            if let Some((number, format)) = read_format(record).filter(|(_, f)| f.length >= 3) {
                let kept = format.kept(keep);
                formats.insert(number, (format, kept));
                at += FMT_LENGTH;
                continue;
            }
            at += 1;
            continue;
        }
        let Some((format, kept)) = formats.get(&kind) else {
            at += 1;
            continue;
        };
        let end = at + format.length;
        let Some(record) = bytes.get(at..end) else {
            break;
        };
        // Bytes that only look like a record, in a damaged part: the next one must follow
        let next = bytes.get(end..end + 2);
        if next.is_some_and(|next| next != HEAD) && !rest_is_blank(&bytes[end..]) {
            at += 1;
            continue;
        }
        if let Some(kept) = kept {
            let messages = messages.entry(format.name.clone()).or_default();
            for &(offset, kind, field) in kept {
                if kind == b'a' {
                    let name = &format.fields[field];
                    let names = arrays
                        .entry(name.clone())
                        .or_insert_with(|| (0..32).map(|i| format!("{name}[{i}]")).collect());
                    let (pairs, _) = record[offset..offset + 64].as_chunks::<2>();
                    for (pair, name) in pairs.iter().zip(names.iter()) {
                        let value = f64::from(i16::from_le_bytes(*pair));
                        messages.push(name, Value::Number(value));
                    }
                    continue;
                }
                let value = decode(kind, &record[offset..]);
                messages.push(&format.fields[field], value);
            }
            messages.close();
        }
        at = end;
    }
    Log { messages }
}

/// Whether what is left is the blank of a card: zeros or ones, where the log stopped
fn rest_is_blank(rest: &[u8]) -> bool {
    let rest = &rest[..rest.len().min(64)];
    rest.iter().all(|b| *b == 0) || rest.iter().all(|b| *b == 0xff)
}

/// The number of the type a record `FMT` describes, and its format
fn read_format(record: &[u8]) -> Option<(u8, Format)> {
    let name = text(&record[5..9]);
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let fields = text(&record[25..89]);
    let format = Format {
        name,
        length: record[4] as usize,
        types: text(&record[9..25]).into_bytes(),
        fields: fields.split(',').map(|f| f.trim().to_owned()).collect(),
    };
    Some((record[3], format))
}

/// The records kept of a text log: a line per record, its name then its values after commas,
/// already in their units
pub(crate) fn read_text(bytes: &[u8], keep: Keep) -> Log {
    let text = String::from_utf8_lossy(bytes);
    let mut formats: HashMap<String, Vec<String>> = HashMap::new();
    let mut messages: HashMap<String, Messages> = HashMap::new();
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(',') else {
            continue;
        };
        let name = name.trim();
        if name == "FMT" {
            // FMT, number, length, name, types, then the names of the fields
            let parts: Vec<_> = rest.split(',').map(str::trim).collect();
            if let (Some(name), Some(fields)) = (parts.get(2), parts.get(4..)) {
                let fields = fields.iter().filter(|f| !f.is_empty());
                formats.insert(
                    (*name).to_owned(),
                    fields.map(|f| (*f).to_owned()).collect(),
                );
            }
            continue;
        }
        let Some((_, wanted)) = keep.iter().find(|(kept, _)| *kept == name) else {
            continue;
        };
        let Some(fields) = formats.get(name) else {
            continue;
        };
        let messages = messages.entry(name.to_owned()).or_default();
        // The last field, a text, can hold commas
        for (field, value) in fields.iter().zip(rest.splitn(fields.len(), ',')) {
            if !wanted.contains(&field.as_str()) {
                continue;
            }
            let value = value.trim();
            let value = match value.parse::<f64>() {
                Ok(number) => Value::Number(number),
                Err(_) => Value::Text(value.to_owned()),
            };
            messages.push(field, value);
        }
        messages.close();
    }
    Log { messages }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A record `FMT`
    pub(crate) fn format(number: u8, name: &str, types: &str, fields: &str) -> Vec<u8> {
        let length = 3 + types.bytes().map(|kind| size(kind).unwrap()).sum::<usize>();
        let mut record = vec![HEAD[0], HEAD[1], FMT, number, length as u8];
        let mut fixed = |text: &str, size: usize| {
            let mut bytes = text.as_bytes().to_vec();
            bytes.resize(size, 0);
            record.extend(bytes);
        };
        fixed(name, 4);
        fixed(types, 16);
        fixed(fields, 64);
        record
    }

    /// A value as a field of a type holds it
    pub(crate) fn field(kind: u8, value: f64) -> Vec<u8> {
        match kind {
            b'B' | b'M' => vec![value as u8],
            b'b' => vec![value as i8 as u8],
            b'h' => (value as i16).to_le_bytes().to_vec(),
            b'H' => (value as u16).to_le_bytes().to_vec(),
            b'c' => ((value * 100.0).round() as i16).to_le_bytes().to_vec(),
            b'C' => ((value * 100.0).round() as u16).to_le_bytes().to_vec(),
            b'i' => (value as i32).to_le_bytes().to_vec(),
            b'I' => (value as u32).to_le_bytes().to_vec(),
            b'e' => ((value * 100.0).round() as i32).to_le_bytes().to_vec(),
            b'E' => ((value * 100.0).round() as u32).to_le_bytes().to_vec(),
            b'L' => ((value * 1e7).round() as i32).to_le_bytes().to_vec(),
            b'f' => (value as f32).to_le_bytes().to_vec(),
            b'd' => value.to_le_bytes().to_vec(),
            b'q' => (value as i64).to_le_bytes().to_vec(),
            b'Q' => (value as u64).to_le_bytes().to_vec(),
            _ => panic!("no number of type {}", kind as char),
        }
    }

    /// A record of numbers and of one text, last
    pub(crate) fn record(number: u8, types: &str, values: &[f64], text: Option<&str>) -> Vec<u8> {
        let mut record = vec![HEAD[0], HEAD[1], number];
        for (kind, value) in types.bytes().zip(values) {
            record.extend(field(kind, *value));
        }
        if let (Some(text), Some(kind)) = (text, types.bytes().last()) {
            let mut bytes = text.as_bytes().to_vec();
            bytes.resize(size(kind).unwrap(), 0);
            record.extend(bytes);
        }
        record
    }

    const ALL: Keep = &[
        ("GPS", &["TimeUS", "Lat", "Alt", "Spd"]),
        ("MSG", &["TimeUS", "Message"]),
    ];

    fn binary() -> Vec<u8> {
        let mut log = format(130, "GPS", "QLeC", "TimeUS,Lat,Alt,Spd");
        log.extend(format(131, "MSG", "QZ", "TimeUS,Message"));
        log.extend(record(130, "QLeC", &[1000.0, 48.8566, 35.5, 1.25], None));
        log.extend(record(131, "QZ", &[1500.0], Some("ArduCopter V4.6.3")));
        log.extend(record(130, "QLeC", &[2000.0, -33.5, 12.0, 0.5], None));
        log
    }

    #[test]
    fn the_values_are_read_in_their_units() {
        let log = read_binary(&binary(), ALL);
        let gps = &log.messages["GPS"];

        assert_eq!(gps.len(), 2);
        assert_eq!(gps.times().unwrap(), [1000.0, 2000.0]);
        assert_eq!(gps.numbers("Lat").unwrap(), [48.8566, -33.5]);
        assert_eq!(gps.numbers("Alt").unwrap(), [35.5, 12.0]);
        assert_eq!(gps.numbers("Spd").unwrap(), [1.25, 0.5]);
        assert_eq!(
            log.messages["MSG"].texts("Message").unwrap(),
            ["ArduCopter V4.6.3"]
        );
    }

    #[test]
    fn damaged_bytes_and_a_cut_record_are_passed() {
        let mut log = binary();
        let cut = log.len();
        // Garbage that starts like a record, then a record cut where the file ends
        log.splice(cut..cut, [HEAD[0], HEAD[1], 130, 1, 2, 3]);
        log.extend(&record(130, "QLeC", &[3000.0, 1.0, 1.0, 1.0], None)[..10]);

        let log = read_binary(&log, ALL);

        assert_eq!(log.messages["GPS"].times().unwrap(), [1000.0, 2000.0]);
    }

    #[test]
    fn a_text_log_reads_as_the_binary_one() {
        let text = "FMT, 130, 23, GPS, QLeC, TimeUS,Lat,Alt,Spd\n\
                    FMT, 131, 75, MSG, QZ, TimeUS,Message\n\
                    GPS, 1000, 48.8566, 35.5, 1.25\n\
                    MSG, 1500, Battery 1 is low, 10.5V used\n\
                    GPS, 2000, -33.5, 12, 0.5\n";

        let log = read_text(text.as_bytes(), ALL);

        let gps = &log.messages["GPS"];
        assert_eq!(gps.numbers("Lat").unwrap(), [48.8566, -33.5]);
        assert_eq!(gps.numbers("Spd").unwrap(), [1.25, 0.5]);
        let messages = log.messages["MSG"].texts("Message").unwrap();
        assert_eq!(messages, ["Battery 1 is low, 10.5V used"]);
        assert!(is_text(text.as_bytes()) && !is_binary(text.as_bytes()));
        assert!(is_binary(&binary()) && !is_text(&binary()));
    }
}
