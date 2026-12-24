//! The ULog files (`.ulg`): the log describes its own records. A format names the fields of a
//! topic and their types, a subscription gives a topic a number, and each record starts with that
//! number.
//!
//! - A message starts with its size and the letter of its type. Past a damaged one, the reader
//!   goes on from the next mark the autopilot writes for that purpose.
//! - A field can be an array or another format: each number is a column of its own, named
//!   `q[0]` or `esc[1].esc_rpm`.
//! - A topic can have several instances, one per sensor or battery.
//! - The autopilot can add data at the end of a log once closed, after a crash for example: the
//!   log tells where they start.

use std::collections::{BTreeMap, HashMap};

const MAGIC: [u8; 7] = [b'U', b'L', b'o', b'g', 0x01, 0x12, 0x35];
/// The start of a log encrypted with the key of its owner
const ENCRYPTED: &[u8] = b"ULogEnc";
/// Bytes before the first message: the magic ones, the version, the time of the start
const HEADER: usize = 16;
/// A message of synchronization, whole
const SYNC: [u8; 11] = [8, 0, b'S', 0x2f, 0x73, 0x13, 0x20, 0x25, 0x0c, 0xbb, 0x12];
/// The types of messages there are
const TYPES: &[u8] = b"BFIMPQARDLCSO";
/// How deep formats can hold others
const DEPTH: usize = 8;
/// The most bytes of a record: its size is told in 16 bits
const MAX_RECORD: usize = u16::MAX as usize;

/// The topics to keep, each with its fields to keep, arrays and formats whole
pub(crate) type Keep<'a> = &'a [(&'a str, &'a [&'a str])];

#[derive(Default)]
pub(crate) struct Log {
    /// The records of each topic, by its name and its instance
    pub(crate) topics: BTreeMap<(String, u8), Topic>,
    /// What the log says of the autopilot, by its name
    pub(crate) texts: HashMap<String, String>,
    pub(crate) numbers: HashMap<String, f64>,
    /// The values of each parameter and when they were set, in microseconds: 0 for those set
    /// before the log
    pub(crate) parameters: HashMap<String, Vec<(f64, f64)>>,
    pub(crate) messages: Vec<Message>,
}

/// A text of the autopilot
pub(crate) struct Message {
    /// Microseconds since the autopilot started
    pub(crate) micros: f64,
    /// From 0, an emergency, to 7, for debugging
    pub(crate) level: u8,
    pub(crate) text: String,
}

/// The records of an instance of a topic, in columns
#[derive(Default)]
pub(crate) struct Topic {
    columns: Vec<(String, Vec<f64>)>,
    len: usize,
}

impl Topic {
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// The numbers of a field, none without that field
    pub(crate) fn numbers(&self, field: &str) -> Option<&[f64]> {
        let column = self.columns.iter().find(|(name, _)| name == field);
        column.map(|(_, values)| values.as_slice())
    }

    /// The place of a column, added when it is new
    fn column(&mut self, name: &str) -> usize {
        let place = self.columns.iter().position(|(column, _)| column == name);
        place.unwrap_or_else(|| {
            let missing = vec![f64::NAN; self.len];
            self.columns.push((name.to_owned(), missing));
            self.columns.len() - 1
        })
    }
}

#[derive(Clone, Copy)]
enum Kind {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
}

impl Kind {
    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "int8_t" => Kind::I8,
            "uint8_t" | "bool" | "char" => Kind::U8,
            "int16_t" => Kind::I16,
            "uint16_t" => Kind::U16,
            "int32_t" => Kind::I32,
            "uint32_t" => Kind::U32,
            "int64_t" => Kind::I64,
            "uint64_t" => Kind::U64,
            "float" => Kind::F32,
            "double" => Kind::F64,
            _ => return None,
        })
    }

    fn size(self) -> usize {
        match self {
            Kind::I8 | Kind::U8 => 1,
            Kind::I16 | Kind::U16 => 2,
            Kind::I32 | Kind::U32 | Kind::F32 => 4,
            Kind::I64 | Kind::U64 | Kind::F64 => 8,
        }
    }

    /// The number at a place, NaN past the end: the bytes that fill a record aren't written
    fn read(self, bytes: &[u8], at: usize) -> f64 {
        fn array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
            bytes.get(at..at + N)?.try_into().ok()
        }
        let number = match self {
            Kind::I8 => array(bytes, at).map(|b| f64::from(i8::from_le_bytes(b))),
            Kind::U8 => array(bytes, at).map(|b| f64::from(u8::from_le_bytes(b))),
            Kind::I16 => array(bytes, at).map(|b| f64::from(i16::from_le_bytes(b))),
            Kind::U16 => array(bytes, at).map(|b| f64::from(u16::from_le_bytes(b))),
            Kind::I32 => array(bytes, at).map(|b| f64::from(i32::from_le_bytes(b))),
            Kind::U32 => array(bytes, at).map(|b| f64::from(u32::from_le_bytes(b))),
            Kind::I64 => array(bytes, at).map(|b| i64::from_le_bytes(b) as f64),
            Kind::U64 => array(bytes, at).map(|b| u64::from_le_bytes(b) as f64),
            Kind::F32 => array(bytes, at).map(|b| f64::from(f32::from_le_bytes(b))),
            Kind::F64 => array(bytes, at).map(f64::from_le_bytes),
        };
        number.unwrap_or(f64::NAN)
    }
}

/// A type as the formats write it: "float[4]" is four times a "float"
fn array(kind: &str) -> Option<(&str, Option<usize>)> {
    match kind.split_once('[') {
        Some((kind, count)) => Some((kind, Some(count.strip_suffix(']')?.parse().ok()?))),
        None => Some((kind, None)),
    }
}

/// The fields of each format, their type then their name
type Formats = HashMap<String, Vec<(String, String)>>;

/// Where a number is in a record
struct Field {
    name: String,
    at: usize,
    kind: Kind,
}

/// The numbers of a format in a record that starts at `at`, those of the fields `wanted` keeps,
/// and where the record ends; none for a format that isn't whole
fn layout(
    formats: &Formats,
    format: &str,
    wanted: &dyn Fn(&str) -> bool,
    prefix: &str,
    at: usize,
    depth: usize,
    fields: &mut Vec<Field>,
) -> Option<usize> {
    if depth > DEPTH {
        return None;
    }
    let mut at = at;
    for (kind, name) in formats.get(format)? {
        let (kind, count) = array(kind)?;
        let kept = wanted(name);
        for i in 0..count.unwrap_or(1) {
            let name = match count {
                Some(_) => format!("{prefix}{name}[{i}]"),
                None => format!("{prefix}{name}"),
            };
            match Kind::of(kind) {
                Some(kind) => {
                    if kept {
                        fields.push(Field { name, at, kind });
                    }
                    at += kind.size();
                }
                None => {
                    let within = |_: &str| kept;
                    let prefix = format!("{name}.");
                    at = layout(formats, kind, &within, &prefix, at, depth + 1, fields)?;
                }
            }
            if at > MAX_RECORD {
                return None;
            }
        }
    }
    Some(at)
}

/// A topic the log records, by the number of its subscription
struct Subscription {
    topic: (String, u8),
    /// The place, the type and the column of each number kept
    fields: Vec<(usize, Kind, usize)>,
}

pub(crate) fn is_ulog(bytes: &[u8]) -> bool {
    bytes.starts_with(&MAGIC)
}

pub(crate) fn is_encrypted(bytes: &[u8]) -> bool {
    bytes.starts_with(ENCRYPTED)
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.trim_end_matches('\0').to_owned()
}

struct Reader<'a> {
    keep: Keep<'a>,
    formats: Formats,
    subscriptions: HashMap<u16, Subscription>,
    /// The time of the last record, in microseconds: when a parameter changes isn't told
    now: f64,
    /// Where the data added once the log was closed start
    appended: Vec<usize>,
    log: Log,
}

/// Reads the topics to keep of a log
pub(crate) fn read(bytes: &[u8], keep: Keep) -> Result<Log, String> {
    let mut reader = Reader {
        keep,
        formats: HashMap::new(),
        subscriptions: HashMap::new(),
        now: 0.0,
        appended: Vec::new(),
        log: Log::default(),
    };
    // The first message tells whether data were added
    if let Some(flags) = message(bytes, HEADER, bytes.len()).filter(|(kind, _)| *kind == b'B') {
        reader.flags(flags.1)?;
    }
    let mut starts = vec![HEADER];
    starts.extend(reader.appended.iter().copied());
    starts.retain(|start| *start <= bytes.len());
    starts.sort_unstable();
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(bytes.len());
        reader.section(bytes, start, end);
    }
    Ok(reader.log)
}

/// The type and the content of the message at a place, none when it isn't one that ends in time
fn message(bytes: &[u8], at: usize, end: usize) -> Option<(u8, &[u8])> {
    let size = usize::from(u16_at(bytes, at)?);
    let kind = *bytes.get(at + 2)?;
    let stop = at + 3 + size;
    (TYPES.contains(&kind) && stop <= end).then(|| (kind, &bytes[at + 3..stop]))
}

impl Reader<'_> {
    fn section(&mut self, bytes: &[u8], start: usize, end: usize) {
        let mut at = start;
        while at < end {
            match message(bytes, at, end) {
                Some((kind, content)) => {
                    // A message that can't be read is left out, the next ones aren't
                    let _ = self.message(kind, content);
                    at += 3 + content.len();
                }
                None => {
                    let rest = &bytes[at + 1..end];
                    let next = rest.windows(SYNC.len()).position(|bytes| bytes == SYNC);
                    match next {
                        Some(next) => at += 1 + next,
                        None => return,
                    }
                }
            }
        }
    }

    fn message(&mut self, kind: u8, content: &[u8]) -> Option<()> {
        match kind {
            b'F' => self.format(content),
            b'I' => self.information(content),
            b'P' => self.parameter(content),
            b'A' => self.subscribe(content),
            b'D' => self.record(content),
            b'L' => self.text(*content.first()?, content.get(1..)?),
            // With a number for who says it
            b'C' => self.text(*content.first()?, content.get(3..)?),
            _ => Some(()),
        }
    }

    fn flags(&mut self, content: &[u8]) -> Result<(), String> {
        let incompatible = content.get(8..16).unwrap_or_default();
        let known = |(i, flags): (usize, &u8)| *flags & !u8::from(i == 0) == 0;
        if !incompatible.iter().enumerate().all(known) {
            return Err("the log is in a newer version of its format".to_owned());
        }
        if incompatible.first().is_some_and(|flags| flags & 1 != 0) {
            let offsets = [16, 24, 32].map(|at| Kind::U64.read(content, at));
            let offsets = offsets.into_iter().filter(|offset| offset.is_finite());
            let offsets = offsets.map(|offset| offset as usize);
            self.appended = offsets.filter(|offset| *offset > HEADER).collect();
        }
        Ok(())
    }

    fn format(&mut self, content: &[u8]) -> Option<()> {
        let text = text(content);
        let (name, fields) = text.split_once(':')?;
        let fields = fields.split(';').filter_map(|field| {
            let (kind, name) = field.trim().split_once(' ')?;
            Some((kind.to_owned(), name.trim().to_owned()))
        });
        self.formats.insert(name.to_owned(), fields.collect());
        Some(())
    }

    /// The type, the name and the value of a pair
    fn pair(content: &[u8]) -> Option<(String, String, &[u8])> {
        let size = usize::from(*content.first()?);
        let key = text(content.get(1..1 + size)?);
        let (kind, name) = key.split_once(' ')?;
        Some((kind.to_owned(), name.to_owned(), &content[1 + size..]))
    }

    fn information(&mut self, content: &[u8]) -> Option<()> {
        let (kind, name, value) = Self::pair(content)?;
        match array(&kind)? {
            ("char", Some(_)) => {
                self.log.texts.insert(name, text(value));
            }
            (kind, None) => {
                let number = Kind::of(kind)?.read(value, 0);
                self.log.numbers.insert(name, number);
            }
            _ => {}
        }
        Some(())
    }

    fn parameter(&mut self, content: &[u8]) -> Option<()> {
        let (kind, name, value) = Self::pair(content)?;
        let value = Kind::of(&kind)?.read(value, 0);
        let values = self.log.parameters.entry(name).or_default();
        values.push((self.now, value));
        Some(())
    }

    fn subscribe(&mut self, content: &[u8]) -> Option<()> {
        let instance = *content.first()?;
        let number = u16_at(content, 1)?;
        let name = text(content.get(3..)?);
        // A number given again is another topic's
        self.subscriptions.remove(&number);
        let (_, wanted) = self.keep.iter().find(|(topic, _)| *topic == name)?;
        let wanted = |field: &str| field == "timestamp" || wanted.contains(&field);
        let mut fields = Vec::new();
        layout(&self.formats, &name, &wanted, "", 0, 0, &mut fields)?;
        let key = (name, instance);
        let topic = self.log.topics.entry(key.clone()).or_default();
        let fields = fields
            .into_iter()
            .map(|field| (field.at, field.kind, topic.column(&field.name)))
            .collect();
        let subscription = Subscription { topic: key, fields };
        self.subscriptions.insert(number, subscription);
        Some(())
    }

    fn record(&mut self, content: &[u8]) -> Option<()> {
        let subscription = self.subscriptions.get(&u16_at(content, 0)?)?;
        let content = &content[2..];
        let topic = self.log.topics.get_mut(&subscription.topic)?;
        for (at, kind, column) in &subscription.fields {
            topic.columns[*column].1.push(kind.read(content, *at));
        }
        topic.len += 1;
        for (_, column) in &mut topic.columns {
            column.resize(topic.len, f64::NAN);
        }
        let time = topic.numbers("timestamp")?.last().copied()?;
        self.now = self.now.max(time);
        Some(())
    }

    fn text(&mut self, level: u8, content: &[u8]) -> Option<()> {
        self.log.messages.push(Message {
            micros: Kind::U64.read(content.get(..8)?, 0),
            // Written as a digit
            level: level.checked_sub(b'0').unwrap_or(level),
            text: text(&content[8..]),
        });
        Some(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn header() -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.push(1);
        bytes.extend(0u64.to_le_bytes());
        bytes
    }

    pub(crate) fn write(kind: u8, content: &[u8]) -> Vec<u8> {
        let mut bytes = (content.len() as u16).to_le_bytes().to_vec();
        bytes.push(kind);
        bytes.extend(content);
        bytes
    }

    /// The format of a topic and its subscription
    pub(crate) fn topic(number: u16, name: &str, instance: u8, fields: &str) -> Vec<u8> {
        let mut bytes = write(
            b'F',
            format!("{name}:uint64_t timestamp;{fields}").as_bytes(),
        );
        bytes.extend(subscription(number, name, instance));
        bytes
    }

    pub(crate) fn subscription(number: u16, name: &str, instance: u8) -> Vec<u8> {
        let mut content = vec![instance];
        content.extend(number.to_le_bytes());
        content.extend(name.as_bytes());
        write(b'A', &content)
    }

    /// A record of a topic: its time in seconds, then its values, each in the type of its field
    pub(crate) fn record(number: u16, seconds: f64, values: &[Value]) -> Vec<u8> {
        let mut content = number.to_le_bytes().to_vec();
        content.extend(((seconds * 1e6).round() as u64).to_le_bytes());
        for value in values {
            match value {
                Value::Byte(v) => content.push(*v),
                Value::Int(v) => content.extend(v.to_le_bytes()),
                Value::Long(v) => content.extend(v.to_le_bytes()),
                Value::Float(v) => content.extend(v.to_le_bytes()),
                Value::Double(v) => content.extend(v.to_le_bytes()),
            }
        }
        write(b'D', &content)
    }

    pub(crate) enum Value {
        Byte(u8),
        Int(i32),
        Long(u64),
        Float(f32),
        Double(f64),
    }

    pub(crate) fn pair(kind: u8, key: &str, value: &[u8]) -> Vec<u8> {
        let mut content = vec![key.len() as u8];
        content.extend(key.as_bytes());
        content.extend(value);
        write(kind, &content)
    }

    const KEEP: Keep = &[("a", &["q", "n"]), ("b", &["v"])];

    fn log() -> Vec<u8> {
        let mut bytes = header();
        bytes.extend(write(b'F', b"part:float x;uint8_t[2] _padding0;int16_t y;"));
        bytes.extend(topic(3, "a", 0, "uint8_t unread;float[2] q;part[2] n;"));
        bytes.extend(topic(4, "b", 1, "double v;uint8_t[4] _padding0;"));
        bytes
    }

    #[test]
    fn arrays_and_formats_within_another_have_a_column_for_each_number() {
        let mut bytes = log();
        let mut content = 3u16.to_le_bytes().to_vec();
        content.extend(5u64.to_le_bytes());
        content.push(9);
        content.extend(1.5f32.to_le_bytes());
        content.extend(2.5f32.to_le_bytes());
        for (x, y) in [(3.5f32, -4i16), (4.5, -5)] {
            content.extend(x.to_le_bytes());
            content.extend([0, 0]);
            content.extend(y.to_le_bytes());
        }
        bytes.extend(write(b'D', &content));
        bytes.extend(record(4, 1.0, &[Value::Double(48.123_456_789)]));
        let log = read(&bytes, KEEP).unwrap();
        let a = &log.topics[&("a".to_owned(), 0)];
        assert_eq!(a.numbers("timestamp"), Some(&[5.0][..]));
        assert_eq!(a.numbers("q[1]"), Some(&[2.5][..]));
        assert_eq!(a.numbers("n[1].x"), Some(&[4.5][..]));
        assert_eq!(a.numbers("n[1].y"), Some(&[-5.0][..]));
        assert_eq!(a.numbers("unread"), None);
        // Without the bytes that fill the record
        let b = &log.topics[&("b".to_owned(), 1)];
        assert_eq!(b.numbers("v"), Some(&[48.123_456_789][..]));
    }

    #[test]
    fn the_reader_goes_on_past_damaged_bytes_and_a_cut_end() {
        let mut bytes = log();
        bytes.extend(record(4, 1.0, &[Value::Double(1.0)]));
        bytes.extend([0xff, 0xff, 0xff, 0x01, 0x02]);
        bytes.extend(SYNC);
        bytes.extend(record(4, 2.0, &[Value::Double(2.0)]));
        let whole = bytes.len();
        bytes.extend(record(4, 3.0, &[Value::Double(3.0)]));
        for end in [whole, whole + 1, bytes.len() - 1] {
            let log = read(&bytes[..end], KEEP).unwrap();
            let b = &log.topics[&("b".to_owned(), 1)];
            assert_eq!(b.numbers("v"), Some(&[1.0, 2.0][..]));
        }
    }

    #[test]
    fn data_added_after_the_end_are_read_and_unknown_changes_refused() {
        let log = |incompatible: u8, offset: u64| {
            let mut flags = vec![0; 8];
            flags.push(incompatible);
            flags.extend([0; 7]);
            flags.extend(offset.to_le_bytes());
            flags.extend([0; 16]);
            let mut bytes = header();
            bytes.extend(write(b'B', &flags));
            bytes.extend(&log()[HEADER..]);
            bytes.extend(record(4, 1.0, &[Value::Double(1.0)]));
            // Cut in the middle of a record
            bytes.extend(&record(4, 2.0, &[Value::Double(2.0)])[..9]);
            let at = bytes.len() as u64;
            bytes.extend(record(4, 3.0, &[Value::Double(3.0)]));
            (bytes, at)
        };
        let (_, at) = log(1, 0);
        let read_b = |bytes: &[u8]| {
            let log = read(bytes, KEEP).unwrap();
            log.topics[&("b".to_owned(), 1)]
                .numbers("v")
                .unwrap()
                .to_vec()
        };
        assert_eq!(read_b(&log(1, at).0), [1.0, 3.0]);
        assert!(read(&log(2, 0).0, KEEP).is_err());
    }

    #[test]
    fn a_format_that_holds_itself_is_left_out() {
        let mut bytes = header();
        bytes.extend(topic(1, "a", 0, "a[2] q;"));
        bytes.extend(record(1, 1.0, &[Value::Float(1.0)]));
        assert!(read(&bytes, KEEP).unwrap().topics.is_empty());
    }

    #[test]
    fn a_parameter_changes_at_the_last_record() {
        let mut bytes = header();
        bytes.extend(pair(b'P', "float ALT", &30f32.to_le_bytes()));
        bytes.extend(&log()[HEADER..]);
        bytes.extend(record(4, 2.0, &[Value::Double(1.0)]));
        bytes.extend(pair(b'P', "float ALT", &50f32.to_le_bytes()));
        bytes.extend(pair(b'I', "char[3] sys_name", b"PX4"));
        bytes.extend(write(
            b'L',
            &[&b"4"[..], &7u64.to_le_bytes(), b"Hello"].concat(),
        ));
        let log = read(&bytes, KEEP).unwrap();
        assert_eq!(log.parameters["ALT"], [(0.0, 30.0), (2e6, 50.0)]);
        assert_eq!(log.texts["sys_name"], "PX4");
        let message = &log.messages[0];
        assert_eq!((message.level, message.text.as_str()), (4, "Hello"));
    }
}
