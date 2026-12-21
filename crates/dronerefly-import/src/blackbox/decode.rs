//! The Blackbox format: a file holds one log for each time the flight controller was armed, each
//! made of a header of text lines `H name:value`, then of frames, each a letter and its values.
//!
//! - The main frames come hundreds of times a second: an `I` frame holds its values, a `P` frame
//!   only their difference with what the frames before predict. The header tells, field by
//!   field, how each value is predicted and how its difference is written.
//! - The GPS's frames (`G`) are relative to its home (`H`), the slow frames (`S`) hold the modes
//!   and come when they change, the event frames (`E`) tell the disarming, the end of the log.
//! - Nothing tells where a frame ends: a frame is good when the next byte starts one, else the
//!   reader looks past the byte it started from, as in a log cut or damaged. A `P` frame needs
//!   the frames before it: after a bad one, the reader waits for the next `I` frame.

use std::collections::HashMap;

/// The first line of each log of a file
const START: &[u8] = b"H Product:Blackbox flight data recorder by Nicholas Sherlock\n";
/// The longest a frame is: one longer is damaged
const LONGEST_FRAME: usize = 256;
/// Microseconds between two main frames beyond which one of them is damaged
const LONGEST_JUMP: i64 = 10_000_000;

/// How the values of a type of frame are written
#[derive(Debug, Clone, Default)]
pub(crate) struct Fields {
    pub(crate) names: Vec<String>,
    signed: Vec<bool>,
    predictors: Vec<u8>,
    encodings: Vec<u8>,
}

impl Fields {
    pub(crate) fn index(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    fn complete(&self) -> bool {
        let n = self.names.len();
        n > 0 && self.signed.len() == n && self.predictors.len() == n && self.encodings.len() == n
    }
}

/// A log's header: its lines by name, and how its frames are written
#[derive(Debug, Clone, Default)]
pub(crate) struct Header {
    pub(crate) lines: HashMap<String, String>,
    pub(crate) main: Fields,
    /// The predictors and the encodings of the `P` frames, which have the names of the `I`
    inter: Fields,
    pub(crate) gps: Fields,
    pub(crate) home: Fields,
    pub(crate) slow: Fields,
}

impl Header {
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.lines.get(name).map(String::as_str)
    }

    fn number(&self, name: &str) -> i64 {
        self.get(name)
            .and_then(|v| v.split(',').next()?.trim().parse().ok())
            .unwrap_or(0)
    }
}

/// An event of the flight controller
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Event {
    /// Disarmed, for a reason of its own
    Disarm(u32),
    /// Its modes changed: those on, those before
    FlightMode(u32, u32),
    /// A setting changed in flight from the sticks or a switch: the number of the setting, as the
    /// firmware numbers it, and its new value
    Adjustment(u8, f64),
    /// It logs again, past a pause: the frames before are no longer predictions
    Resume,
    /// The end of the log
    End,
    /// Something else, not read
    Other(u8),
}

/// A frame of the log, its values in the order of its fields
#[derive(Debug)]
pub(crate) enum Frame<'f> {
    Main(&'f [i64]),
    Gps(&'f [i64]),
    Home(&'f [i64]),
    Slow(&'f [i64]),
    Event(Event),
}

/// One log of a file: its header, and where its frames are
pub(crate) struct Session<'a> {
    pub(crate) header: Header,
    data: &'a [u8],
}

/// Whether a file starts as a Blackbox log
pub(crate) fn is_blackbox(head: &[u8]) -> bool {
    head.starts_with(START)
}

/// The logs of a file, in their order
pub(crate) fn sessions(bytes: &[u8]) -> Vec<Session<'_>> {
    let starts: Vec<usize> = memchr_all(bytes, START);
    let ends = starts.iter().skip(1).copied().chain([bytes.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(&start, end)| {
            let (header, data) = read_header(&bytes[start..end]);
            Session { header, data }
        })
        .collect()
}

fn memchr_all(bytes: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = bytes[from..]
        .windows(needle.len())
        .position(|window| window == needle)
    {
        found.push(from + at);
        from += at + needle.len();
    }
    found
}

/// The header of a log, and its frames after it
fn read_header(bytes: &[u8]) -> (Header, &[u8]) {
    let mut header = Header::default();
    let mut at = 0;
    while bytes[at..].starts_with(b"H ") {
        let end = bytes[at..]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(bytes.len(), |end| at + end);
        let line = String::from_utf8_lossy(&bytes[at + 2..end]);
        if let Some((name, value)) = line.split_once(':') {
            header
                .lines
                .insert(name.to_owned(), value.trim_end().to_owned());
        }
        at = (end + 1).min(bytes.len());
    }
    for (letter, fields) in [
        ("I", &mut header.main),
        ("P", &mut header.inter),
        ("G", &mut header.gps),
        ("H", &mut header.home),
        ("S", &mut header.slow),
    ] {
        let line = |what: &str| header.lines.get(&format!("Field {letter} {what}"));
        let numbers = |what: &str| -> Vec<u8> {
            line(what).map_or_else(Vec::new, |v| {
                v.split(',').filter_map(|n| n.trim().parse().ok()).collect()
            })
        };
        fields.names = line("name").map_or_else(Vec::new, |v| {
            v.split(',').map(|n| n.trim().to_owned()).collect()
        });
        fields.signed = numbers("signed").into_iter().map(|s| s != 0).collect();
        fields.predictors = numbers("predictor");
        fields.encodings = numbers("encoding");
    }
    // The `P` frames have the names and signs of the `I`
    header.inter.names = header.main.names.clone();
    header.inter.signed = header.main.signed.clone();
    (header, &bytes[at..])
}

/// What went wrong reading a frame
#[derive(Debug)]
enum Bad {
    /// Not a frame: the reader looks further
    Damaged,
    /// An encoding of the header not known: the log can't be read
    Encoding(u8),
}

/// Reads the bytes of a frame
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Result<u8, Bad> {
        let byte = *self.bytes.get(self.at).ok_or(Bad::Damaged)?;
        self.at += 1;
        Ok(byte)
    }

    fn unsigned(&mut self) -> Result<u32, Bad> {
        let mut value: u32 = 0;
        for shift in (0..35).step_by(7) {
            let byte = self.byte()?;
            value |= u32::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Ok(value);
            }
        }
        Err(Bad::Damaged)
    }

    fn signed(&mut self) -> Result<i32, Bad> {
        let value = self.unsigned()?;
        Ok((value >> 1) as i32 ^ -((value & 1) as i32))
    }

    fn le(&mut self, bytes: usize) -> Result<u32, Bad> {
        let mut value = 0;
        for i in 0..bytes {
            value |= u32::from(self.byte()?) << (8 * i);
        }
        Ok(value)
    }
}

/// The low `bits` of a value, as a signed number
fn extend(value: u32, bits: u32) -> i32 {
    let shift = 32 - bits;
    ((value << shift) as i32) >> shift
}

/// Reads the values of fields `[first, first + count)`, written in `encoding`: some encodings
/// write several fields together. Returns how many it read
fn read_values(
    reader: &mut Reader,
    encoding: u8,
    count: usize,
    values: &mut [i32],
) -> Result<usize, Bad> {
    match encoding {
        // Signed, unsigned, variable length
        0 => values[0] = reader.signed()?,
        1 => values[0] = reader.unsigned()? as i32,
        // Negative, in 14 bits
        3 => values[0] = -extend(reader.unsigned()?, 14),
        // Up to 8 signed values, those not 0 told by the bits of a first byte
        6 => {
            let count = count.min(8);
            if count == 1 {
                values[0] = reader.signed()?;
                return Ok(1);
            }
            let mut tags = reader.byte()?;
            for value in values.iter_mut().take(count) {
                *value = if tags & 1 == 1 { reader.signed()? } else { 0 };
                tags >>= 1;
            }
            return Ok(count);
        }
        // 3 signed values in 2, 4, 6 bits each, or 8 to 32 bits each
        7 => {
            let lead = reader.byte()?;
            match lead >> 6 {
                0 => {
                    values[0] = extend(u32::from(lead >> 4), 2);
                    values[1] = extend(u32::from(lead >> 2), 2);
                    values[2] = extend(u32::from(lead), 2);
                }
                1 => {
                    values[0] = extend(u32::from(lead), 4);
                    let byte = reader.byte()?;
                    values[1] = extend(u32::from(byte >> 4), 4);
                    values[2] = extend(u32::from(byte), 4);
                }
                2 => {
                    values[0] = extend(u32::from(lead), 6);
                    values[1] = extend(u32::from(reader.byte()?), 6);
                    values[2] = extend(u32::from(reader.byte()?), 6);
                }
                _ => {
                    let mut tags = lead & 0x3f;
                    for value in values.iter_mut().take(3) {
                        *value = match tags & 3 {
                            0 => extend(reader.le(1)?, 8),
                            1 => extend(reader.le(2)?, 16),
                            2 => extend(reader.le(3)?, 24),
                            _ => reader.le(4)? as i32,
                        };
                        tags >>= 2;
                    }
                }
            }
            return Ok(3);
        }
        // 4 signed values in 0, 4, 8 or 16 bits each, by nibbles
        8 => {
            let tags = reader.byte()?;
            let mut half = None;
            for (i, value) in values.iter_mut().take(4).enumerate() {
                *value = match (tags >> (2 * i)) & 3 {
                    0 => 0,
                    1 => match half.take() {
                        None => {
                            let byte = reader.byte()?;
                            half = Some(byte);
                            extend(u32::from(byte >> 4), 4)
                        }
                        Some(byte) => extend(u32::from(byte), 4),
                    },
                    2 => match half {
                        None => extend(u32::from(reader.byte()?), 8),
                        Some(byte) => {
                            let next = reader.byte()?;
                            half = Some(next);
                            extend(u32::from(byte << 4 | next >> 4), 8)
                        }
                    },
                    _ => match half {
                        None => extend(
                            u32::from(reader.byte()?) << 8 | u32::from(reader.byte()?),
                            16,
                        ),
                        Some(byte) => {
                            let middle = reader.byte()?;
                            let low = reader.byte()?;
                            half = Some(low);
                            let value = u32::from(byte & 0xf) << 12
                                | u32::from(middle) << 4
                                | u32::from(low >> 4);
                            extend(value, 16)
                        }
                    },
                };
            }
            return Ok(4);
        }
        // Not written: 0
        9 => values[0] = 0,
        other => return Err(Bad::Encoding(other)),
    }
    Ok(1)
}

/// What the values of a frame are predicted from
struct Predict<'a> {
    previous: Option<&'a [i64]>,
    before: Option<&'a [i64]>,
    home: Option<&'a [i64]>,
    last_time: Option<i64>,
    /// Indexes of `motor[0]`, of the home's coordinates for each GPS coordinate
    motor: Option<usize>,
    coordinates: [Option<(usize, usize)>; 2],
    header: &'a Header,
}

/// Reads the values of a frame and adds their predictions to them
fn read_frame(
    reader: &mut Reader,
    fields: &Fields,
    predict: &Predict,
    out: &mut Vec<i64>,
) -> Result<(), Bad> {
    let n = fields.names.len();
    let mut raw = vec![0i32; n + 8];
    let mut i = 0;
    while i < n {
        let encoding = fields.encodings[i];
        // The fields after it of the same encoding, those it may write together
        let same = fields.encodings[i..]
            .iter()
            .take_while(|e| **e == encoding)
            .count();
        i += read_values(reader, encoding, same, &mut raw[i..])?;
    }
    out.clear();
    for i in 0..n {
        let value = raw[i] as i64;
        let previous = predict.previous.map(|p| p[i]);
        let prediction = match fields.predictors[i] {
            0 => 0,
            1 => previous.unwrap_or(0),
            // Straight line through the two frames before
            2 => match (previous, predict.before.map(|b| b[i])) {
                (Some(p), Some(b)) => 2 * p - b,
                (p, _) => p.unwrap_or(0),
            },
            // Average of the two frames before
            3 => match (previous, predict.before.map(|b| b[i])) {
                (Some(p), Some(b)) => (p + b) / 2,
                (p, _) => p.unwrap_or(0),
            },
            4 => predict.header.number("minthrottle"),
            5 => predict.motor.and_then(|m| out.get(m).copied()).unwrap_or(0),
            // The frames between two `P` frames aren't logged: the count is told apart
            6 => previous.map_or(0, |p| p + 1),
            7 => predict
                .coordinates
                .iter()
                .flatten()
                .find(|(coordinate, _)| *coordinate == i)
                .and_then(|(_, home)| predict.home.map(|h| h[*home]))
                .unwrap_or(0),
            8 => 1500,
            9 => predict.header.number("vbatref"),
            10 => predict.last_time.unwrap_or(0),
            11 => predict.header.number("motorOutput"),
            _ => return Err(Bad::Damaged),
        };
        let sum = (value as i32).wrapping_add(prediction as i32);
        out.push(match fields.signed[i] {
            true => i64::from(sum),
            false => i64::from(sum as u32),
        });
    }
    Ok(())
}

fn read_event(reader: &mut Reader) -> Result<Event, Bad> {
    let kind = reader.byte()?;
    Ok(match kind {
        0 => {
            reader.unsigned()?;
            Event::Other(kind)
        }
        13 => {
            let function = reader.byte()?;
            let value = match function & 0x80 {
                0 => f64::from(reader.signed()?),
                _ => f64::from(f32::from_bits(reader.le(4)?)),
            };
            Event::Adjustment(function & 0x7f, value)
        }
        14 => {
            reader.unsigned()?;
            reader.unsigned()?;
            Event::Resume
        }
        15 => Event::Disarm(reader.unsigned()?),
        30 => Event::FlightMode(reader.unsigned()?, reader.unsigned()?),
        40 => {
            reader.unsigned()?;
            Event::Other(kind)
        }
        255 => {
            let text = b"End of log";
            for expected in text {
                if reader.byte()? != *expected {
                    return Err(Bad::Damaged);
                }
            }
            // INAV tells the reason of the disarming after it
            while reader.byte()? != 0 {
                if reader.at > LONGEST_FRAME {
                    return Err(Bad::Damaged);
                }
            }
            Event::End
        }
        _ => return Err(Bad::Damaged),
    })
}

fn is_frame(byte: u8) -> bool {
    matches!(byte, b'I' | b'P' | b'G' | b'H' | b'S' | b'E')
}

/// How a log read
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Read {
    pub(crate) main: usize,
    pub(crate) damaged: usize,
}

impl Session<'_> {
    /// Reads the frames of the log in their order. Fails on an encoding not known, or on a header
    /// without the fields of the main frames
    pub(crate) fn read(&self, mut each: impl FnMut(Frame)) -> Result<Read, String> {
        let header = &self.header;
        if !header.main.complete() || header.inter.predictors.len() != header.main.names.len() {
            return Err("its header doesn't tell how its frames are written".into());
        }
        let time = header.main.index("time");
        let motor = header.main.index("motor[0]");
        let coordinates = [0, 1].map(|axis| {
            let coordinate = header.gps.index(&format!("GPS_coord[{axis}]"))?;
            Some((coordinate, header.home.index(&format!("GPS_home[{axis}]"))?))
        });
        let mut read = Read::default();
        // The time of the last good main frame, none past a pause
        let mut last_time = None;
        let (mut previous, mut before): (Option<Vec<i64>>, Option<Vec<i64>>) = (None, None);
        // The last frame of each type, which the next predicts from
        let mut gps: Option<Vec<i64>> = None;
        let mut home: Option<Vec<i64>> = None;
        let mut slow: Option<Vec<i64>> = None;
        let mut values = Vec::new();
        let data = self.data;
        let mut at = 0;
        while at < data.len() {
            let kind = data[at];
            let mut reader = Reader {
                bytes: &data[at + 1..data.len().min(at + 1 + LONGEST_FRAME)],
                at: 0,
            };
            let mut event = None;
            let result = match kind {
                b'I' | b'P' => {
                    let fields = if kind == b'I' {
                        &header.main
                    } else {
                        &header.inter
                    };
                    let history = match kind {
                        b'I' => (None, None),
                        _ => match &previous {
                            Some(p) => (Some(p.as_slice()), Some(before.as_deref().unwrap_or(p))),
                            None => {
                                at += 1;
                                continue;
                            }
                        },
                    };
                    let p = Predict {
                        previous: history.0,
                        before: history.1,
                        home: home.as_deref(),
                        last_time: None,
                        motor,
                        coordinates,
                        header,
                    };
                    read_frame(&mut reader, fields, &p, &mut values).and_then(|()| {
                        // A time that goes back or leaps from the last good frame is a damaged
                        // frame
                        match (last_time, time.map(|t| values[t])) {
                            (Some(last), Some(now))
                                if !(last..=last + LONGEST_JUMP).contains(&now) =>
                            {
                                Err(Bad::Damaged)
                            }
                            _ => Ok(()),
                        }
                    })
                }
                b'G' if header.gps.complete() => {
                    let p = Predict {
                        previous: gps.as_deref(),
                        before: None,
                        home: home.as_deref(),
                        last_time: previous.as_ref().zip(time).map(|(p, t)| p[t]),
                        motor: None,
                        coordinates,
                        header,
                    };
                    read_frame(&mut reader, &header.gps, &p, &mut values)
                }
                b'H' if header.home.complete() => {
                    let p = Predict {
                        previous: home.as_deref(),
                        before: None,
                        home: None,
                        last_time: None,
                        motor: None,
                        coordinates: [None; 2],
                        header,
                    };
                    read_frame(&mut reader, &header.home, &p, &mut values)
                }
                b'S' if header.slow.complete() => {
                    let p = Predict {
                        previous: slow.as_deref(),
                        before: None,
                        home: None,
                        last_time: None,
                        motor: None,
                        coordinates: [None; 2],
                        header,
                    };
                    read_frame(&mut reader, &header.slow, &p, &mut values)
                }
                b'E' => read_event(&mut reader).map(|read| event = Some(read)),
                _ => Err(Bad::Damaged),
            };
            let end = at + 1 + reader.at;
            // The end of the log is good whatever follows it
            let next_good = data.get(end).is_none_or(|b| is_frame(*b)) || event == Some(Event::End);
            match result {
                Ok(()) if next_good => {
                    match kind {
                        b'I' | b'P' => {
                            read.main += 1;
                            // After an `I` frame, the two frames before a `P` are that one
                            before = match kind {
                                b'I' => None,
                                _ => previous.take(),
                            };
                            previous = Some(values.clone());
                            last_time = time.map(|t| values[t]);
                            each(Frame::Main(&values));
                        }
                        b'G' => {
                            gps = Some(values.clone());
                            each(Frame::Gps(&values));
                        }
                        b'H' => {
                            home = Some(values.clone());
                            each(Frame::Home(&values));
                        }
                        b'S' => {
                            slow = Some(values.clone());
                            each(Frame::Slow(&values));
                        }
                        _ => {}
                    }
                    at = end;
                    if let Some(event) = event {
                        // The frames after a pause no longer predict from those before it
                        if event == Event::Resume {
                            previous = None;
                            before = None;
                            last_time = None;
                        }
                        let end = event == Event::End;
                        each(Frame::Event(event));
                        if end {
                            break;
                        }
                    }
                }
                Err(Bad::Encoding(encoding)) => {
                    return Err(format!("it uses an encoding not known ({encoding})"));
                }
                _ => {
                    // Past the byte it started from, and the frames after it no longer predict
                    if matches!(kind, b'I' | b'P') {
                        read.damaged += 1;
                        previous = None;
                        before = None;
                    }
                    at += 1;
                }
            }
        }
        Ok(read)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An unsigned value, variable length
    pub(crate) fn unsigned(mut value: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        while value >= 0x80 {
            bytes.push(value as u8 | 0x80);
            value >>= 7;
        }
        bytes.push(value as u8);
        bytes
    }

    pub(crate) fn signed(value: i32) -> Vec<u8> {
        unsigned(((value << 1) ^ (value >> 31)) as u32)
    }

    /// A log's header: its main frames `time` then `fields`, signed, written as is in `I`
    /// frames and as the difference with the frame before in `P` frames; GPS frames relative to
    /// their home, and slow frames, if `gps`
    pub(crate) fn header(fields: &[&str], gps: bool) -> Vec<u8> {
        let names = std::iter::once("time").chain(fields.iter().copied());
        let n = fields.len() + 1;
        let list = |value: &str| vec![value; n].join(",");
        let mut lines = vec![
            "Product:Blackbox flight data recorder by Nicholas Sherlock".to_owned(),
            "Data version:2".to_owned(),
            format!("Field I name:{}", names.collect::<Vec<_>>().join(",")),
            format!("Field I signed:{}", list("1")),
            format!("Field I predictor:{}", list("0")),
            format!("Field I encoding:{}", list("0")),
            format!("Field P predictor:{}", list("1")),
            format!("Field P encoding:{}", list("0")),
            "Firmware revision:Betaflight 4.5.1 (77d01ba3b) STM32F405".to_owned(),
            "Log start datetime:2025-06-01T10:00:00.000+00:00".to_owned(),
            "Craft name:Test".to_owned(),
            "acc_1G:2048".to_owned(),
            "gyro_scale:0x3f800000".to_owned(),
        ];
        if gps {
            lines.extend([
                "Field H name:GPS_home[0],GPS_home[1]".to_owned(),
                "Field H signed:1,1".to_owned(),
                "Field H predictor:0,0".to_owned(),
                "Field H encoding:0,0".to_owned(),
                "Field G name:time,GPS_numSat,GPS_coord[0],GPS_coord[1],GPS_altitude,GPS_speed,GPS_ground_course".to_owned(),
                "Field G signed:0,0,1,1,0,0,0".to_owned(),
                "Field G predictor:10,0,7,7,0,0,0".to_owned(),
                "Field G encoding:1,1,0,0,1,1,1".to_owned(),
                "Field S name:flightModeFlags,stateFlags,failsafePhase".to_owned(),
                "Field S signed:0,0,0".to_owned(),
                "Field S predictor:0,0,0".to_owned(),
                "Field S encoding:1,1,1".to_owned(),
            ]);
        }
        lines
            .iter()
            .flat_map(|line| format!("H {line}\n").into_bytes())
            .collect()
    }

    /// A frame of `kind`: its values, each signed
    pub(crate) fn frame(kind: u8, values: &[i32]) -> Vec<u8> {
        std::iter::once(kind)
            .chain(values.iter().flat_map(|v| signed(*v)))
            .collect()
    }

    pub(crate) fn end() -> Vec<u8> {
        [b"E\xff".as_slice(), b"End of log\0"].concat()
    }

    fn read_all(bytes: &[u8]) -> (Vec<Vec<i64>>, Vec<Event>, Read) {
        let sessions = sessions(bytes);
        let (mut mains, mut events) = (Vec::new(), Vec::new());
        let read = sessions[0]
            .read(|frame| match frame {
                Frame::Main(values) => mains.push(values.to_vec()),
                Frame::Event(event) => events.push(event),
                _ => {}
            })
            .unwrap();
        (mains, events, read)
    }

    #[test]
    fn the_frames_are_read_from_their_predictions() {
        let mut log = header(&["a", "b"], false);
        log.extend(frame(b'I', &[1000, 5, -3]));
        log.extend(frame(b'P', &[20, 1, 1]));
        log.extend(frame(b'P', &[20, -2, 0]));
        log.extend([b'E', 15, 4]);
        log.extend(end());
        let (mains, events, read) = read_all(&log);
        assert_eq!(mains, [[1000, 5, -3], [1020, 6, -2], [1040, 4, -2]]);
        assert_eq!(events, [Event::Disarm(4), Event::End]);
        assert_eq!(
            read,
            Read {
                main: 3,
                damaged: 0
            }
        );
    }

    #[test]
    fn a_damaged_frame_is_passed_until_the_next_intra_frame() {
        let mut log = header(&["a"], false);
        log.extend(frame(b'I', &[1000, 1]));
        log.extend(frame(b'P', &[10, 1]));
        // Bytes that start no frame: the frame before them is damaged too, as nothing tells
        // where it ends. Then a `P` frame that has lost those before it
        log.extend([0x33, 0x44]);
        log.extend(frame(b'P', &[10, 1]));
        log.extend(frame(b'I', &[2000, 7]));
        log.extend(frame(b'P', &[10, 1]));
        let (mains, _, read) = read_all(&log);
        assert_eq!(mains, [[1000, 1], [2000, 7], [2010, 8]]);
        assert_eq!(read.main, 3);
        // A time that goes back is a damaged frame
        let mut log = header(&["a"], false);
        log.extend(frame(b'I', &[5000, 1]));
        log.extend(frame(b'I', &[1000, 2]));
        assert_eq!(read_all(&log).0, [[5000, 1]]);
    }

    #[test]
    fn several_values_are_written_together() {
        let read = |encoding: u8, bytes: &[u8], count: usize| {
            let mut values = [0i32; 8];
            let mut reader = Reader { bytes, at: 0 };
            let n = read_values(&mut reader, encoding, count, &mut values).unwrap();
            (values[..n].to_vec(), reader.at)
        };
        // 8 values, those not 0 told by a first byte
        assert_eq!(read(6, &[0b101, 2, 3], 3), (vec![1, 0, -2], 3));
        assert_eq!(read(6, &[5], 1), (vec![-3], 1));
        // 3 values in 2 bits, in 4 bits, in 6 bits, in 1 to 4 bytes
        assert_eq!(read(7, &[0b00_01_11_10], 3), (vec![1, -1, -2], 1));
        assert_eq!(read(7, &[0b0100_0111, 0x8f], 3), (vec![7, -8, -1], 2));
        assert_eq!(
            read(7, &[0b10_111111, 0x01, 0x20], 3),
            (vec![-1, 1, -32], 3)
        );
        assert_eq!(
            read(7, &[0b11_10_01_00, 0xff, 0x00, 0x80, 0x01, 0x02, 0x03], 3),
            (vec![-1, -32768, 0x030201], 7)
        );
        // 4 values in 0, 4, 8 or 16 bits, by nibbles: a nibble, a byte across two, 16 bits
        // across three, nothing
        assert_eq!(
            read(8, &[0b00_11_10_01, 0x7a, 0xbc, 0xde, 0xf0], 4),
            (vec![7, -0x55, -0x3211, 0], 5)
        );
        // Negative, in 14 bits
        assert_eq!(read(3, &unsigned(5), 1), (vec![-5], 1));
        let mut reader = Reader { bytes: &[1], at: 0 };
        assert!(matches!(
            read_values(&mut reader, 12, 1, &mut [0; 8]),
            Err(Bad::Encoding(12))
        ));
    }

    #[test]
    fn a_file_holds_a_log_for_each_arming() {
        let mut file = header(&["a"], false);
        file.extend(frame(b'I', &[1000, 1]));
        file.extend(end());
        file.extend(header(&["a", "b"], false));
        file.extend(frame(b'I', &[9000, 1, 2]));
        let sessions = sessions(&file);
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[1].header.main.names, ["time", "a", "b"]);
        assert!(is_blackbox(&file) && !is_blackbox(b"H Product:Something else"));
    }
}
