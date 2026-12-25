//! The flight logs of Autel's apps, a file per flight in their `FlightLog` folder: a header, then
//! the records one after the other, each a byte that tells its type then its values, little-endian.
//!
//! - The full records tell all there is. Between them come others, about four times as many, with
//!   the motion and the sticks alone: they repeat the position of the last full one, which is only
//!   read from those.
//! - A flight without GNSS has records of its own, the same without the positions.
//! - The angles of the aircraft are in radians, those of the gimbal in degrees.
//! - What the format leaves unsaid, such as which way a speed is positive, is read from the flight
//!   itself rather than guessed. The distances to obstacles are left out: their unit isn't known.

use std::collections::BTreeMap;

use dronerefly_model::{
    Aircraft, Angle, Axis, BatteryChannel, BatteryId, BatteryInfo, Channel, Event, EventKind,
    EventOrigin, Flight, FlightData, Link, LogMeta, RecordedBy, Reported, Severity, Source,
    StateValue, States, Stick, Stream, Values,
};
use jiff::tz::Offset;
use jiff::Timestamp;

use crate::sticks::{correlation, left_follows};
use crate::table::{headings, insert, negated, on_ground, volts, without_zeros};
use crate::{Confidence, ImportContext, ImportError, Importer, Needs, IMPORTER};

mod codes;
mod decode;

use decode::{Header, Log, Media, Motion, Status, MAGIC};

pub struct AutelImporter;

impl Importer for AutelImporter {
    fn id(&self) -> &'static str {
        "autel"
    }

    fn format(&self) -> &'static str {
        "Autel flight log"
    }

    fn sniff(&self, _name: &str, head: &[u8]) -> Confidence {
        match head.starts_with(MAGIC) {
            true => Confidence::Sure,
            false => Confidence::No,
        }
    }

    fn needs(&self, _bytes: &[u8]) -> Result<Needs, ImportError> {
        Ok(Needs::Nothing)
    }

    fn import(&self, bytes: &[u8], _ctx: &ImportContext) -> Result<Flight, ImportError> {
        let log = Log::read(bytes).map_err(ImportError::Parse)?;
        let mut data = FlightData {
            meta: meta(&log, self),
            start: start(&log.header),
            streams: vec![Stream::sampled(
                "frames",
                log.motions.iter().map(|motion| motion.t).collect(),
                motion(&log),
            )],
        };
        let t: Vec<f64> = log.statuses.iter().map(|status| status.t).collect();
        let status = status(&log.statuses);
        if !status.is_empty() {
            data.streams
                .push(Stream::sampled("status", t.clone(), status));
        }
        let modes = || log.statuses.iter().map(|status| status.flight_mode);
        for (channel, value) in [
            (
                Channel::FlightMode,
                codes::flight_mode as fn(u8) -> StateValue,
            ),
            // Disarmed, or its motors turning before it takes off
            (Channel::OnGround, |mode| on_ground(mode > 1)),
            (Channel::MotorsOn, |mode| StateValue::bool(mode != 0)),
        ] {
            data.push_state(channel, States::from_frames(&t, modes().map(value)));
        }
        let (recording, mut events) = media(&log);
        if warnings_hold(&log.statuses) {
            let warnings = || log.statuses.iter().map(|status| status.warnings);
            for (flag, on) in codes::FLAGS {
                let values = warnings().map(|warnings| StateValue::bool(on(warnings)));
                data.push_state(Channel::Flag(flag), States::from_frames(&t, values));
            }
            // On without a cause: the log doesn't tell why
            let values = warnings().map(|warnings| StateValue::bool(warnings & codes::GNSS == 0));
            data.push_state(Channel::GnssUnused, States::from_frames(&t, values));
            events.extend(messages(&log.statuses));
        }
        data.push_state(Channel::CameraRecording, recording);
        data.push_events(events);
        Flight::try_new(data).map_err(|error| ImportError::Parse(error.to_string()))
    }
}

/// The date the times count from, none of an app that didn't know it
fn start(header: &Header) -> Option<Timestamp> {
    let date = Timestamp::from_millisecond(i64::try_from(header.start).ok()?).ok()?;
    (2010..2100)
        .contains(&Offset::UTC.to_datetime(date).year())
        .then_some(date)
}

fn meta(log: &Log, importer: &dyn Importer) -> LogMeta {
    let header = &log.header;
    let text = |text: &str| (!text.is_empty()).then(|| text.to_owned());
    let positive = |value: f64| (value.is_finite() && value > 0.0).then_some(value);
    // Before the first message of the battery, all its values are 0
    let battery = log.statuses.iter().find(|status| status.voltage > 0.0);
    let not_zero = |value: Option<u32>| value.filter(|value| *value > 0);
    let located = log.statuses.iter().any(|status| status.position.is_some());
    LogMeta {
        source: Source {
            format: importer.id().to_owned(),
            format_name: Some(importer.format().to_owned()),
            format_version: Some(log.version.to_string()),
            importer: IMPORTER.to_owned(),
            sha256: None,
            recorded_by: Some(RecordedBy::App),
            rounded: false,
        },
        aircraft: Aircraft {
            name: None,
            manufacturer: Some("Autel".to_owned()),
            model: codes::model(header.drone_type).map(str::to_owned),
            serial: text(&header.aircraft_serial),
            firmware: None,
            airframe: None,
        },
        batteries: vec![BatteryInfo {
            id: BatteryId::Total,
            serial: text(&header.battery_serial),
            cell_count: battery.map(|b| b.cells.len() as u8).filter(|n| *n > 0),
            cycle_count: not_zero(battery.map(|b| b.discharges)),
            full_capacity: not_zero(battery.map(|b| b.full_capacity)),
            health: None,
            firmware: None,
        }],
        address: text(&header.location),
        // Not known to count the summer time: the place of the flight tells better where it is
        utc_offset: utc_offset(header.time_zone).filter(|_| !located),
        reported: Some(Reported {
            duration: positive(f64::from(header.duration)),
            distance_traveled: positive(header.distance),
            max_height: positive(header.max_height),
            photos: Some(u32::from(header.photos)),
            video_time: Some(f64::from(header.video_time)),
            ..Reported::default()
        }),
        ..LogMeta::default()
    }
}

/// Seconds a time zone is ahead of UTC, from milliseconds, or from hours: zones are at least 15
/// minutes apart, so no value is one in both. 0 can also be that of an app that didn't know it.
fn utc_offset(zone: i32) -> Option<i32> {
    const HOURS: i32 = 14;
    const QUARTER: i32 = 900_000;
    match zone {
        0 => None,
        hours if hours.abs() <= HOURS => Some(hours * 3600),
        ms if ms % QUARTER == 0 && ms.abs() <= HOURS * 3_600_000 => Some(ms / 1000),
        _ => None,
    }
}

/// What every record tells: the motion of the aircraft and of its gimbal, and the sticks
fn motion(log: &Log) -> BTreeMap<Channel, Values> {
    let mut series = BTreeMap::new();
    let mut add = |channel, values| insert(&mut series, channel, values);
    let motions = &log.motions;
    let column = |value: fn(&Motion) -> f64| Some(motions.iter().map(value).collect::<Vec<_>>());

    add(Channel::HeightAboveTakeoff, column(|m| m.height));
    add(
        Channel::HorizontalSpeed,
        column(|m| m.speed[0].hypot(m.speed[1])),
    );
    let north_and_east = along_north_and_east(&log.statuses);
    if north_and_east {
        add(Channel::Velocity(Axis::North), column(|m| m.speed[0]));
        add(Channel::Velocity(Axis::East), column(|m| m.speed[1]));
    }
    let vertical = column(|m| m.speed[2]);
    let vertical = match positive_up(motions) {
        true => vertical,
        false => negated(vertical),
    };

    add(
        Channel::Attitude(Angle::Pitch),
        column(|m| m.attitude[0].to_degrees()),
    );
    add(
        Channel::Attitude(Angle::Roll),
        column(|m| m.attitude[1].to_degrees()),
    );
    add(
        Channel::Attitude(Angle::Yaw),
        headings(column(|m| m.attitude[2].to_degrees())),
    );
    let pitch = column(|m| m.gimbal[0]);
    let pitch = match gimbal_positive_down(motions) {
        true => negated(pitch),
        false => pitch,
    };
    add(Channel::Gimbal(Angle::Pitch), pitch);
    add(Channel::Gimbal(Angle::Roll), column(|m| m.gimbal[1]));
    add(
        Channel::Gimbal(Angle::Yaw),
        headings(column(|m| m.gimbal[2])),
    );

    let speeds = |axis: usize| -> Option<Vec<f64>> {
        north_and_east.then(|| motions.iter().map(|m| m.speed[axis]).collect())
    };
    for (stick, values) in sticks(motions, vertical.as_deref(), speeds(0), speeds(1)) {
        add(Channel::Stick(stick), Some(values));
    }
    add(Channel::VerticalSpeed, vertical);
    series
}

/// The four sticks, from the two physical ones. The log doesn't tell surely which axis does what nor
/// which way it counts: the aircraft does, which climbs with the throttle, turns with the yaw and
/// goes where the two others send it. Where it doesn't show it, as in mode 2, the right stick
/// counting down to the right and to the front.
fn sticks(
    motions: &[Motion],
    climb: Option<&[f64]>,
    north: Option<Vec<f64>>,
    east: Option<Vec<f64>>,
) -> Vec<(Stick, Vec<f64>)> {
    // All at 0 where the remote isn't there to tell them
    if motions.iter().all(|m| m.sticks == [0; 4]) {
        return Vec::new();
    }
    let axis = |axis: usize, sign: f64| -> Vec<f64> {
        motions.iter().map(|m| sign * m.stick(axis) + 0.0).collect()
    };
    let (left_h, left_v) = (axis(0, 1.0), axis(1, 1.0));
    let (right_h, right_v) = (axis(2, -1.0), axis(3, -1.0));

    let mut turn = vec![f64::NAN];
    turn.extend(motions.windows(2).map(|pair| {
        let turn = (pair[1].attitude[2] - pair[0].attitude[2]).to_degrees();
        let seconds = pair[1].t - pair[0].t;
        match seconds > 0.0 {
            true => ((turn + 180.0).rem_euclid(360.0) - 180.0) / seconds,
            false => f64::NAN,
        }
    }));
    // The speeds to the front and to the right of the aircraft
    let own = north.zip(east).map(|(north, east)| {
        let speeds = motions.iter().zip(north.iter().zip(&east));
        let speeds = speeds.map(|(motion, (north, east))| {
            let (sin, cos) = motion.attitude[2].sin_cos();
            (north * cos + east * sin, east * cos - north * sin)
        });
        speeds.unzip::<f64, f64, Vec<_>, Vec<_>>()
    });
    let (front, right) = own.unzip();

    let (throttle, pitch) = match left_follows(Some(&left_v), Some(&right_v), climb) {
        true => (left_v, right_v),
        false => (right_v, left_v),
    };
    let (yaw, roll) = match left_follows(Some(&left_h), Some(&right_h), Some(&turn)) {
        true => (left_h, right_h),
        false => (right_h, left_h),
    };
    let along = |values: Vec<f64>, motion: Option<&[f64]>| {
        /// Under it, the stick moved too little to tell
        const CLEAR: f64 = 0.3;
        let against = motion.is_some_and(|motion| correlation(&values, motion) < -CLEAR);
        match against {
            true => values.into_iter().map(|value| 0.0 - value).collect(),
            false => values,
        }
    };
    vec![
        (Stick::Roll, along(roll, right.as_deref())),
        (Stick::Pitch, along(pitch, front.as_deref())),
        (Stick::Throttle, along(throttle, climb)),
        (Stick::Yaw, along(yaw, Some(&turn))),
    ]
}

/// Whether the first two speeds are along north and east, as the way between the positions: else
/// they are along the aircraft's own axes, and only tell how fast it flies
fn along_north_and_east(statuses: &[Status]) -> bool {
    /// Meters along a degree of latitude
    const DEGREE: f64 = 111_195.0;
    /// The cosine of the angle between both, on average
    const SAME_WAY: f64 = 0.8;
    let (mut along, mut total) = (0.0, 0.0);
    for pair in statuses.windows(2) {
        let (Some(from), Some(to)) = (pair[0].position, pair[1].position) else {
            continue;
        };
        let seconds = pair[1].t - pair[0].t;
        let [north, east] = [0, 1].map(|axis| (pair[0].speed[axis] + pair[1].speed[axis]) / 2.0);
        let up = (to[0] - from[0]) * DEGREE;
        let right = (to[1] - from[1]) * DEGREE * from[0].to_radians().cos();
        let product = up.hypot(right) * north.hypot(east);
        // Slower, the way is that of the rounding of the positions
        if seconds < 5.0 && north.hypot(east) > 2.0 && product.is_finite() {
            along += up * north + right * east;
            total += product;
        }
    }
    total > 0.0 && along > SAME_WAY * total
}

/// Whether the vertical speed is positive when the height grows: down, as the other two axes make
/// it, in a flight that doesn't show it
fn positive_up(motions: &[Motion]) -> bool {
    let climbs = motions.windows(2).map(|pair| {
        let speed = (pair[0].speed[2] + pair[1].speed[2]) / 2.0;
        (pair[1].height - pair[0].height) * speed
    });
    climbs.filter(|climb| climb.is_finite()).sum::<f64>() > 0.0
}

/// Whether the pitch of the gimbal is positive down: none of these cameras looks up more than 45°,
/// while most of them film straight down
fn gimbal_positive_down(motions: &[Motion]) -> bool {
    const HIGHEST: f64 = 45.0;
    let pitches = || motions.iter().map(|motion| motion.gimbal[0]);
    pitches().any(|pitch| pitch > HIGHEST) && !pitches().any(|pitch| pitch < -HIGHEST)
}

/// What the full records alone tell: the positions, the battery and the signals
fn status(statuses: &[Status]) -> BTreeMap<Channel, Values> {
    let mut series = BTreeMap::new();
    let mut add = |channel, values| insert(&mut series, channel, values);
    let column =
        |value: &dyn Fn(&Status) -> f64| Some(statuses.iter().map(value).collect::<Vec<_>>());
    let place = |position: Option<[f64; 2]>, axis: usize| position.map_or(f64::NAN, |p| p[axis]);

    add(Channel::Latitude, column(&|s| place(s.position, 0)));
    add(Channel::Longitude, column(&|s| place(s.position, 1)));
    add(Channel::HomeLatitude, column(&|s| place(s.home, 0)));
    add(Channel::HomeLongitude, column(&|s| place(s.home, 1)));
    let distance = |s: &Status| s.home.map_or(f64::NAN, |_| s.distance_to_home);
    add(Channel::DistanceToHome, column(&distance));
    add(
        Channel::ReturnHomeHeight,
        column(&|s| s.return_height).map(without_zeros),
    );
    add(
        Channel::HeightLimit,
        column(&|s| s.height_limit).map(without_zeros),
    );
    add(Channel::GnssSatellites, column(&|s| s.satellites));
    // From 0 to 5 in some logs, in percent in others, which the model has no channel for
    let levels = column(&|s| s.gnss_level);
    add(
        Channel::GnssSignalLevel,
        levels.filter(|levels| !levels.iter().any(|level| *level > 5.0)),
    );
    let percent = |value: f64| if value <= 100.0 { value } else { f64::NAN };
    add(
        Channel::Signal(Link::Overall),
        column(&|s| percent(s.signal)),
    );

    let mut battery = |channel, value: &dyn Fn(&Status) -> f64| {
        // Before the first message of the battery, all its values are 0
        let sent = |s: &Status| match s.voltage > 0.0 {
            true => value(s),
            false => f64::NAN,
        };
        add(Channel::Battery(BatteryId::Total, channel), column(&sent));
    };
    battery(BatteryChannel::ChargeLevel, &|s| percent(s.charge));
    battery(BatteryChannel::RemainingCapacity, &|s| s.capacity);
    // In milliamperes, negative on some aircraft, which don't charge in flight
    battery(BatteryChannel::Current, &|s| s.current.abs() / 1000.0);
    battery(BatteryChannel::Temperature, &|s| {
        // Far more until the battery has measured it
        match (-60.0..=120.0).contains(&s.temperature) {
            true => s.temperature,
            false => f64::NAN,
        }
    });
    // In seconds: no more than two minutes at the most would be minutes, or nothing
    let longest = statuses.iter().map(|s| s.time_left).fold(0.0, f64::max);
    if (120.0..7200.0).contains(&longest) {
        battery(
            BatteryChannel::RemainingFlightTime,
            &|s| match s.time_left > 0.0 {
                true => s.time_left,
                false => f64::NAN,
            },
        );
    }
    // In percent, or only whether they are on
    let threshold = |value: f64| {
        if value > 1.0 {
            percent(value)
        } else {
            f64::NAN
        }
    };
    battery(BatteryChannel::LowThreshold, &|s| {
        threshold(s.low_threshold)
    });
    battery(BatteryChannel::CriticalThreshold, &|s| {
        threshold(s.critical_threshold)
    });
    let cells = statuses.iter().map(|s| s.cells.len()).max().unwrap_or(0);
    for cell in 0..cells {
        let voltage = |s: &Status| s.cells.get(cell).copied().unwrap_or(f64::NAN);
        add(
            Channel::Battery(
                BatteryId::Total,
                BatteryChannel::CellVoltage(cell as u8 + 1),
            ),
            volts(column(&voltage)),
        );
    }
    add(
        Channel::Battery(BatteryId::Total, BatteryChannel::Voltage),
        volts(column(&|s| s.voltage)),
    );
    series
}

/// Whether the warnings mean what they do in the messages of the aircraft, which the log doesn't
/// tell: they then say it has its position where it sees many satellites. Without that, as in a
/// flight without GNSS, they are left out.
fn warnings_hold(statuses: &[Status]) -> bool {
    /// Enough of them for a position, without a doubt
    const MANY: f64 = 12.0;
    let seen = || statuses.iter().filter(|s| s.satellites >= MANY);
    let agree = seen().filter(|s| s.warnings & codes::GNSS != 0).count();
    agree > 0 && agree * 10 >= seen().count() * 8
}

/// The warnings that aren't states of their own, each when it starts
fn messages(statuses: &[Status]) -> Vec<Event> {
    type Told = fn(&Status) -> Option<(Severity, &'static str)>;
    let told: [Told; 6] = [
        |s| codes::signal(s.warnings),
        |s| codes::area(s.warnings),
        |s| codes::heat(s.warnings),
        // Told in both places by some
        |s| codes::battery_heat(s.warnings).or_else(|| codes::battery(s.battery_state)),
        |s| codes::motors(s.more_warnings),
        |s| codes::gimbal(s.gimbal),
    ];
    let mut events = Vec::new();
    for told in told {
        let mut last = None;
        for status in statuses {
            let now = told(status);
            if let Some((severity, message)) = now.filter(|_| now != last) {
                events.push(Event {
                    t: status.t,
                    kind: EventKind::Message,
                    severity,
                    message: Some(message.to_owned()),
                    value: None,
                    count: 1,
                    origin: EventOrigin::Recorded,
                });
            }
            last = now;
        }
    }
    events
}

/// When the camera records a video, and the photos. Their dates are those of the clock the flight
/// starts at; one far out of the flight is another clock's, and tells nothing.
fn media(log: &Log) -> (States, Vec<Event>) {
    /// Seconds a file can be written after the last record
    const LATE: f64 = 60.0;
    let (first, last) = log.span();
    let dated = start(&log.header).is_some();
    let within = |media: &Media| {
        let t = (media.date as f64 - log.header.start as f64) / 1000.0;
        let end = t + media.duration.unwrap_or(0.0);
        (dated && end >= first - LATE && t <= last + LATE)
            .then(|| (t.clamp(first, last), end.clamp(first, last)))
    };

    let mut videos: Vec<(f64, f64)> = Vec::new();
    let mut photos = Vec::new();
    for media in &log.media {
        let Some((t, end)) = within(media) else {
            continue;
        };
        match media.duration {
            Some(_) => videos.push((t, end)),
            None => photos.push(Event {
                t,
                kind: EventKind::Photo,
                severity: Severity::Info,
                message: (!media.name.is_empty()).then(|| media.name.clone()),
                value: None,
                count: 1,
                origin: EventOrigin::Recorded,
            }),
        }
    }
    if videos.is_empty() {
        return (States::default(), photos);
    }
    let mut times: Vec<f64> = videos.iter().flat_map(|(t, end)| [*t, *end]).collect();
    times.push(first);
    times.sort_by(f64::total_cmp);
    times.dedup();
    let films = times.iter().map(|t| {
        let films = videos.iter().any(|(start, end)| start <= t && t < end);
        StateValue::bool(films)
    });
    (States::from_frames(&times, films), photos)
}

#[cfg(test)]
mod tests;
