//! The bytes of a log: its header and its records, by the version of the format. Version 2 adds the
//! obstacles and more settings at the end of the records of version 1, and version 3 has the same
//! values as version 2 in another order.

pub(crate) const MAGIC: &[u8] = b"AUTEL_FR";

/// The types of the records
const FULL: u8 = 0;
const BASE: u8 = 1;
/// Without GNSS
const FULL_INSIDE: u8 = 2;
const BASE_INSIDE: u8 = 3;
const PHOTO: u8 = 14;
const VIDEO: u8 = 15;

/// The raw value of a stick at its center, and as much on each side
const STICK: f64 = 1024.0;

/// The bytes of when the obstacles were measured, and of how far they are in six directions
const OBSTACLES: usize = 8 + 6 * 4;

pub(crate) struct Log {
    pub version: u32,
    pub header: Header,
    /// Of every record of the flight, in the order of their times
    pub motions: Vec<Motion>,
    /// Of the full ones
    pub statuses: Vec<Status>,
    pub media: Vec<Media>,
}

pub(crate) struct Header {
    pub aircraft_serial: String,
    pub battery_serial: String,
    pub location: String,
    pub drone_type: u8,
    /// Meters
    pub distance: f64,
    /// Seconds
    pub duration: u32,
    /// Meters
    pub max_height: f64,
    /// Seconds
    pub video_time: u32,
    /// Milliseconds since 1970, from which the times of the records count
    pub start: u64,
    pub time_zone: i32,
    pub photos: u16,
}

pub(crate) struct Motion {
    /// Seconds
    pub t: f64,
    /// Meters above takeoff
    pub height: f64,
    /// Meters per second along three axes, the last one vertical
    pub speed: [f64; 3],
    /// Degrees: pitch, roll and yaw
    pub gimbal: [f64; 3],
    /// Radians: pitch, roll and yaw
    pub attitude: [f64; 3],
    /// Left then right, each horizontal then vertical
    pub sticks: [u16; 4],
}

impl Motion {
    /// A stick from -1 to 1, missing where the remote doesn't tell any
    pub fn stick(&self, axis: usize) -> f64 {
        match self.sticks == [0; 4] {
            true => f64::NAN,
            false => ((f64::from(self.sticks[axis]) - STICK) / STICK).clamp(-1.0, 1.0),
        }
    }
}

pub(crate) struct Status {
    pub t: f64,
    /// Latitude and longitude
    pub position: Option<[f64; 2]>,
    /// The speed of its [`Motion`]
    pub speed: [f64; 3],
    pub flight_mode: u8,
    pub gnss_level: f64,
    pub signal: f64,
    pub home: Option<[f64; 2]>,
    pub distance_to_home: f64,
    pub satellites: f64,
    /// Milliampere-hours
    pub full_capacity: u32,
    /// Milliampere-hours
    pub capacity: f64,
    /// Millivolts
    pub voltage: f64,
    /// Milliamperes
    pub current: f64,
    /// Percent
    pub charge: f64,
    /// Degrees Celsius
    pub temperature: f64,
    pub discharges: u32,
    /// Millivolts of each
    pub cells: Vec<f64>,
    pub height_limit: f64,
    pub return_height: f64,
    pub low_threshold: f64,
    pub critical_threshold: f64,
    /// Of the flight controller, a bit or a few each: see [`super::codes`]
    pub warnings: u32,
    /// More of them, with why it refuses to take off
    pub more_warnings: u32,
    /// The state of the gimbal
    pub gimbal: u32,
    /// Seconds of flight left
    pub time_left: f64,
    pub battery_state: u8,
}

/// A photo, or a video from its start
pub(crate) struct Media {
    pub name: String,
    /// Milliseconds since 1970
    pub date: u64,
    /// Seconds of a video
    pub duration: Option<f64>,
}

impl Log {
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let mut bytes = Reader(bytes);
        if bytes.take(MAGIC.len()) != Some(MAGIC) {
            return Err("not an Autel flight log".to_owned());
        }
        let cut = || "the header is cut".to_owned();
        let version = bytes.u32().ok_or_else(cut)?;
        if !(1..=3).contains(&version) {
            return Err(format!("version {version} of the format isn't known"));
        }
        let mut log = Log {
            version,
            header: Header::read(&mut bytes).ok_or_else(cut)?,
            motions: Vec::new(),
            statuses: Vec::new(),
            media: Vec::new(),
        };
        // The last record can be cut where the recording stopped, and nothing after a type that
        // isn't known can be read: the size of the records isn't told
        while log.record(&mut bytes).is_some() {}
        if log.motions.is_empty() {
            return Err("the file has no records of the flight".to_owned());
        }
        log.motions.sort_by(|a, b| a.t.total_cmp(&b.t));
        log.statuses.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(log)
    }

    fn record(&mut self, bytes: &mut Reader) -> Option<()> {
        match bytes.u8()? {
            kind @ (FULL | BASE | FULL_INSIDE | BASE_INSIDE) => {
                let located = matches!(kind, FULL | BASE);
                let (motion, position) = Motion::read(bytes, self.version, located)?;
                if matches!(kind, FULL | FULL_INSIDE) {
                    let mut status = Status::read(bytes, self.version, located)?;
                    status.t = motion.t;
                    status.speed = motion.speed;
                    status.position = position;
                    self.statuses.push(status);
                } else {
                    // Two values not used
                    bytes.take(8)?;
                    if self.version == 2 {
                        bytes.take(OBSTACLES)?;
                    }
                }
                self.motions.push(motion);
            }
            kind @ (PHOTO | VIDEO) => {
                let name = bytes.text(64)?;
                let date = bytes.u64()?;
                // Its position, which the flight tells
                bytes.take(8)?;
                let duration = match kind {
                    VIDEO => Some(f64::from(bytes.u32()?)),
                    _ => None,
                };
                self.media.push(Media {
                    name,
                    date,
                    duration,
                });
            }
            _ => return None,
        }
        Some(())
    }

    /// The times of the first and of the last record
    pub fn span(&self) -> (f64, f64) {
        let t = |motion: Option<&Motion>| motion.map_or(0.0, |motion| motion.t);
        (t(self.motions.first()), t(self.motions.last()))
    }
}

impl Header {
    fn read(bytes: &mut Reader) -> Option<Self> {
        // The size of the header
        bytes.take(2)?;
        let header = Header {
            aircraft_serial: bytes.text(18)?,
            battery_serial: bytes.text(32)?,
            location: bytes.text(64)?,
            drone_type: bytes.u8()?,
            distance: bytes.f32()?,
            duration: bytes.u32()?,
            max_height: bytes.f32()?,
            video_time: bytes.u32()?,
            start: bytes.u64()?,
            time_zone: bytes.u32()? as i32,
            photos: {
                // The position of the start
                bytes.take(8)?;
                bytes.u16()?
            },
        };
        // The number of videos
        bytes.take(2)?;
        // The versions of the parts of the aircraft, in JSON
        let parts = bytes.u16()?;
        bytes.take(usize::from(parts))?;
        Some(header)
    }
}

impl Motion {
    /// The values all the records of the flight start with, and the position of those that have one
    fn read(bytes: &mut Reader, version: u32, located: bool) -> Option<(Self, Option<[f64; 2]>)> {
        let t = f64::from(bytes.u32()?) / 1000.0;
        let position = match located {
            true => bytes.position()?,
            false => None,
        };
        let motion = Motion {
            t,
            height: bytes.f32()?,
            speed: bytes.f32s()?,
            gimbal: bytes.f32s()?,
            attitude: bytes.f32s()?,
            sticks: [bytes.u16()?, bytes.u16()?, bytes.u16()?, bytes.u16()?],
        };
        // The state of the remote, how long it was away, its buttons and the heading of the phone
        bytes.take(1 + 4 + 1 + 8)?;
        if version == 3 {
            bytes.take(OBSTACLES)?;
        }
        Some((motion, position))
    }
}

impl Status {
    fn read(bytes: &mut Reader, version: u32, located: bool) -> Option<Self> {
        let flight_mode = bytes.u8()?;
        // The mode of the camera
        bytes.take(1)?;
        let gnss_level = match located {
            true => f64::from(bytes.u8()?),
            false => f64::NAN,
        };
        let signal = f64::from(bytes.u8()?);
        // A mode whose meaning isn't known
        bytes.take(1)?;
        let (mut home, mut distance_to_home) = (None, f64::NAN);
        if located {
            home = bytes.position()?;
            distance_to_home = bytes.f32()?;
            // The distance traveled
            bytes.take(4)?;
        }
        let warnings = bytes.u32()?;
        let more_warnings = bytes.u32()?;
        let gimbal = bytes.u32()?;
        let time_left = f64::from(bytes.u32()?);
        let satellites = match located {
            true => {
                // The time to come back
                bytes.take(4)?;
                f64::from(bytes.u8()?)
            }
            false => f64::NAN,
        };
        // The capacity of the battery when new, which some logs have the discharges in
        bytes.take(4)?;
        let mut status = Status {
            t: 0.0,
            position: None,
            speed: [f64::NAN; 3],
            flight_mode,
            gnss_level,
            signal,
            home,
            distance_to_home,
            satellites,
            full_capacity: bytes.u32()?,
            capacity: bytes.f32()?,
            voltage: bytes.f32()?,
            current: bytes.f32()?,
            charge: f64::from(bytes.u8()?),
            temperature: bytes.f32()?,
            battery_state: bytes.u8()?,
            discharges: bytes.u32()?,
            cells: {
                let count = usize::from(bytes.u8()?);
                let cells: [f64; 8] = bytes.f32s()?;
                cells.into_iter().take(count).collect()
            },
            height_limit: f64::NAN,
            return_height: f64::NAN,
            low_threshold: f64::NAN,
            critical_threshold: f64::NAN,
            warnings,
            more_warnings,
            gimbal,
            time_left,
        };
        // An error, and five values not used
        const END: usize = 6 * 4;
        if version < 3 {
            bytes.take(END)?;
        }
        if version == 2 {
            bytes.take(OBSTACLES)?;
        }
        if version > 1 {
            // The warnings of the obstacles
            bytes.take(3 * 4)?;
            status.height_limit = bytes.f32()?;
            status.return_height = bytes.f32()?;
            // Whether the pilot is a beginner
            bytes.take(1)?;
            status.low_threshold = f64::from(bytes.u8()?);
            status.critical_threshold = f64::from(bytes.u8()?);
            // The farthest and the fastest it may fly, and whether it avoids the obstacles
            bytes.take(4 + 4 + 1 + 1)?;
        }
        if version == 3 {
            bytes.take(END)?;
        }
        Some(status)
    }
}

/// What is left to read
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, size: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(size)?;
        self.0 = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn u8(&mut self) -> Option<u8> {
        self.array().map(u8::from_le_bytes)
    }

    fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    /// A number, missing where it isn't one
    fn f32(&mut self) -> Option<f64> {
        let value = f64::from(f32::from_le_bytes(self.array()?));
        Some(if value.is_finite() { value } else { f64::NAN })
    }

    fn f32s<const N: usize>(&mut self) -> Option<[f64; N]> {
        let mut values = [f64::NAN; N];
        for value in &mut values {
            *value = self.f32()?;
        }
        Some(values)
    }

    /// A latitude and a longitude, none where both are 0
    fn position(&mut self) -> Option<Option<[f64; 2]>> {
        let [latitude, longitude] = self.f32s()?;
        let there = (latitude != 0.0 || longitude != 0.0)
            && latitude.abs() <= 90.0
            && longitude.abs() <= 180.0;
        Some(there.then_some([latitude, longitude]))
    }

    /// A text, up to its first zero
    fn text(&mut self, size: usize) -> Option<String> {
        let text = self.take(size)?.split(|byte| *byte == 0).next()?;
        Some(String::from_utf8_lossy(text).trim().to_owned())
    }
}
