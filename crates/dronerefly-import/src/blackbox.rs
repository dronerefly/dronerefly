//! The Blackbox logs of Betaflight and INAV (`.bbl`, `.bfl`, `.txt`): what a flight controller
//! records each time it is armed, hundreds of times a second, to tune it. Those of an aircraft
//! without a GPS open too: they have no positions, the rest is the same.
//!
//! - A file holds one log for each arming: those that follow on the same clock are one flight,
//!   the motors off between them. Of several flights, the one the GPS saw longest is read;
//!   without a GPS, the one that logged longest, the pauses between its logs left out.
//! - The main frames are kept each, at the rate the flight controller logged them; the GPS's
//!   frames at their own.
//! - INAV logs its attitude, and recent Betaflight its quaternion. Elsewhere it is worked out
//!   from the gyro and the accelerometer; a heading without a compass is set on the course of the
//!   GPS (see [`attitude`]).
//! - The fields a pilot tunes with, the gyro, the PID controllers, the motors, are kept each
//!   (see [`tuning`]).
//! - The sticks are from the commands, the throttle from its range of 1000 to 2000.

mod attitude;
mod codes;
mod decode;
mod tuning;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use dronerefly_model::{
    Aircraft, Angle, Axis, BatteryChannel, BatteryId, Channel, Event, EventKind, EventOrigin,
    FlightData, FlightLog, Link, LogMeta, RecordedBy, Severity, Source, StateValue, States, Stick,
    Stream,
};

use crate::table::{headings, insert};
use crate::tracks::{self, Track};
use crate::{Confidence, ImportContext, ImportError, Importer, Needs, IMPORTER};
use codes::Firmware;
use decode::{Frame, Header, Session};

/// Seconds beyond which the times of a log can't be right: 55 hours
const MAX_SECONDS: f64 = 200_000.0;
/// Satellites from which the GPS's position counts
const FEWEST_SATELLITES: i64 = 4;

/// Meters a second no aircraft of these flight controllers flies at: a fix that leaps faster
/// than that, from the fixes on both sides of it, comes from a damaged frame
const NEVER_FLOWN: f64 = 200.0;

/// Meters, the earth's mean radius
const EARTH_RADIUS: f64 = 6_371_000.0;

pub struct BlackboxImporter;

impl Importer for BlackboxImporter {
    fn id(&self) -> &'static str {
        "blackbox"
    }

    fn format(&self) -> &'static str {
        "Blackbox log"
    }

    fn sniff(&self, _name: &str, head: &[u8]) -> Confidence {
        match decode::is_blackbox(head) {
            true => Confidence::Sure,
            false => Confidence::No,
        }
    }

    fn needs(&self, _bytes: &[u8]) -> Result<Needs, ImportError> {
        Ok(Needs::Nothing)
    }

    fn import(&self, bytes: &[u8], _ctx: &ImportContext) -> Result<FlightLog, ImportError> {
        let sessions = decode::sessions(bytes);
        if sessions.is_empty() {
            return Err(parse("not a Blackbox log"));
        }
        let mut pieces = Vec::new();
        let mut failed = None;
        for session in &sessions {
            match Piece::read(session) {
                Ok(piece) => pieces.push(piece),
                Err(error) => failed = failed.or(Some(error)),
            }
        }
        if pieces.is_empty() {
            return Err(parse(failed.unwrap_or_else(|| "it has no frames".into())));
        }
        let flight = Flight::of(pieces).ok_or_else(|| parse("it has no frames"))?;
        if flight.end > MAX_SECONDS {
            return Err(parse("the times of the log are out of range"));
        }
        let mut data = FlightData {
            meta: flight.meta(self),
            start: flight.date(),
            streams: flight.streams(),
        };
        for (channel, states) in flight.states() {
            data.push_state(channel, states);
        }
        data.push_events(flight.events());
        FlightLog::try_new(data).map_err(parse)
    }
}

fn parse(error: impl ToString) -> ImportError {
    ImportError::Parse(error.to_string())
}

/// A position of the GPS, at a time in seconds of the flight controller's clock
struct Fix {
    t: f64,
    satellites: f64,
    latitude: f64,
    longitude: f64,
    /// Meters above the sea
    altitude: f64,
    /// Meters a second north, east, down
    velocity: [f64; 3],
    speed: f64,
    course: f64,
    /// Whether the position is known
    found: bool,
}

/// The values of the main frames, one of each per frame, NaN where it has none
#[derive(Default)]
struct Main {
    t: Vec<f64>,
    /// Roll, pitch, heading in degrees; the heading turns from an arbitrary 0 unless logged
    attitude: Vec<[f64; 3]>,
    voltage: Vec<f64>,
    current: Vec<f64>,
    signal: Vec<f64>,
    sticks: [Vec<f64>; 4],
    /// Meters above where it started, of the barometer
    baro: Vec<f64>,
    /// The fields of tuning, as [`Piece::tuning`] lists them
    tuning: Vec<Vec<f64>>,
}

/// One log of the file: one arming, its values in seconds of the flight controller's clock
struct Piece {
    firmware: Firmware,
    revision: Option<String>,
    craft: Option<String>,
    /// When the log started, if the flight controller knew the time
    started: Option<DateTime<Utc>>,
    start: f64,
    end: f64,

    fixes: Vec<Fix>,
    home: Vec<(f64, f64, f64)>,
    /// The main frames, each recorded
    main: Main,
    /// The channels of tuning of the main frames
    tuning: Vec<Channel>,
    /// The limits its header sets
    limits: Option<dronerefly_model::Tuning>,
    heading_logged: bool,
    modes: Vec<(f64, u64, i64)>,
    /// The wind INAV estimates, towards the north and the east in centimeters a second
    wind: Vec<(f64, [f64; 2])>,
    events: Vec<(f64, decode::Event)>,
    /// The values its header gives the settings that can change in flight, by their number
    settings: HashMap<u8, f64>,
}

impl Piece {
    fn read(session: &Session) -> Result<Self, String> {
        let header = &session.header;
        let firmware = Firmware::of_revision(header.get("Firmware revision").unwrap_or_default());
        let main = &header.main;
        let field = |name: &str| main.index(name);
        let time = field("time").ok_or("its frames have no time")?;
        let gyro = ["gyroADC[0]", "gyroADC[1]", "gyroADC[2]"].map(field);
        let acc = ["accSmooth[0]", "accSmooth[1]", "accSmooth[2]"].map(field);
        let logged = ["attitude[0]", "attitude[1]", "attitude[2]"].map(field);
        let quaternion = ["imuQuaternion[0]", "imuQuaternion[1]", "imuQuaternion[2]"].map(field);
        let kept_fields = tuning::fields(header, firmware);
        // The sticks as the receiver had them, INAV's, else as the flight controller took them,
        // after its expo and its own commands
        let raw = field("rcData[0]").is_some();
        let rc = match raw {
            true => ["rcData[0]", "rcData[1]", "rcData[2]", "rcData[3]"],
            false => [
                "rcCommand[0]",
                "rcCommand[1]",
                "rcCommand[2]",
                "rcCommand[3]",
            ],
        }
        .map(field);
        let (voltage, current) = (
            field("vbatLatest").or(field("vbat")),
            field("amperageLatest").or(field("amperage")),
        );
        let (rssi, baro) = (field("rssi"), field("baroAlt").or(field("BaroAlt")));
        let gyro_scale = header
            .get("gyro_scale")
            .or(header.get("gyro.scale"))
            .and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok())
            .map_or(1.0, |bits| f64::from(f32::from_bits(bits)))
            .to_radians();
        let one_g = header
            .get("acc_1G")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|g| *g > 0.0);

        let gps = &header.gps;
        let at = |name: &str| gps.index(name);
        let gps_time = at("time");
        let (sats, lat, lon, alt) = (
            at("GPS_numSat"),
            at("GPS_coord[0]"),
            at("GPS_coord[1]"),
            at("GPS_altitude"),
        );
        let (speed, course, fix_type) =
            (at("GPS_speed"), at("GPS_ground_course"), at("GPS_fixType"));
        let velned = ["GPS_velned[0]", "GPS_velned[1]", "GPS_velned[2]"].map(at);
        let home = ["GPS_home[0]", "GPS_home[1]"].map(|name| header.home.index(name));
        let slow = &header.slow;
        let (modes, phase) = (slow.index("flightModeFlags"), slow.index("failsafePhase"));
        let wind = ["wind[0]", "wind[1]"].map(|name| slow.index(name));
        let altitude_unit = firmware.altitude_unit();

        let mut piece = Piece {
            firmware,
            revision: header.get("Firmware revision").map(str::to_owned),
            craft: header
                .get("Craft name")
                .map(|name| name.trim_matches([':', ' ']).to_owned())
                .filter(|name| !name.is_empty()),
            started: start_date(header),
            start: f64::NAN,
            end: f64::NAN,
            fixes: Vec::new(),
            home: Vec::new(),
            main: Main {
                tuning: vec![Vec::new(); kept_fields.len()],
                ..Main::default()
            },
            tuning: kept_fields.iter().map(|kept| kept.channel).collect(),
            limits: tuning::limits(header, firmware),
            heading_logged: logged.iter().all(Option::is_some),
            modes: Vec::new(),
            wind: Vec::new(),
            events: Vec::new(),
            settings: (1..=u8::MAX >> 1)
                .filter_map(|function| {
                    let (line, at) = codes::adjustment_start(firmware, function)?;
                    let value = header.get(line)?.split(',').nth(at)?.trim().parse().ok()?;
                    Some((function, value))
                })
                .collect(),
        };
        let mut estimate = attitude::Attitude::new();
        let mut last = f64::NAN;
        let mut baro_start = None;
        // The events since the last main frame, which take the time of the next one: written
        // during a loop, whose frame comes at its end
        let mut waiting = 0;
        // What was read up to the last main frame taken, or to the end of the log: past it, a
        // log cut short leaves bytes of an older one, which read as slow, GPS and home frames
        // and events without a time to tell them
        let mut kept = Kept::default();
        let mut ended = false;
        session.read(|frame| match frame {
            _ if ended => {}
            Frame::Main(values) => {
                let t = values[time] as f64 / 1e6;
                // A frame back in time, as one past a damaged pause, isn't of this flight
                if t < piece.end {
                    return;
                }
                let value = |index: Option<usize>| index.map(|i| values[i] as f64);
                // Betaflight's axes are forward, left, up: turned forward, right, down
                if let (
                    [Some(g0), Some(g1), Some(g2)],
                    [Some(a0), Some(a1), Some(a2)],
                    Some(one_g),
                ) = (gyro.map(value), acc.map(value), one_g)
                {
                    let dt = t - last;
                    if dt > 0.0 && dt < 0.1 || last.is_nan() {
                        let gyro = [g0, -g1, -g2].map(|g| g * gyro_scale);
                        let acc = [a0, -a1, -a2].map(|a| a / one_g);
                        estimate.update(if last.is_nan() { 0.0 } else { dt }, gyro, acc);
                    }
                }
                if piece.start.is_nan() {
                    piece.start = t;
                }
                piece.end = t;
                last = t;
                for event in &mut piece.events[waiting..] {
                    event.0 = t;
                }
                waiting = piece.events.len();
                let main = &mut piece.main;
                let missing = f64::NAN;
                main.t.push(t);
                let attitude = match (logged.map(value), quaternion.map(value)) {
                    // In tenths of degrees, the pitch down positive
                    ([Some(roll), Some(pitch), Some(heading)], _) => {
                        Some([roll / 10.0, -pitch / 10.0, heading / 10.0])
                    }
                    (_, [Some(x), Some(y), Some(z)]) => Some(attitude::of_quaternion([x, y, z])),
                    _ => estimate.euler(),
                };
                main.attitude.push(attitude.unwrap_or([missing; 3]));
                // In hundredths of volts and of amperes
                let volts = value(voltage).filter(|v| *v > 0.0);
                main.voltage.push(volts.map_or(missing, |v| v / 100.0));
                main.current
                    .push(value(current).map_or(missing, |a| a / 100.0));
                // Of 1023
                let signal = value(rssi).map(|rssi| rssi / 1023.0 * 100.0);
                main.signal.push(signal.unwrap_or(missing));
                // Received: pulses from 1000 to 2000 microseconds, none below 800. Taken: roll,
                // pitch, yaw from -500 to 500, the yaw left positive; the throttle from 1000
                for (i, values) in main.sticks.iter_mut().enumerate() {
                    let stick = value(rc[i]).and_then(|command| match (raw, i) {
                        (true, _) if command < 800.0 => None,
                        (true, 3) | (false, 3) => Some((command - 1000.0) / 500.0 - 1.0),
                        (true, _) => Some((command - 1500.0) / 500.0),
                        (false, 2) => Some(-command / 500.0),
                        (false, _) => Some(command / 500.0),
                    });
                    values.push(stick.map_or(missing, |stick| stick.clamp(-1.0, 1.0)));
                }
                // In centimeters
                let height = value(baro).map(|cm| {
                    let start = *baro_start.get_or_insert(cm);
                    (cm - start) / 100.0
                });
                main.baro.push(height.unwrap_or(missing));
                for (kept, tuning) in kept_fields.iter().zip(&mut main.tuning) {
                    tuning.push(kept.value(values[kept.field] as f64));
                }
                kept = Kept::of(&piece);
            }
            Frame::Gps(values) => {
                let value = |index: Option<usize>| index.map(|i| values[i] as f64);
                let t = value(gps_time).map_or(last, |micros| micros / 1e6);
                // A fix back in time, or long past the last main frame, is of a damaged frame
                let before = piece.fixes.last().map_or(f64::NEG_INFINITY, |fix| fix.t);
                if t < before || t > piece.end + 1.0 {
                    return;
                }
                let (Some(latitude), Some(longitude)) = (value(lat), value(lon)) else {
                    return;
                };
                let satellites = value(sats).unwrap_or(f64::NAN);
                let found = latitude != 0.0
                    && longitude != 0.0
                    && value(fix_type).map_or(satellites >= FEWEST_SATELLITES as f64, |f| f >= 2.0);
                let speed = value(speed).map_or(f64::NAN, |cm| cm / 100.0);
                let course = value(course).map_or(f64::NAN, |tenths| tenths / 10.0);
                let velocity = match velned.map(value) {
                    [Some(north), Some(east), Some(down)] => {
                        [north, east, down].map(|cm| cm / 100.0)
                    }
                    _ => [
                        speed * course.to_radians().cos(),
                        speed * course.to_radians().sin(),
                        f64::NAN,
                    ],
                };
                piece.fixes.push(Fix {
                    t,
                    satellites,
                    latitude: latitude / 1e7,
                    longitude: longitude / 1e7,
                    altitude: value(alt).map_or(f64::NAN, |a| a * altitude_unit),
                    velocity,
                    speed,
                    course,
                    found,
                });
            }
            Frame::Home(values) => {
                if let [Some(lat), Some(lon)] = home.map(|i| i.map(|i| values[i] as f64)) {
                    if lat != 0.0 || lon != 0.0 {
                        piece.home.push((last, lat / 1e7, lon / 1e7));
                    }
                }
            }
            Frame::Slow(values) => {
                if let Some(flags) = modes {
                    let phase = phase.map_or(0, |i| values[i]);
                    piece.modes.push((last, values[flags] as u64, phase));
                }
                if let [Some(north), Some(east)] = wind {
                    let wind = [values[north] as f64, values[east] as f64];
                    piece.wind.push((last, wind));
                }
            }
            Frame::Event(event) => {
                ended = event == decode::Event::End;
                piece.events.push((f64::NAN, event));
                if ended {
                    kept = Kept::of(&piece);
                }
            }
        })?;
        kept.cut(&mut piece);
        if piece.start.is_nan() {
            return Err("it has no frames".into());
        }
        // The frames before the first main frame are at its time, the events after the last at
        // its own
        let (start, end) = (piece.start, piece.end);
        let timed = |t: &mut f64, at: f64| {
            if t.is_nan() {
                *t = at;
            }
        };
        piece
            .modes
            .iter_mut()
            .for_each(|mode| timed(&mut mode.0, start));
        piece
            .home
            .iter_mut()
            .for_each(|home| timed(&mut home.0, start));
        piece
            .wind
            .iter_mut()
            .for_each(|wind| timed(&mut wind.0, start));
        piece
            .events
            .iter_mut()
            .for_each(|event| timed(&mut event.0, end));
        piece
            .fixes
            .iter_mut()
            .for_each(|fix| timed(&mut fix.t, start));
        lost_leaps(&mut piece.fixes);
        // The heading is turned from an arbitrary 0 onto the course of the GPS
        if !piece.heading_logged {
            let courses: Vec<_> = piece
                .fixes
                .iter()
                .filter(|fix| fix.found)
                .map(|fix| (fix.t, fix.speed, fix.course))
                .collect();
            let main = &mut piece.main;
            let mut headings: Vec<(f64, f64)> = main
                .t
                .iter()
                .zip(&main.attitude)
                .map(|(t, a)| (*t, a[2]))
                .collect();
            let aligned = attitude::align(&mut headings, &courses);
            for (attitude, (_, heading)) in main.attitude.iter_mut().zip(headings) {
                attitude[2] = if aligned { heading } else { f64::NAN };
            }
        }
        Ok(piece)
    }

    fn found(&self) -> usize {
        self.fixes.iter().filter(|fix| fix.found).count()
    }
}

/// Unfinds the fixes far from those on both sides of them, which agree: those of damaged frames
/// that still read as frames
fn lost_leaps(fixes: &mut [Fix]) {
    let leaps = |a: &Fix, b: &Fix| {
        let north = (b.latitude - a.latitude).to_radians() * EARTH_RADIUS;
        let east =
            (b.longitude - a.longitude).to_radians() * EARTH_RADIUS * a.latitude.to_radians().cos();
        north.hypot(east) > NEVER_FLOWN * (b.t - a.t).abs().max(1.0)
    };
    let found: Vec<usize> = (0..fixes.len()).filter(|&i| fixes[i].found).collect();
    let mut lost = Vec::new();
    for (i, window) in found.windows(3).enumerate() {
        let [before, fix, after] = [&fixes[window[0]], &fixes[window[1]], &fixes[window[2]]];
        if leaps(before, fix) && leaps(fix, after) && !leaps(before, after) {
            lost.push(found[i + 1]);
        }
    }
    // The first or the last, with one side only: far from the two next to it, which agree
    if let [first, second, third, ..] = found[..] {
        let [.., third_last, second_last, last] = found[..] else {
            unreachable!()
        };
        for [end, next, then] in [[first, second, third], [last, second_last, third_last]] {
            if leaps(&fixes[end], &fixes[next]) && !leaps(&fixes[next], &fixes[then]) {
                lost.push(end);
            }
        }
    }
    for i in lost {
        fixes[i].found = false;
    }
}

/// When a log started, if the flight controller knew the time: the GPS sets it, else it starts
/// at year 0
fn start_date(header: &Header) -> Option<DateTime<Utc>> {
    let date = DateTime::parse_from_rfc3339(header.get("Log start datetime")?).ok()?;
    let date = date.with_timezone(&Utc);
    (date.timestamp() > 946_684_800).then_some(date)
}

/// The logs of one flight, one after the other on the flight controller's clock
struct Flight {
    pieces: Vec<Piece>,
    /// Seconds of the clock of the first frame
    start: f64,
    /// Seconds of the last since the first
    end: f64,
}

/// How many of each list of a log's frames were read by a time
#[derive(Default)]
struct Kept {
    fixes: usize,
    home: usize,
    modes: usize,
    wind: usize,
    events: usize,
}

impl Kept {
    fn of(piece: &Piece) -> Self {
        Kept {
            fixes: piece.fixes.len(),
            home: piece.home.len(),
            modes: piece.modes.len(),
            wind: piece.wind.len(),
            events: piece.events.len(),
        }
    }

    /// Leaves what was read after
    fn cut(&self, piece: &mut Piece) {
        piece.fixes.truncate(self.fixes);
        piece.home.truncate(self.home);
        piece.modes.truncate(self.modes);
        piece.wind.truncate(self.wind);
        piece.events.truncate(self.events);
    }
}

impl Flight {
    /// The logs that follow on the same clock, of those the GPS saw longest; of the longest if
    /// it never found where it was
    fn of(pieces: Vec<Piece>) -> Option<Self> {
        let mut flights: Vec<Vec<Piece>> = Vec::new();
        for piece in pieces {
            match flights.last_mut() {
                Some(flight) if flight.last().is_some_and(|last| piece.start >= last.end) => {
                    flight.push(piece);
                }
                _ => flights.push(vec![piece]),
            }
        }
        let found = |flight: &Vec<Piece>| flight.iter().map(Piece::found).sum::<usize>();
        // The time it logged, not the pauses between: two short logs far apart on the same
        // clock are not a long flight
        let length = |flight: &Vec<Piece>| {
            let seconds: f64 = flight.iter().map(|piece| piece.end - piece.start).sum();
            (seconds * 1000.0) as u64
        };
        let pieces = flights.into_iter().max_by_key(|f| (found(f), length(f)))?;
        let start = pieces[0].start;
        let end = pieces.last()?.end;
        Some(Flight {
            end: end - start,
            start,
            pieces,
        })
    }

    /// A track of values of the logs, in seconds since the first frame
    fn track(&self, values: impl Fn(&Piece) -> Track) -> Track {
        let start = self.start;
        let mut track: Track = self
            .pieces
            .iter()
            .flat_map(|piece| values(piece).into_iter().map(move |(t, v)| (t - start, v)))
            .filter(|(_, v)| v.is_finite())
            .collect();
        track.sort_by(|a, b| a.0.total_cmp(&b.0));
        track
    }

    /// The values of the main frames of all the logs, one after the other
    fn main(&self, value: impl Fn(&Main) -> &[f64]) -> Vec<f64> {
        let values = self.pieces.iter().map(|piece| value(&piece.main));
        values.flat_map(|values| values.iter().copied()).collect()
    }

    fn date(&self) -> Option<DateTime<Utc>> {
        let piece = self.pieces.iter().find(|piece| piece.started.is_some())?;
        let since = piece.start - self.start;
        Some(piece.started? - chrono::TimeDelta::milliseconds((since * 1000.0).round() as i64))
    }

    fn meta(&self, importer: &dyn Importer) -> LogMeta {
        let first = &self.pieces[0];
        LogMeta {
            source: Source {
                format: importer.id().to_owned(),
                format_name: Some(importer.format().to_owned()),
                format_version: None,
                importer: IMPORTER.to_owned(),
                sha256: None,
                recorded_by: Some(RecordedBy::Aircraft),
                rounded: false,
            },
            aircraft: Aircraft {
                name: first.craft.clone(),
                manufacturer: None,
                model: first.firmware.name().map(str::to_owned),
                serial: None,
                firmware: first.revision.clone(),
                airframe: None,
            },
            tuning: first.limits.clone(),
            ..LogMeta::default()
        }
    }

    /// The main frames, each recorded, and the fixes of the GPS
    fn streams(&self) -> Vec<Stream> {
        let mut streams = Vec::new();
        let start = self.start;
        let mut main = BTreeMap::new();
        let t: Vec<f64> = self.main(|m| &m.t).into_iter().map(|t| t - start).collect();
        let angle = |i: usize| {
            let values = self.pieces.iter().flat_map(|piece| &piece.main.attitude);
            values.map(|attitude| attitude[i]).collect::<Vec<f64>>()
        };
        // Between two frames, the model turns the shortest way, smooth through a flip
        insert(&mut main, Channel::Attitude(Angle::Roll), Some(angle(0)));
        insert(&mut main, Channel::Attitude(Angle::Pitch), Some(angle(1)));
        insert(
            &mut main,
            Channel::Attitude(Angle::Yaw),
            headings(Some(angle(2))),
        );
        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        insert(
            &mut main,
            battery(BatteryChannel::Voltage),
            Some(self.main(|m| &m.voltage)),
        );
        let some = |values: Vec<f64>| {
            values
                .iter()
                .any(|v| *v != 0.0 && !v.is_nan())
                .then_some(values)
        };
        insert(
            &mut main,
            battery(BatteryChannel::Current),
            some(self.main(|m| &m.current)),
        );
        insert(
            &mut main,
            Channel::Signal(Link::Uplink),
            some(self.main(|m| &m.signal)),
        );
        for (i, stick) in [Stick::Roll, Stick::Pitch, Stick::Yaw, Stick::Throttle]
            .into_iter()
            .enumerate()
        {
            let values = self.main(|m| &m.sticks[i]);
            insert(&mut main, Channel::Stick(stick), Some(values));
        }
        // Above where it armed: of the barometer, else of the GPS from where it first found
        // itself
        let baro = self.main(|m| &m.baro);
        let has_baro = baro.iter().any(|v| !v.is_nan());
        insert(
            &mut main,
            Channel::HeightAboveTakeoff,
            has_baro.then_some(baro),
        );
        let tuning: BTreeSet<Channel> = self
            .pieces
            .iter()
            .flat_map(|piece| piece.tuning.iter().copied())
            .collect();
        for channel in tuning {
            let values: Vec<f64> = self
                .pieces
                .iter()
                .flat_map(
                    |piece| match piece.tuning.iter().position(|c| *c == channel) {
                        Some(i) => piece.main.tuning[i].clone(),
                        None => vec![f64::NAN; piece.main.t.len()],
                    },
                )
                .collect();
            // The outputs of a flight controller that has no servo on them never move
            let unused = matches!(channel, Channel::Servo(_))
                && values.iter().all(|v| v.is_nan() || *v == values[0]);
            if !unused {
                insert(&mut main, channel, Some(values));
            }
        }
        if !main.is_empty() {
            streams.push(Stream::sampled("main", t, main));
        }

        let fixes: Vec<&Fix> = self.pieces.iter().flat_map(|piece| &piece.fixes).collect();
        if !fixes.iter().any(|fix| fix.found) {
            // Nothing of a GPS that never found where it was: it would only draw nowhere
            return streams;
        }
        let t: Vec<f64> = fixes.iter().map(|fix| fix.t - start).collect();
        let found = |value: fn(&Fix) -> f64| -> Vec<f64> {
            let value = |fix: &&Fix| if fix.found { value(fix) } else { f64::NAN };
            fixes.iter().map(value).collect()
        };
        let mut gps = BTreeMap::new();
        let altitude = found(|f| f.altitude);
        insert(&mut gps, Channel::Latitude, Some(found(|f| f.latitude)));
        insert(&mut gps, Channel::Longitude, Some(found(|f| f.longitude)));
        if !has_baro {
            let ground = altitude.iter().copied().find(|a| a.is_finite());
            let height = altitude.iter().map(|a| a - ground.unwrap_or(f64::NAN));
            insert(
                &mut gps,
                Channel::HeightAboveTakeoff,
                Some(height.collect()),
            );
        }
        insert(&mut gps, Channel::AltitudeMsl, Some(altitude));
        let home = |i: usize| {
            let home = self.track(|piece| {
                let home = piece.home.iter();
                home.map(|h| (h.0, if i == 0 { h.1 } else { h.2 }))
                    .collect()
            });
            t.iter().map(|&t| tracks::held_at(&home, t)).collect()
        };
        insert(&mut gps, Channel::HomeLatitude, Some(home(0)));
        insert(&mut gps, Channel::HomeLongitude, Some(home(1)));
        insert(
            &mut gps,
            Channel::Velocity(Axis::North),
            Some(found(|f| f.velocity[0])),
        );
        insert(
            &mut gps,
            Channel::Velocity(Axis::East),
            Some(found(|f| f.velocity[1])),
        );
        insert(
            &mut gps,
            Channel::VerticalSpeed,
            Some(found(|f| -f.velocity[2])),
        );
        let satellites = fixes.iter().map(|fix| fix.satellites).collect();
        insert(&mut gps, Channel::Satellites, Some(satellites));
        // INAV's estimate of the wind, held at each fix: its slow frames come now and then. It
        // stays at 0 where INAV doesn't work it out, as on a multirotor: none then, rather than
        // a calm
        let worked_out = |piece: &Piece| piece.wind.iter().any(|(_, w)| w != &[0.0, 0.0]);
        if self.pieces.iter().any(worked_out) {
            let along = |i: usize| -> Vec<f64> {
                let track = self
                    .track(|piece| piece.wind.iter().map(|(t, w)| (*t, w[i] / 100.0)).collect());
                t.iter().map(|&t| tracks::held_at(&track, t)).collect()
            };
            let (speed, from) = crate::table::winds(&along(0), &along(1));
            insert(&mut gps, Channel::WindSpeed, Some(speed));
            insert(&mut gps, Channel::WindDirection, Some(from));
        }
        if !gps.is_empty() {
            streams.push(Stream::sampled("gps", t, gps));
        }
        streams
    }

    /// The states, each at the times it changes
    fn states(&self) -> Vec<(Channel, States)> {
        let mut states = Vec::new();
        // Armed within each log, disarmed between them
        let mut armed: Track = Vec::new();
        for (i, piece) in self.pieces.iter().enumerate() {
            armed.push((piece.start - self.start, 1.0));
            if i + 1 < self.pieces.len() {
                armed.push((piece.end - self.start, 0.0));
            }
        }
        let changes = tracks::changes(&armed, self.end);
        states.push((
            Channel::MotorsOn,
            tracks::state(&changes, |on| StateValue::bool(on > 0.0)),
        ));
        let firmware = self.pieces[0].firmware;
        // The flight modes alone: a switch of the beeper or of the OSD changes none
        let modes = self.track(|piece| {
            (piece.modes.iter())
                .map(|(t, flags, _)| (*t, codes::mode_bits(firmware, *flags) as f64))
                .collect()
        });
        let changes = tracks::changes(&modes, self.end);
        if !changes.is_empty() {
            let states_of = tracks::state(&changes, |flags| {
                let (label, category) = codes::flight_mode(firmware, flags as u64);
                StateValue::new(label, category).with_code(flags as i64)
            });
            states.push((Channel::FlightMode, states_of));
        }
        states
    }

    fn events(&self) -> Vec<Event> {
        let last = self.end;
        let mut events = Vec::new();
        let mut push = |t: f64, kind, severity, message: String| {
            events.push(Event {
                t: (t - self.start).clamp(0.0, last),
                kind,
                severity,
                message: Some(message),
                value: None,
                count: 1,
                origin: EventOrigin::Recorded,
            });
        };
        for piece in &self.pieces {
            // The last value of each setting changed in flight, first the header's
            let mut adjusted = piece.settings.clone();
            for (t, event) in &piece.events {
                match *event {
                    decode::Event::Disarm(reason) => {
                        let (severity, message) = codes::disarm(piece.firmware, reason);
                        push(*t, EventKind::Message, severity, message);
                    }
                    decode::Event::Adjustment(function, value) => {
                        let name = codes::adjustment(piece.firmware, function)
                            .map_or_else(|| format!("Setting {function}"), str::to_owned);
                        let shown = |value: f64| format!("{}", (value * 100.0).round() / 100.0);
                        let message = match adjusted.insert(function, value) {
                            Some(before) if before != value => {
                                format!("{name}: {} → {}", shown(before), shown(value))
                            }
                            _ => format!("{name}: {}", shown(value)),
                        };
                        push(*t, EventKind::Setting, Severity::Info, message);
                    }
                    _ => {}
                }
            }
            // Each phase of the failsafe as it starts
            let mut was = 0;
            for &(t, _, phase) in &piece.modes {
                if phase != was {
                    if let Some((what, takes_over)) = codes::failsafe(piece.firmware, phase) {
                        let kind = match takes_over {
                            true => EventKind::AutomaticAction,
                            false => EventKind::Message,
                        };
                        push(t, kind, Severity::Warning, what.to_owned());
                    }
                    was = phase;
                }
            }
        }
        events.sort_by(|a, b| a.t.total_cmp(&b.t));
        events
    }
}

#[cfg(test)]
mod tests {
    use super::decode::tests::{end, frame, header, signed, unsigned};
    use super::*;
    use dronerefly_model::{BodyAxis, MotorChannel, Term};

    const FIELDS: [&str; 11] = [
        "rcCommand[0]",
        "rcCommand[1]",
        "rcCommand[2]",
        "rcCommand[3]",
        "vbatLatest",
        "gyroADC[0]",
        "gyroADC[1]",
        "gyroADC[2]",
        "accSmooth[0]",
        "accSmooth[1]",
        "accSmooth[2]",
    ];

    /// An aircraft armed for 30 s, level, that flies north at 10 m/s from Paris and climbs 10 m,
    /// the pitch stick half forward, in angle mode from 20 s, then disarmed by its switch
    fn log() -> Vec<u8> {
        let mut log = header(&FIELDS, true);
        let (home_lat, home_lon) = (488_566_000, 23_522_000);
        log.extend(frame(b'H', &[home_lat, home_lon]));
        // Armed: its modes, its state, its failsafe's phase
        let slow = |modes: u32| [vec![b'S'], unsigned(modes), unsigned(0), unsigned(0)].concat();
        log.extend(slow(1));
        for i in 0..1500 {
            let micros = 1_000_000 + i * 20_000;
            log.extend(frame(
                b'I',
                &[micros, 0, 250, 100, 1500, 1680, 0, 0, 0, 0, 0, 2048],
            ));
            if i % 10 == 0 {
                let seconds = f64::from(i) * 0.02;
                // Its time after the main frame's, its coordinates from home
                log.push(b'G');
                log.extend([0, 12].into_iter().flat_map(unsigned));
                log.extend(signed((seconds * 898.3) as i32));
                log.extend(signed(0));
                log.extend(
                    [350 + (seconds * 10.0 / 3.0) as u32, 1000, 0]
                        .into_iter()
                        .flat_map(unsigned),
                );
            }
            if i == 1000 {
                log.extend(slow(1 | 1 << 1));
            }
        }
        log.extend([b'E', 15, 4]);
        log.extend(end());
        log
    }

    fn import(bytes: &[u8]) -> Result<FlightLog, ImportError> {
        BlackboxImporter.import(bytes, &ImportContext::default())
    }

    #[test]
    fn the_fields_of_tuning_are_in_the_axes_and_the_units_of_the_specification() {
        let fields = [
            "gyroADC[0]",
            "gyroADC[1]",
            "gyroADC[2]",
            "setpoint[0]",
            "setpoint[1]",
            "setpoint[2]",
            "axisP[0]",
            "axisP[1]",
            "debug[0]",
            "debug[1]",
            "debug[2]",
            "motor[0]",
            "eRPM[0]",
            "accSmooth[0]",
            "accSmooth[1]",
            "accSmooth[2]",
        ];
        let mut log = header(&fields, true);
        for line in [
            "motorOutput:158,2047",
            "debug_mode:6",
            "motor_poles:14",
            "pidsum_limit:500",
            "pidsum_limit_yaw:400",
            "gyro_lpf1_dyn_hz:250,500",
            "gyro_lpf1_static_hz:250",
            "gyro_lpf2_static_hz:500",
            "gyro_notch_hz:0,0",
            "dterm_lpf1_dyn_hz:0,150",
            "dterm_lpf1_static_hz:75",
            "dterm_lpf2_static_hz:0",
            "dyn_lpf_curve_expo:5",
            "dyn_notch_count:1",
            "dyn_notch_min_hz:150",
            "dyn_notch_max_hz:600",
            "rpm_filter_harmonics:3",
            "rpm_filter_min_hz:100",
            "gyro_lpf1_type:0",
            "gyro_lpf2_type:1",
            "dterm_notch_hz:200",
            "dterm_notch_cutoff:160",
            "yaw_lowpass_hz:100",
        ] {
            log.extend(format!("H {line}\n").into_bytes());
        }
        log.extend(frame(b'H', &[488_566_000, 23_522_000]));
        for i in 0..500 {
            // Turning about forward, left and up, all positive: the roll right, the nose down,
            // counterclockwise
            log.extend(frame(
                b'I',
                &[
                    1_000_000 + i * 20_000,
                    10,
                    20,
                    30,
                    12,
                    22,
                    32,
                    100,
                    -50,
                    11,
                    21,
                    31,
                    1047,
                    700,
                    0,
                    2048,
                    2048,
                ],
            ));
            if i % 10 == 0 {
                log.push(b'G');
                log.extend([0, 12].into_iter().flat_map(unsigned));
                log.extend(signed(i * 18));
                log.extend(signed(0));
                log.extend([350, 1000, 0].into_iter().flat_map(unsigned));
            }
        }
        log.extend(end());
        let log = import(&log).unwrap();
        let at = |channel| log.value_at(channel, 5.0).unwrap();
        let near = |channel, value: f64| {
            let at = at(channel);
            assert!(
                (at - value).abs() < 1e-3,
                "{}: {at}, not {value}",
                channel.id()
            );
        };
        near(Channel::Rate(Angle::Roll), 10.0);
        near(Channel::Rate(Angle::Pitch), -20.0);
        near(Channel::Rate(Angle::Yaw), -30.0);
        assert!(!log.is_computed(Channel::Rate(Angle::Yaw)));
        near(Channel::RateSetpoint(Angle::Pitch), -22.0);
        near(Channel::RateUnfiltered(Angle::Yaw), -31.0);
        // Over 10, in percent
        near(Channel::Pid(Term::P, Angle::Roll), 10.0);
        near(Channel::Pid(Term::P, Angle::Pitch), 5.0);
        near(Channel::PidSum(Angle::Roll), 10.0);
        // Their sum's limits, in the same scale
        let tuning = log.meta.tuning.clone().unwrap();
        assert_eq!(
            (tuning.pid_sum_limit, tuning.pid_sum_limit_yaw),
            (Some(50.0), Some(40.0))
        );
        // The filters, those off left out: the gyro's first lowpass follows the throttle, the D
        // term's stays put
        use dronerefly_model::{FilterInput::*, FilterKind::*};
        let filters: Vec<_> = (tuning.filters.iter())
            .map(|f| (f.input, f.kind, f.hz, f.max_hz, f.harmonics))
            .collect();
        assert_eq!(
            filters,
            [
                (Gyro, Lowpass, 250.0, Some(500.0), None),
                (Gyro, Lowpass, 500.0, None, None),
                (DTerm, Lowpass, 75.0, None, None),
                (DTerm, Notch, 200.0, None, None),
                (Yaw, Lowpass, 100.0, None, None),
                (Gyro, DynamicNotch, 150.0, Some(600.0), None),
                (Gyro, MotorNotch, 100.0, None, Some(3)),
            ]
        );
        use dronerefly_model::FilterShape;
        let shapes: Vec<_> = tuning.filters.iter().map(|f| f.shape).collect();
        assert_eq!(
            shapes[..2],
            [Some(FilterShape::Pt1), Some(FilterShape::Biquad)]
        );
        assert_eq!(tuning.filters[3].cutoff_hz, Some(160.0));
        // Half throttle, with the curve's expo: past the middle of its range
        let cutoff = tuning.filters[0].cutoff_at(0.5);
        assert!((cutoff - 406.25).abs() < 1e-9, "{cutoff}");
        // Over DShot's range, of 48 to 2047
        near(
            Channel::Motor(1, MotorChannel::Output),
            999.0 / 1999.0 * 100.0,
        );
        // 700 hundreds of electrical rpm over 7 pairs of poles
        near(Channel::Motor(1, MotorChannel::Rpm), 10_000.0);
        // 1 g up, 1 g left
        near(Channel::Acceleration(BodyAxis::Up), 9.80665);
        near(Channel::Acceleration(BodyAxis::Right), -9.80665);
        near(Channel::Acceleration(BodyAxis::Front), 0.0);
        assert_eq!(log.timeline(Channel::Rate(Angle::Roll)).unwrap().len(), 500);
    }

    #[test]
    fn a_flight_with_a_gps_opens() {
        let log = import(&log()).unwrap();
        let at = |channel, t| log.value_at(channel, t).unwrap();
        // Every main frame, 50 a second, and every fix of the GPS, 5 a second
        let records = |channel| log.timeline(channel).unwrap().len();
        assert_eq!(records(Channel::Attitude(Angle::Roll)), 1500);
        assert_eq!(records(Channel::Latitude), 150);
        assert_eq!(
            log.date_time(0.0).unwrap().to_rfc3339(),
            "2025-06-01T10:00:00+00:00"
        );
        assert_eq!(log.meta.aircraft.name.as_deref(), Some("Test"));
        assert_eq!(log.meta.aircraft.model.as_deref(), Some("Betaflight"));
        // North at 10 m/s, 10 m up
        assert!((at(Channel::Latitude, 20.0) - 48.8566 - 20.0 * 898.3e-7).abs() < 1e-6);
        assert!((at(Channel::HorizontalSpeed, 10.0) - 10.0).abs() < 1e-6);
        assert!((at(Channel::HeightAboveTakeoff, 29.8) - 9.9).abs() < 0.2);
        assert!((at(Channel::AltitudeMsl, 0.0) - 35.0).abs() < 1e-6);
        assert!((at(Channel::HomeLatitude, 5.0) - 48.8566).abs() < 1e-9);
        // Level, its heading the course
        assert!(at(Channel::Attitude(Angle::Roll), 10.0).abs() < 1e-6);
        let yaw = at(Channel::Attitude(Angle::Yaw), 10.0);
        assert!(yaw.min(360.0 - yaw) < 1e-6, "{yaw}");
        // The sticks: pitch forward, yaw left, throttle in the middle
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        assert!(near(at(Channel::Stick(Stick::Pitch), 10.0), 0.5));
        assert!(near(at(Channel::Stick(Stick::Yaw), 10.0), -0.2));
        assert!(near(at(Channel::Stick(Stick::Throttle), 10.0), 0.0));
        let voltage = Channel::Battery(BatteryId::Total, BatteryChannel::Voltage);
        assert!(near(at(voltage, 10.0), 16.8));
        let mode = |t| log.state_at(Channel::FlightMode, t).unwrap().label.clone();
        assert_eq!((mode(10.0), mode(25.0)), ("Acro".into(), "Angle".into()));
        assert_eq!(
            log.state_at(Channel::MotorsOn, 10.0),
            Some(&StateValue::bool(true))
        );
        let disarmed = log
            .events()
            .iter()
            .find(|e| e.message.as_deref() == Some("Disarmed: switch"));
        assert!(disarmed.is_some_and(|e| (e.t - 29.9).abs() < 0.2));
    }

    #[test]
    fn the_sticks_received_are_read_before_those_taken() {
        let mut fields = FIELDS.to_vec();
        fields.extend(["rcData[0]", "rcData[1]", "rcData[2]", "rcData[3]"]);
        let mut bytes = header(&fields, true);
        bytes.extend(frame(b'H', &[488_566_000, 23_522_000]));
        for i in 0..100 {
            // Taken: the expo and a return home pitching down; received: the pilot's sticks
            let main = [i * 20_000, 0, -500, 100, 1500, 1680, 0, 0, 0, 0, 0, 2048];
            bytes.extend(frame(
                b'I',
                &[&main[..], &[1750, 1500, 1250, 1000]].concat(),
            ));
            bytes.extend([b'G', 0, 12, 0, 0, 0, 0, 0]);
        }
        bytes.extend(end());
        let log = import(&bytes).unwrap();
        let at = |stick| log.value_at(Channel::Stick(stick), 1.0).unwrap();
        assert!((at(Stick::Roll) - 0.5).abs() < 1e-6);
        assert!(at(Stick::Pitch).abs() < 1e-6);
        assert!((at(Stick::Yaw) + 0.5).abs() < 1e-6);
        assert!((at(Stick::Throttle) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_fix_that_leaps_away_and_back_is_lost() {
        let fix = |t: f64, latitude: f64| Fix {
            t,
            satellites: 12.0,
            latitude,
            longitude: 2.35,
            altitude: 35.0,
            velocity: [0.0; 3],
            speed: 0.0,
            course: 0.0,
            found: true,
        };
        // 10 m a second north, a fix at 35° then back, the last one far again
        let mut fixes: Vec<_> = (0..10)
            .map(|i| fix(f64::from(i), 48.0 + f64::from(i) * 9e-5))
            .collect();
        fixes[4].latitude = 35.0;
        fixes[9].latitude = 10.0;
        lost_leaps(&mut fixes);
        let found: Vec<_> = fixes.iter().map(|f| f.found).collect();
        assert_eq!(
            found,
            [true, true, true, true, false, true, true, true, true, false]
        );
    }

    #[test]
    fn the_wind_inav_estimates_is_where_it_comes_from_held_at_each_fix() {
        let wind = |logged: bool| {
            // Its slow frames with the wind
            let header = String::from_utf8(header(&FIELDS, true)).unwrap();
            let header = header
                .replace(
                    "flightModeFlags,stateFlags,failsafePhase",
                    "flightModeFlags,wind[0],wind[1],wind[2]",
                )
                .replace("S signed:0,0,0", "S signed:0,1,1,1")
                .replace("S predictor:0,0,0", "S predictor:0,0,0,0")
                .replace("S encoding:1,1,1", "S encoding:1,0,0,0");
            let mut log = header.into_bytes();
            log.extend(frame(b'H', &[488_566_000, 23_522_000]));
            for i in 0..500 {
                let main = [
                    1_000_000 + i * 20_000,
                    0,
                    0,
                    0,
                    1000,
                    1680,
                    0,
                    0,
                    0,
                    0,
                    0,
                    2048,
                ];
                log.extend(frame(b'I', &main));
                if i % 10 == 0 {
                    log.push(b'G');
                    log.extend([0, 12].into_iter().flat_map(unsigned));
                    log.extend(signed(i * 10));
                    log.extend(signed(0));
                    log.extend([350, 1000, 0].into_iter().flat_map(unsigned));
                }
                // Now and then: blowing to the south-west at 3 and 4 m/s, from the north-east
                if i % 170 == 0 {
                    let (north, east) = if logged { (-300, -400) } else { (0, 0) };
                    let slow = [
                        vec![b'S'],
                        unsigned(0),
                        signed(north),
                        signed(east),
                        signed(0),
                    ];
                    log.extend(slow.concat());
                }
            }
            log.extend(end());
            let flight = import(&log).unwrap();
            let at = |channel| flight.value_at(channel, 5.0);
            (at(Channel::WindSpeed), at(Channel::WindDirection))
        };
        let (speed, from) = wind(true);
        assert!((speed.unwrap() - 5.0).abs() < 1e-6);
        assert!((from.unwrap() - 53.13).abs() < 0.01);
        // Never worked out, on a multirotor: none, rather than a calm
        assert_eq!(wind(false), (None, None));
    }

    #[test]
    fn a_setting_changed_in_flight_is_an_event_with_its_value_before() {
        let mut log = header(&FIELDS, true);
        // Where the roll's PID start from
        log.extend(b"H rollPID:42,80,30\n");
        let adjusted =
            |function: u8, value: i32| [b"E\x0d".as_slice(), &[function], &signed(value)].concat();
        for i in 0..100 {
            let micros = 1_000_000 + i * 20_000;
            log.extend(frame(
                b'I',
                &[micros, 0, 0, 0, 1500, 1680, 0, 0, 0, 0, 0, 2048],
            ));
            // Roll P raised twice from the radio, then a float value
            match i {
                20 => log.extend(adjusted(18, 45)),
                40 => log.extend(adjusted(18, 48)),
                60 => {
                    log.extend([b"E\x0d".as_slice(), &[0x80 | 24], &0.25f32.to_le_bytes()].concat())
                }
                _ => {}
            }
        }
        log.extend(end());
        let log = import(&log).unwrap();
        let settings: Vec<_> = (log.events().iter())
            .filter(|e| e.kind == EventKind::Setting)
            .map(|e| ((e.t * 100.0).round() / 100.0, e.message.clone().unwrap()))
            .collect();
        assert_eq!(
            settings,
            [
                (0.42, "Roll P: 42 → 45".to_owned()),
                (0.82, "Roll P: 45 → 48".to_owned()),
                (1.22, "Horizon strength: 0.25".to_owned()),
            ]
        );
    }

    #[test]
    fn past_the_last_main_frame_of_a_log_cut_short_nothing_is_read() {
        let slow = |modes: u32, phase: u32| {
            [vec![b'S'], unsigned(modes), unsigned(0), unsigned(phase)].concat()
        };
        let log = |ended: bool| {
            let mut log = header(&FIELDS, true);
            log.extend(slow(1, 0));
            for i in 0..100 {
                let micros = 1_000_000 + i * 20_000;
                log.extend(frame(
                    b'I',
                    &[micros, 0, 0, 0, 1500, 1680, 0, 0, 0, 0, 0, 2048],
                ));
            }
            // Angle mode, the failsafe and a disarming: the end of the log, or the bytes of an
            // older one past it
            log.extend(slow(1 | 1 << 1, 4));
            log.extend([b"E\x0f".as_slice(), &unsigned(4)].concat());
            if ended {
                log.extend(end());
            }
            log
        };
        let messages = |log: &FlightLog| -> Vec<String> {
            (log.events().iter())
                .filter_map(|e| e.message.clone())
                .collect()
        };
        let cut = import(&log(false)).unwrap();
        assert!(messages(&cut).is_empty(), "{:?}", messages(&cut));
        assert_eq!(cut.states(Channel::FlightMode).unwrap().values.len(), 1);
        let ended = import(&log(true)).unwrap();
        assert!(messages(&ended).contains(&"Disarmed: switch".to_owned()));
    }

    #[test]
    fn of_flights_without_a_gps_the_one_that_logged_longest_is_read_not_the_one_spread_widest() {
        // A frame a second: further apart, the decoder takes them as damaged
        let session = |seconds: std::ops::RangeInclusive<i32>| {
            let mut log = header(&FIELDS, false);
            for t in seconds {
                log.extend(frame(
                    b'I',
                    &[t * 1_000_000, 0, 0, 0, 1000, 1680, 0, 0, 0, 0, 0, 2048],
                ));
            }
            log.extend(end());
            log
        };
        // Two logs of 2 s and 1 s on the same clock, 90 s apart, then 45 s after a restart
        let mut file = session(10..=12);
        file.extend(session(100..=101));
        file.extend(session(5..=50));
        let flight = import(&file).unwrap();
        assert!(
            (flight.summary.duration - 45.0).abs() < 1.0,
            "{}",
            flight.summary.duration
        );
    }

    #[test]
    fn a_log_without_a_gps_opens_without_positions() {
        let mut log = header(&FIELDS, false);
        for i in 0..3 {
            log.extend(frame(
                b'I',
                &[
                    1_000_000 + i * 20_000,
                    0,
                    0,
                    0,
                    1000,
                    1680,
                    0,
                    0,
                    0,
                    0,
                    0,
                    2048,
                ],
            ));
        }
        log.extend(end());
        let flight = import(&log).unwrap();
        assert!(!flight.has(Channel::Latitude));
        assert!(flight.has(Channel::Attitude(Angle::Roll)));
        assert_eq!(
            dronerefly_model::LogKind::of(&flight.meta),
            dronerefly_model::LogKind::Fpv
        );
        assert!(import(b"H Product:Blackbox flight data recorder by Nicholas Sherlock\n").is_err());
        assert_eq!(
            BlackboxImporter.sniff("LOG00001.BFL", &log),
            Confidence::Sure
        );
        assert_eq!(
            BlackboxImporter.sniff("flight.txt", b"Date,Time"),
            Confidence::No
        );
    }
}
