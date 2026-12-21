//! The logs DroneDeploy's app records of each flight (`.log`): what it knows of the aircraft, a line
//! each, then a row per time with its columns between tabs.
//!
//! Those of iOS are as their columns say. Those of Android, at least in the versions of 2017 and
//! 2018, aren't: the speeds are one column off their names, some versions leave out a value and
//! shift all that follows, and the lengths, the speeds and the temperature are in meters, meters
//! per second and degrees Celsius under any name. [`mend`] puts them right, from what the rows hold
//! rather than from the version.

use std::collections::{BTreeMap, HashMap};

use dji_log_parser::record::osd::FlightMode;
use dronerefly_model::{
    Aircraft, Angle, App, Axis, BatteryChannel, BatteryId, BatteryInfo, Channel, Device, Event,
    EventKind, EventOrigin, FlightData, FlightLog, Frames, Link, LogMeta, RecordedBy, Series,
    Severity, Source, StateCategory, StateValue, States, Stick, Timeline,
};

use crate::table::{headings, insert, negated, on_ground, volts, without_zeros, Table};
use crate::{dji, litchi, Confidence, ImportContext, ImportError, Importer, Needs, IMPORTER};

const SIGNATURE: &str = "#DroneDeploy";
/// What the line of the columns starts with: their dates, in UTC under two names
const COLUMNS: &str = "Date/Time";
/// What starts the lines after the last row
const END: &str = "#Flight Recorder Session End";
/// The raw value of a stick at its end, from 0 at its center
const STICK: f64 = 660.0;

const SPEED: &str = "aircraft speed";
const NORTH: &str = "aircraft vel - x";
const EAST: &str = "aircraft vel - y";
const DOWN: &str = "aircraft vel - z";
const HEIGHT: &str = "aircraft barometric altitude";

pub struct DroneDeployImporter;

impl Importer for DroneDeployImporter {
    fn format(&self) -> &'static str {
        "DroneDeploy log"
    }

    fn sniff(&self, _name: &str, head: &[u8]) -> Confidence {
        let head = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
        // Some start with an empty line
        match head.trim_ascii_start().starts_with(SIGNATURE.as_bytes()) {
            true => Confidence::Sure,
            false => Confidence::No,
        }
    }

    fn needs(&self, _bytes: &[u8]) -> Result<Needs, ImportError> {
        Ok(Needs::Nothing)
    }

    fn import(&self, bytes: &[u8], _ctx: &ImportContext) -> Result<FlightLog, ImportError> {
        let text = String::from_utf8_lossy(bytes);
        let text = text.trim_start_matches('\u{feff}');
        let rows = text
            .match_indices(COLUMNS)
            .map(|(start, _)| start)
            .find(|&start| start == 0 || text.as_bytes()[start - 1] == b'\n')
            .ok_or_else(|| ImportError::Parse("the file has no rows".to_owned()))?;
        let (about, rows) = text.split_at(rows);
        let rows = rows.split(END).next().unwrap_or_default();

        let mut table = read(rows)?;
        mend(&mut table);
        let (start, timeline) = table.timeline();
        let frames = Frames {
            start,
            series: series(&table),
            states: states(&table, &timeline.t, recent_modes(about)),
            events: events(&table, &timeline),
            traffic: Vec::new(),
            t: timeline.t,
        };
        FlightLog::try_new(FlightData::from_frames(meta(about, self.format()), frames))
            .map_err(|error| ImportError::Parse(error.to_string()))
    }
}

fn read(rows: &str) -> Result<Table, ImportError> {
    let reader = csv::ReaderBuilder::new()
        .delimiter(b'\t')
        // The messages are in JSON, with quotes of their own
        .quoting(false)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(rows.as_bytes());
    let mut table = Table::from_csv(reader)?;
    if let Some(dates) = table.columns.remove("date/time") {
        table.columns.insert("datetime".to_owned(), dates);
    }
    // A row with a value less than the others has the next ones under wrong names, and the last
    // one can be cut where the recording stopped
    let mut widths = BTreeMap::new();
    for row in &table.rows {
        *widths.entry(row.len()).or_insert(0) += 1;
    }
    let width = widths.into_iter().max_by_key(|&(_, rows)| rows);
    let width = width.map_or(0, |(width, _)| width);
    table.rows.retain(|row| row.len() == width);
    Ok(table)
}

/// Puts the columns of Android under their names, and in their units
fn mend(table: &mut Table) {
    // A version leaves out the value of this column: the next ones have that of the column after
    // them. Seen where the gimbal's heading should be, which holds the name of its mode
    let skipped = "aircraft smart go-home requesting";
    let named = |text: &str| text.chars().any(char::is_alphabetic);
    let headings = table.texts("gimbal yaw").into_iter().flatten();
    let shifted = headings
        .map(|text| if named(text) { 1 } else { -1 })
        .sum::<i64>()
        > 0;
    if let Some((place, _)) = table.columns.get(skipped).filter(|_| shifted).cloned() {
        table.columns.remove(skipped);
        for (column, _) in table.columns.values_mut().filter(|(at, _)| *at > place) {
            *column -= 1;
        }
    }

    // The speed comes before the three along the axes, under the name of the first
    let speeds = [NORTH, EAST, DOWN].map(|name| table.numbers(name));
    if let [Some(first), Some(second), Some(third)] = speeds {
        let (mut moving, mut sums) = (0, 0);
        for ((first, second), third) in first.iter().zip(&second).zip(&third) {
            let sum = second.hypot(*third);
            if sum > 0.5 {
                moving += 1;
                sums += usize::from((first - sum).abs() < 0.01 * sum);
            }
        }
        if moving > 0 && sums * 10 > moving * 9 {
            let place = |table: &Table, name: &str| table.columns.get(name).cloned();
            let places = [NORTH, EAST, DOWN, SPEED].map(|name| place(table, name));
            for (name, place) in [SPEED, NORTH, EAST, DOWN].into_iter().zip(places) {
                if let Some(place) = place {
                    table.columns.insert(name.to_owned(), place);
                }
            }
        }
    }

    // Where the speeds don't tell their unit, all is in the units of the aircraft, unless the
    // positions and the heights show that a version writes what its names say
    let no_unit = [NORTH, EAST, DOWN, SPEED]
        .iter()
        .any(|name| matches!(table.columns.get(*name), Some((_, unit)) if unit.is_empty()));
    if !no_unit {
        return;
    }
    let unit = if in_mph(table) { "mph" } else { "m/s" };
    for name in [NORTH, EAST, DOWN, SPEED] {
        if let Some(column) = table.columns.get_mut(name) {
            column.1 = unit.to_owned();
        }
    }
    if in_feet(table) {
        return;
    }
    let others = [
        (HEIGHT, "m"),
        ("aircraft ultrasonic altitude", "m"),
        ("aircraft battery temperature", "c"),
    ];
    for (name, unit) in others {
        if let Some(column) = table.columns.get_mut(name) {
            column.1 = unit.to_owned();
        }
    }
}

/// Whether the speeds are too high in meters per second for the way between the positions
fn in_mph(table: &Table) -> bool {
    /// Between 1, in meters per second, and 2.24, in miles per hour
    const BETWEEN: f64 = 1.5;
    /// Meters along a degree of latitude
    const DEGREE: f64 = 111_195.0;
    let speeds = (table.numbers(NORTH), table.numbers(EAST));
    let positions = table.positions("aircraft latitude", "aircraft longitude");
    let ((Some(north), Some(east)), Some((lat, lon, _))) = (speeds, positions) else {
        return false;
    };
    let times = table.times();
    let (mut way, mut expected) = (0.0, 0.0);
    for row in 1..times.len() {
        let seconds = (times[row] - times[row - 1]) / 1000.0;
        let speed = north[row].hypot(east[row]);
        let up = (lat[row] - lat[row - 1]) * DEGREE;
        let right = (lon[row] - lon[row - 1]) * DEGREE * lat[row].to_radians().cos();
        let moved = up.hypot(right);
        if speed > 1.0 && moved.is_finite() && seconds < 1.0 {
            way += moved;
            expected += speed * seconds;
        }
    }
    way > 0.0 && expected > BETWEEN * way
}

/// Whether the height changes as many feet as the vertical speed gives, in meters per second,
/// rather than as many meters
fn in_feet(table: &Table) -> bool {
    /// Between 1, in meters, and 3.28, in feet
    const BETWEEN: f64 = 1.8;
    let (Some(heights), Some(down)) = (table.numbers(HEIGHT), table.measures(DOWN)) else {
        return false;
    };
    let times = table.times();
    let (mut changed, mut expected) = (0.0, 0.0);
    for row in 1..times.len() {
        let seconds = (times[row] - times[row - 1]) / 1000.0;
        let (change, speed) = (heights[row - 1] - heights[row], down[row]);
        if speed.abs() > 0.5 && change.is_finite() && seconds < 1.0 {
            changed += change * speed.signum();
            expected += speed.abs() * seconds;
        }
    }
    changed > BETWEEN * expected
}

/// What the file says of the flight before its rows: a name and its value on each line
fn meta(about: &str, format: &str) -> LogMeta {
    let lines = about.lines().filter_map(|line| line.split_once('\t'));
    let values: HashMap<&str, &str> = lines
        .map(|(name, value)| (name.trim(), value.trim()))
        .collect();
    let text = |name: &str| {
        let value = *values.get(name)?;
        let none = ["", "0", "null", "N/A", "Unknown"];
        // Some hide their serial numbers before they share their log: "XXXX"
        let hidden = value.chars().all(|c| matches!(c, 'x' | 'X' | '*'));
        (!hidden && !none.contains(&value)).then(|| value.to_owned())
    };
    let number = |name: &str| text(name)?.parse::<f64>().ok().filter(|v| *v > 0.0);
    let device = |part: &str| {
        Device {
            model: None,
            serial: text(&format!("{part} Serial Number")),
            firmware: text(&format!("{part} Firmware")),
        }
        .known()
    };
    let battery = BatteryInfo {
        id: BatteryId::Total,
        serial: text("Battery Serial Number"),
        cell_count: number("Battery Cells Number").map(|cells| cells as u8),
        cycle_count: number("Discharges").map(|cycles| cycles as u32),
        full_capacity: number("Full Charge Volume (mAh)").map(|capacity| capacity as u32),
        health: number("Remaining Life (%)").map(|health| health as u8),
        firmware: text("Battery Firmware"),
    };
    LogMeta {
        source: Source {
            format: format.to_owned(),
            format_version: None,
            importer: IMPORTER.to_owned(),
            sha256: None,
            recorded_by: Some(RecordedBy::App),
        },
        aircraft: Aircraft {
            name: text("Aircraft Name"),
            manufacturer: Some("DJI".to_owned()),
            model: text("Aircraft Model").map(|name| model(&name)),
            serial: text("Flight Controller Serial Number"),
            firmware: text("Aircraft Firmware"),
            airframe: None,
        },
        remote: device("Remote Control"),
        cameras: device("Camera").into_iter().collect(),
        gimbals: device("Gimbal").into_iter().collect(),
        batteries: vec![battery],
        app: Some(App {
            name: Some("DroneDeploy".to_owned()),
            // "Android	6.0.1"
            platform: text("Device Operating System")
                .and_then(|system| system.split_whitespace().next().map(str::to_owned)),
            version: text(SIGNATURE),
        }),
        ..LogMeta::default()
    }
}

/// The four sticks, from the two physical ones the log records: which axis does what depends on
/// the mode of the remote, which the log doesn't tell. The stick the climb follows is the
/// throttle, the one the turns follow the yaw; mode 2 when the flight doesn't show it, as in a
/// mission flown without touching the sticks.
fn sticks(table: &Table) -> [(Stick, Option<Vec<f64>>); 4] {
    let commands = |name: &str| {
        let values = table.numbers(name)?;
        Some(
            values
                .iter()
                .map(|v| (v / STICK).clamp(-1.0, 1.0))
                .collect::<Vec<_>>(),
        )
    };
    let [left_h, left_v, right_h, right_v] = [
        "rc left horizontal",
        "rc left vertical",
        "rc right horizontal",
        "rc right vertical",
    ]
    .map(commands);
    let climb = negated(table.measures(DOWN));
    let turn = table.numbers("aircraft heading").map(|heading| {
        let mut rates = vec![f64::NAN];
        rates.extend(heading.windows(2).map(|w| {
            // Thousandths of a degree on some phones: the wrap is then that much larger
            let turn = if w[0].abs() > 360.0 || w[1].abs() > 360.0 {
                360_000.0
            } else {
                360.0
            };
            (w[1] - w[0] + turn / 2.0).rem_euclid(turn) - turn / 2.0
        }));
        rates
    });
    let left_throttle = left_follows(left_v.as_deref(), right_v.as_deref(), climb.as_deref());
    let left_yaw = left_follows(left_h.as_deref(), right_h.as_deref(), turn.as_deref());
    let (throttle, pitch) = match left_throttle {
        true => (left_v, right_v),
        false => (right_v, left_v),
    };
    let (yaw, roll) = match left_yaw {
        true => (left_h, right_h),
        false => (right_h, left_h),
    };
    [
        (Stick::Roll, roll),
        (Stick::Pitch, pitch),
        (Stick::Throttle, throttle),
        (Stick::Yaw, yaw),
    ]
}

/// Whether the left stick's axis is the one `motion` follows, rather than the right one's: as in
/// mode 2 unless the right one clearly follows it better
fn left_follows(left: Option<&[f64]>, right: Option<&[f64]>, motion: Option<&[f64]>) -> bool {
    let (Some(right), Some(motion)) = (right, motion) else {
        return true;
    };
    let right = correlation(right, motion);
    let left = left.map_or(f64::NAN, |left| correlation(left, motion));
    // Too little stick to tell: the axis barely moved, or moved with nothing
    let clear = |r: f64| r.is_finite() && r > 0.3;
    !(clear(right) && (left.is_nan() || right > left + 0.1))
}

/// The correlation of two columns over the rows both have, NaN when one doesn't vary
fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let pairs: Vec<_> = a
        .iter()
        .zip(b)
        .filter(|(a, b)| a.is_finite() && b.is_finite())
        .map(|(a, b)| (*a, *b))
        .collect();
    let n = pairs.len() as f64;
    if pairs.len() < 2 {
        return f64::NAN;
    }
    let (mean_a, mean_b) = pairs
        .iter()
        .fold((0.0, 0.0), |(x, y), (a, b)| (x + a / n, y + b / n));
    let (mut cov, mut var_a, mut var_b) = (0.0, 0.0, 0.0);
    for (a, b) in &pairs {
        cov += (a - mean_a) * (b - mean_b);
        var_a += (a - mean_a).powi(2);
        var_b += (b - mean_b).powi(2);
    }
    if var_a < 1e-12 || var_b < 1e-12 {
        return f64::NAN;
    }
    cov / (var_a * var_b).sqrt()
}

/// The commercial name of a model, from "Mavic Pro" or from "DJI_MAVIC_3_ENTERPRISE_SERIES"
fn model(name: &str) -> String {
    let name = name.strip_prefix("DJI").unwrap_or(name);
    if !name.contains('_') {
        return name.trim().to_owned();
    }
    let words = name.split('_').filter(|w| !w.is_empty() && *w != "SERIES");
    let words = words.map(|word| {
        let code = ["RTK", "FPV", "SE"].contains(&word) || word.contains(char::is_numeric);
        match word.split_at_checked(1) {
            Some((first, rest)) if !code => first.to_owned() + &rest.to_lowercase(),
            _ => word.to_owned(),
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

fn series(table: &Table) -> BTreeMap<Channel, Series> {
    let mut series = BTreeMap::new();
    let mut add = |channel, values| insert(&mut series, channel, values);
    let measures = |name: &str| table.measures(name);
    let not_zero = |name: &str| table.measures(name).map(without_zeros);

    for (latitudes, longitudes, latitude, longitude) in [
        (
            Channel::Latitude,
            Channel::Longitude,
            "aircraft latitude",
            "aircraft longitude",
        ),
        (
            Channel::HomeLatitude,
            Channel::HomeLongitude,
            "home latitude",
            "home longitude",
        ),
        (
            Channel::PilotLatitude,
            Channel::PilotLongitude,
            "device latitude",
            "device longitude",
        ),
    ] {
        if let Some((latitude, longitude, _)) = table.positions(latitude, longitude) {
            add(latitudes, Some(latitude));
            add(longitudes, Some(longitude));
        }
    }
    add(Channel::HeightAboveTakeoff, measures(HEIGHT));
    add(
        Channel::HeightAboveGroundMeasured,
        not_zero("aircraft ultrasonic altitude"),
    );
    add(Channel::HorizontalSpeed, measures(SPEED));
    add(Channel::Velocity(Axis::North), measures(NORTH));
    add(Channel::Velocity(Axis::East), measures(EAST));
    add(Channel::VerticalSpeed, negated(measures(DOWN)));

    // In thousandths of a degree on the phones that write the decimals after a comma
    let yaw = measures("aircraft heading").map(|mut yaw| {
        if yaw.iter().any(|v| v.abs() > 360.0) {
            yaw.iter_mut().for_each(|v| *v /= 1000.0);
        }
        yaw
    });
    add(Channel::Attitude(Angle::Yaw), headings(yaw));
    add(Channel::Attitude(Angle::Pitch), measures("aircraft pitch"));
    add(Channel::Attitude(Angle::Roll), measures("aircraft roll"));
    add(Channel::Gimbal(Angle::Pitch), measures("gimbal pitch"));
    add(Channel::Gimbal(Angle::Roll), measures("gimbal roll"));
    add(
        Channel::Gimbal(Angle::Yaw),
        headings(measures("gimbal yaw")),
    );

    for (stick, commands) in sticks(table) {
        add(Channel::Stick(stick), commands);
    }
    // The best of the two antennas, in percent; in decibels, below 0, in some versions
    let antennas = ["rc signal 1", "rc signal 2"].map(|name| table.numbers(name));
    if let [Some(first), Some(second)] = antennas {
        let best = first.iter().zip(&second).map(|(a, b)| a.max(*b));
        let percent = best.map(|v| if v > 0.0 { v } else { f64::NAN }).collect();
        add(Channel::Signal(Link::Overall), Some(percent));
    }
    add(Channel::Satellites, table.numbers("aircraft satellites"));
    add(
        Channel::GnssSignalLevel,
        table.numbers("aircraft gps signal value"),
    );

    let battery = |channel| Channel::Battery(BatteryId::Total, channel);
    let voltage = volts(table.numbers("aircraft battery voltage"));
    // Before the first message of the battery, all its values are 0
    let sent = |name: &str| {
        let mut values = table.measures(name).or_else(|| table.numbers(name))?;
        for (value, voltage) in values.iter_mut().zip(voltage.iter().flatten()) {
            if voltage.is_nan() {
                *value = f64::NAN;
            }
        }
        Some(values)
    };
    add(
        battery(BatteryChannel::ChargeLevel),
        sent("aircraft battery power"),
    );
    add(
        battery(BatteryChannel::RemainingCapacity),
        sent("aircraft battery charge"),
    );
    add(
        battery(BatteryChannel::Current),
        negated(sent("aircraft battery current")),
    );
    add(
        battery(BatteryChannel::Temperature),
        sent("aircraft battery temperature"),
    );
    for cell in 1..=u8::MAX {
        let name = format!("aircraft battery cell {cell} voltage");
        let Some(values) = table.numbers(&name) else {
            break;
        };
        add(
            battery(BatteryChannel::CellVoltage(cell)),
            volts(Some(values)),
        );
    }
    add(battery(BatteryChannel::Voltage), voltage);

    // What the aircraft estimates for its return: all at 0 until it does
    let left = table.numbers("aircraft smart go-home flight time remaining");
    let estimate = |name: &str| {
        let mut values = table.numbers(&format!("aircraft smart go-home {name}"))?;
        for (value, left) in values.iter_mut().zip(left.as_ref()?) {
            if *left == 0.0 {
                *value = f64::NAN;
            }
        }
        Some(values)
    };
    // Android gives the time left in its place
    let back = estimate("flight return time").filter(|back| {
        let mut pairs = back.iter().zip(left.iter().flatten());
        pairs.any(|(back, left)| !back.is_nan() && back != left)
    });
    add(battery(BatteryChannel::ReturnTime), back);
    add(battery(BatteryChannel::LandTime), estimate("landing time"));
    add(
        battery(BatteryChannel::ReturnCharge),
        estimate("return power"),
    );
    add(
        battery(BatteryChannel::LandCharge),
        estimate("landing power"),
    );
    add(
        battery(BatteryChannel::RemainingFlightTime),
        estimate("flight time remaining"),
    );
    series
}

fn states(table: &Table, t: &[f64], recent: bool) -> BTreeMap<Channel, States> {
    let mut states = BTreeMap::new();
    for (channel, name) in [
        (Channel::MotorsOn, "aircraft motors on"),
        (Channel::CameraRecording, "aircraft camera recording"),
    ] {
        if let Some(marks) = table.marks(name) {
            let values = marks.into_iter().map(StateValue::bool);
            states.insert(channel, States::from_frames(t, values));
        }
    }
    if let Some(flying) = table.marks("aircraft flying") {
        let values = flying.into_iter().map(on_ground);
        states.insert(Channel::OnGround, States::from_frames(t, values));
    }
    let codes = table.numbers("aircraft flight mode value");
    if let (Some(codes), Some(names)) = (codes, table.texts("aircraft flight mode")) {
        let modes = codes.into_iter().zip(names);
        let modes = modes.map(|(code, name)| match recent {
            true => dji::flight_mode(recent_mode(code)),
            false => litchi::flight_mode(code, name),
        });
        states.insert(Channel::FlightMode, States::from_frames(t, modes));
    }
    if let Some(names) = table.texts("gimbal mode") {
        let modes = names.map(|name| {
            let label = match name.to_ascii_lowercase() {
                name if name.contains("follow") => "Follow",
                name if name.contains("free") => "Free",
                name if name.contains("fpv") => "FPV",
                _ => "Unknown",
            };
            StateValue::new(label, StateCategory::Other)
        });
        states.insert(Channel::GimbalMode, States::from_frames(t, modes));
    }
    states
}

/// Whether the flight modes have the numbers of the recent aircraft, whose models have names such
/// as "DJI_MAVIC_3_ENTERPRISE_SERIES"
fn recent_modes(about: &str) -> bool {
    let mut models = about
        .lines()
        .filter_map(|line| line.strip_prefix("Aircraft Model\t"));
    models.any(|model| model.contains('_'))
}

/// A flight mode from its number on the recent aircraft, which isn't the one it has in DJI's logs
fn recent_mode(code: f64) -> FlightMode {
    use FlightMode::*;
    const MODES: [FlightMode; 29] = [
        Manual,
        Atti,
        GPSAtti,
        POI,
        EngineStart,
        AutoTakeoff,
        AutoLanding,
        GPSWaypoint,
        GoHome,
        Joystick,
        // An automatic flight of some kind, without more
        Unknown(10),
        Pano,
        GPSSport,
        Tripod,
        // Avoids obstacles by itself, under the sticks
        GPSAtti,
        Unknown(15),
        ConfirmLanding,
        AttiLanding,
        ClickGo,
        Cinematic,
        Draw,
        GPSFollowMe,
        GPSNovice,
        QuickShot,
        TapFly,
        MasterShots,
        GPSAtti,
        Timelapse,
        EngineStart,
    ];
    let mode = MODES.get(code as usize).filter(|_| code >= 0.0);
    mode.copied().unwrap_or(Unknown(code as u8))
}

fn events(table: &Table, timeline: &Timeline) -> Vec<Event> {
    let event = |row: usize, kind, message: Option<String>| Event {
        t: timeline.t[row],
        kind,
        severity: Severity::Info,
        message,
        value: None,
        count: 1,
        origin: EventOrigin::Recorded,
    };
    let mut events: Vec<Event> = photos(table, timeline)
        .into_iter()
        .map(|row| event(row, EventKind::Photo, None))
        .collect();
    for (row, info) in table.texts("info").into_iter().flatten().enumerate() {
        for message in messages(info) {
            events.push(event(row, EventKind::Message, Some(message)));
        }
    }
    events.sort_by(|a, b| a.t.total_cmp(&b.t));
    events
}

/// The messages of a row: one in plain text, or those of a list in JSON, among what the app keeps
/// for itself
fn messages(info: &str) -> Vec<String> {
    if info.is_empty() {
        return Vec::new();
    }
    let Ok(serde_json::Value::Array(list)) = serde_json::from_str(info) else {
        return vec![info.to_owned()];
    };
    let texts = list
        .iter()
        .filter_map(|item| item["message"].as_str())
        .map(str::to_owned);
    texts.collect()
}

/// The rows where a photo is taken: where the camera starts to take one. On some aircraft it takes
/// photo after photo without a stop: each time it writes on its card again is then one.
fn photos(table: &Table, timeline: &Timeline) -> Vec<usize> {
    /// Seconds a single photo never takes
    const LONG: f64 = 3.0;
    /// Seconds without writing between two photos
    const PAUSE: f64 = 0.5;

    let marks = |name: &str| table.marks(name).filter(|marks| marks.contains(&true));
    let taking = marks("aircraft camera single capture")
        .or_else(|| marks("aircraft camera storing photo"))
        .unwrap_or_default();
    let room = table.numbers("aircraft camera sd card remaining");
    let room = room.unwrap_or_default();

    let mut photos = Vec::new();
    let mut row = 0;
    while row < taking.len() {
        let length = taking[row..].iter().take_while(|taking| **taking).count();
        if length == 0 {
            row += 1;
            continue;
        }
        let end = row + length;
        photos.push(row);
        if timeline.t[end - 1] - timeline.t[row] > LONG {
            let writes = (row + 1..end).filter(|&i| room.get(i) < room.get(i - 1));
            let mut last = None;
            for write in writes {
                let t = timeline.t[write];
                // The first writing is that of the photo the camera started with
                if last.is_some_and(|last| t - last > PAUSE) {
                    photos.push(write);
                }
                last = Some(t);
            }
        }
        row = end;
    }
    photos
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABOUT: &str = "\n#DroneDeploy\t4.2.0\n#Flight Recorder\nSession Start\t06/01/2024 10:00:00\n\
        Device Operating System\tiOS\t17.1\nAircraft Model\tMavic Pro\nAircraft Name\tBee\n\
        Full Charge Volume (mAh)\t4000\nRemaining Life (%)\t0\nDischarges\t12\nBattery Cells Number\t3\n\
        Flight Controller Serial Number\tSN1\nRemote Control Serial Number\tnull\nCamera Firmware\t1.2\nBattery Serial Number\tXXXX\n";

    /// A log of these columns: a name, then its value in each row
    fn log(columns: &[(&str, &[&str])]) -> String {
        let mut lines = vec![columns.iter().map(|c| c.0).collect::<Vec<_>>()];
        for row in 0..columns[0].1.len() {
            lines.push(columns.iter().map(|c| c.1[row]).collect());
        }
        let lines: Vec<_> = lines.iter().map(|line| line.join("\t")).collect();
        let end = "#Flight Recorder Session End\nDate/Time (UTC)\t06/01/2024 10:00:09\n";
        format!("{ABOUT}{}\n{end}", lines.join("\n"))
    }

    fn import(text: &str) -> FlightLog {
        DroneDeployImporter
            .import(text.as_bytes(), &ImportContext::default())
            .unwrap()
    }

    #[track_caller]
    fn close(flight: &FlightLog, channel: Channel, expected: &[f64]) {
        let values: Vec<f64> = flight.series(channel).unwrap().iter().collect();
        let mut pairs = values.iter().zip(expected);
        let same = pairs.all(|(a, b)| (a.is_nan() && b.is_nan()) || (a - b).abs() < 1e-3);
        assert!(
            same && values.len() == expected.len(),
            "{channel:?} {values:?}"
        );
    }

    fn ios() -> String {
        log(&[
            (
                "Date/Time (UTC)",
                &["06/01/2024 10:00:01", "06/01/2024 10:00:02"],
            ),
            ("Elapsed Time (sec)", &["1.5", "2.5"]),
            (
                "Info",
                &[
                    r#"[{"message":"Mission did take off"},{"planId":"a1"}]"#,
                    "Return Home",
                ],
            ),
            ("Aircraft Battery Power (%)", &["0", "90"]),
            ("Aircraft Battery Charge (mAh)", &["0", "3600"]),
            ("Aircraft Battery Current (mA)", &["0", "-5000"]),
            ("Aircraft Battery Voltage (mV)", &["0", "12000"]),
            ("Aircraft Battery Temperature (Fahrenheit)", &["0", "77"]),
            ("Aircraft Battery Cell 1 Voltage", &["0", "4000"]),
            ("Aircraft Latitude (Degrees)", &["0", "45"]),
            ("Aircraft Longitude (Degrees)", &["0", "6"]),
            ("Aircraft Barometric Altitude (ft)", &["0", "100"]),
            ("Aircraft Heading (Degrees)", &["-90", "90"]),
            ("Aircraft Flying", &["0", "1"]),
            ("Aircraft Flight Mode", &["TakeOff", "F-WP"]),
            ("Aircraft Flight Mode Value", &["11", "14"]),
            (
                "Aircraft Smart Go-home Flight Time Remaining (sec)",
                &["0", "900"],
            ),
            (
                "Aircraft Smart Go-home Flight Return Time (sec)",
                &["0", "30"],
            ),
            ("Gimbal Yaw (Degrees)", &["-90", "90"]),
            ("Gimbal Mode", &["Yaw Follow", "Free"]),
            ("RC Left Vertical", &["-660", "330"]),
            ("RC Signal 1", &["N/A", "80"]),
            ("RC Signal 2", &["N/A", "70"]),
            ("Aircraft Vel - X (mph)", &["0", "6.7108"]),
            ("Aircraft Vel - Y (mph)", &["0", "8.9477"]),
            ("Aircraft Vel - Z (mph)", &["0", "-2.2369"]),
            ("Aircraft Speed (mph)", &["0", "11.1847"]),
        ])
    }

    #[test]
    fn the_columns_are_in_the_units_and_the_signs_of_the_model() {
        let flight = import(&ios());
        let none = f64::NAN;
        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        assert_eq!(flight.main_timeline().unwrap().t, [0.0, 1.0]);
        for (channel, expected) in [
            (Channel::Latitude, [none, 45.0]),
            (Channel::HeightAboveTakeoff, [0.0, 30.48]),
            (Channel::Attitude(Angle::Yaw), [270.0, 90.0]),
            (Channel::Gimbal(Angle::Yaw), [270.0, 90.0]),
            (Channel::Velocity(Axis::North), [0.0, 3.0]),
            (Channel::Velocity(Axis::East), [0.0, 4.0]),
            (Channel::VerticalSpeed, [0.0, 1.0]),
            (Channel::HorizontalSpeed, [0.0, 5.0]),
            (Channel::Stick(Stick::Throttle), [-1.0, 0.5]),
            (Channel::Signal(Link::Overall), [none, 80.0]),
            (battery(BatteryChannel::ChargeLevel), [none, 90.0]),
            (battery(BatteryChannel::RemainingCapacity), [none, 3600.0]),
            (battery(BatteryChannel::Current), [none, 5.0]),
            (battery(BatteryChannel::Voltage), [none, 12.0]),
            (battery(BatteryChannel::CellVoltage(1)), [none, 4.0]),
            (battery(BatteryChannel::Temperature), [none, 25.0]),
            (battery(BatteryChannel::RemainingFlightTime), [none, 900.0]),
            (battery(BatteryChannel::ReturnTime), [none, 30.0]),
        ] {
            close(&flight, channel, &expected);
        }
    }

    #[test]
    fn the_aircraft_the_states_and_the_messages_are_told() {
        let flight = import(&ios());
        let meta = &flight.meta;
        assert_eq!(meta.aircraft.name.as_deref(), Some("Bee"));
        assert_eq!(meta.aircraft.serial.as_deref(), Some("SN1"));
        assert_eq!(meta.remote, None);
        assert_eq!(meta.cameras[0].firmware.as_deref(), Some("1.2"));
        let app = meta.app.as_ref().unwrap();
        assert_eq!(app.platform.as_deref(), Some("iOS"));
        assert_eq!(app.version.as_deref(), Some("4.2.0"));
        let battery = &meta.batteries[0];
        assert_eq!((battery.cell_count, battery.health), (Some(3), None));
        assert_eq!(battery.serial, None);

        let labels = |channel| {
            let values = flight.states(channel).unwrap().values.iter();
            values.map(|v| v.label.clone()).collect::<Vec<_>>()
        };
        assert_eq!(labels(Channel::FlightMode), ["Takeoff", "Waypoints"]);
        assert_eq!(labels(Channel::GimbalMode), ["Follow", "Free"]);
        assert_eq!(labels(Channel::OnGround), ["On ground", "In air"]);
        let messages = flight
            .events()
            .iter()
            .filter(|e| e.kind == EventKind::Message);
        let messages: Vec<_> = messages.map(|e| (e.t, e.message.as_deref())).collect();
        assert_eq!(
            messages,
            [
                (0.0, Some("Mission did take off")),
                (1.0, Some("Return Home"))
            ]
        );
    }

    /// A flight of six rows where `climb` and `turn` are the stick axes the aircraft follows,
    /// by the names of their columns, and the two others move with nothing
    fn flown(climb: &str, turn: &str) -> FlightLog {
        let dates = ["01", "02", "03", "04", "05", "06"].map(|s| format!("06/01/2024 10:00:{s}"));
        let dates: Vec<&str> = dates.iter().map(String::as_str).collect();
        let followed = ["0", "330", "660", "330", "-330", "-660"];
        let other = ["0", "660", "-660", "0", "0", "660"];
        let names = [
            "RC Left Horizontal",
            "RC Left Vertical",
            "RC Right Horizontal",
            "RC Right Vertical",
        ];
        let mut columns: Vec<(&str, &[&str])> = vec![
            ("Date/Time (UTC)", &dates),
            ("Elapsed Time (sec)", &["1", "2", "3", "4", "5", "6"]),
            // Up 0.5, 1, 0.5, -0.5, -1 m/s: down is positive
            (
                "Aircraft Vel - Z (m/s)",
                &["0", "-0.5", "-1", "-0.5", "0.5", "1"],
            ),
            // Turning right 15, 30, 15, then left 15, 30 degrees a row
            (
                "Aircraft Heading (Degrees)",
                &["170", "-175", "-145", "-130", "-145", "-175"],
            ),
        ];
        for name in names {
            let values: &[&str] = if name == climb || name == turn {
                &followed
            } else {
                &other
            };
            columns.push((name, values));
        }
        import(&log(&columns))
    }

    #[test]
    fn the_sticks_are_told_from_what_the_aircraft_does() {
        let stick = |flight: &FlightLog, stick| {
            let values: Vec<f64> = flight
                .series(Channel::Stick(stick))
                .unwrap()
                .iter()
                .collect();
            values
        };
        let followed = [0.0, 0.5, 1.0, 0.5, -0.5, -1.0];
        let other = [0.0, 1.0, -1.0, 0.0, 0.0, 1.0];
        // Mode 2, mode 1, mode 3, mode 4
        for (climb, turn) in [
            ("RC Left Vertical", "RC Left Horizontal"),
            ("RC Right Vertical", "RC Left Horizontal"),
            ("RC Right Vertical", "RC Right Horizontal"),
            ("RC Left Vertical", "RC Right Horizontal"),
        ] {
            let flight = flown(climb, turn);
            for (axis, expected) in [
                (Stick::Throttle, followed),
                (Stick::Yaw, followed),
                (Stick::Pitch, other),
                (Stick::Roll, other),
            ] {
                assert_eq!(stick(&flight, axis), expected, "{climb}, {turn}: {axis:?}");
            }
        }
    }

    #[test]
    fn sticks_left_alone_are_read_as_in_mode_2() {
        assert!(left_follows(
            Some(&[0.0; 4]),
            Some(&[0.0; 4]),
            Some(&[0.0, 1.0, 2.0, 1.0])
        ));
        let motion = [0.0, 1.0, 2.0, 1.0];
        assert!(!left_follows(
            Some(&[0.0; 4]),
            Some(&[0.0, 0.5, 1.0, 0.5]),
            Some(&motion)
        ));
        assert!(left_follows(None, None, Some(&motion)));
    }

    #[test]
    fn the_columns_of_android_are_put_right() {
        // The value of "Requesting" is left out of each row, and an empty one is last
        let header = "Date/Time (GMT)\tElapsed Time (sec)\tAircraft Battery Temperature (Fahrenheit)\t\
            Aircraft Barometric Altitude (ft)\tAircraft Heading (Degrees)\t\
            Aircraft Smart Go-home Requesting\tGimbal Pitch (Degrees)\tGimbal Yaw (Degrees)\t\
            Gimbal Mode\tAircraft Vel - X\tAircraft Vel - Y\tAircraft Vel - Z\tAircraft Speed (mph)";
        let rows =
            "06/01/2024 10:00:01\t1,5\t30\t10\t-90000.0\t-90\t20\tYawFollowMode\t5\t3\t4\t-1\t\n\
            06/01/2024 10:00:02\t2,5\t31\t20\t90000.0\t-45\t30\tYawFollowMode\t10\t6\t8\t2\t\n";
        let text = format!("{ABOUT}{header}\n{rows}");
        let flight = import(&text);
        assert_eq!(flight.main_timeline().unwrap().t, [0.0, 1.0]);
        let temperature = Channel::Battery(BatteryId::Total, BatteryChannel::Temperature);
        for (channel, expected) in [
            (temperature, [30.0, 31.0]),
            (Channel::HeightAboveTakeoff, [10.0, 20.0]),
            (Channel::Attitude(Angle::Yaw), [270.0, 90.0]),
            (Channel::Gimbal(Angle::Pitch), [-90.0, -45.0]),
            (Channel::Gimbal(Angle::Yaw), [20.0, 30.0]),
            (Channel::HorizontalSpeed, [5.0, 10.0]),
            (Channel::Velocity(Axis::North), [3.0, 6.0]),
            (Channel::Velocity(Axis::East), [4.0, 8.0]),
            (Channel::VerticalSpeed, [1.0, -2.0]),
        ] {
            close(&flight, channel, &expected);
        }
    }

    #[test]
    fn the_height_is_in_feet_where_it_climbs_as_fast() {
        // Up at 2 m/s for a second, in meters then in feet
        for end in ["2", "6.56"] {
            let text = log(&[
                (
                    "Date/Time (GMT)",
                    &["06/01/2024 10:00:01", "06/01/2024 10:00:01"],
                ),
                ("Elapsed Time (sec)", &["1", "1.9"]),
                ("Aircraft Barometric Altitude (ft)", &["0", end]),
                ("Aircraft Vel - X", &["0", "0"]),
                ("Aircraft Vel - Y", &["0", "0"]),
                ("Aircraft Vel - Z", &["-2.2", "-2.2"]),
            ]);
            close(&import(&text), Channel::HeightAboveTakeoff, &[0.0, 2.0]);
        }
    }

    #[test]
    fn speeds_without_a_unit_are_in_mph_where_the_positions_tell_so() {
        // North at 10 m/s and up at 2 m/s for 0.9 s
        for (north, down, height) in [("10", "-2", "1.8"), ("22.37", "-4.474", "5.906")] {
            let text = log(&[
                (
                    "Date/Time (GMT)",
                    &["06/01/2024 10:00:01", "06/01/2024 10:00:01"],
                ),
                ("Elapsed Time (sec)", &["1", "1.9"]),
                ("Aircraft Latitude (Degrees)", &["45", "45.00008094"]),
                ("Aircraft Longitude (Degrees)", &["6", "6"]),
                ("Aircraft Barometric Altitude (ft)", &["0", height]),
                ("Aircraft Vel - X", &[north, north]),
                ("Aircraft Vel - Y", &["0", "0"]),
                ("Aircraft Vel - Z", &[down, down]),
            ]);
            let flight = import(&text);
            close(&flight, Channel::HeightAboveTakeoff, &[0.0, 1.8]);
            close(&flight, Channel::Velocity(Axis::North), &[10.0, 10.0]);
            close(&flight, Channel::VerticalSpeed, &[2.0, 2.0]);
        }
    }

    #[test]
    fn the_flight_modes_of_the_recent_aircraft_have_other_numbers() {
        let text = ios().replace(
            "Aircraft Model\tMavic Pro",
            "Aircraft Model\tDJI_MAVIC_3_ENTERPRISE_SERIES",
        );
        let text = text
            .replace("TakeOff\t11", "TAKE_OFF\t5")
            .replace("F-WP\t14", "WAYPOINT\t7");
        let flight = import(&text);
        let modes = &flight.states(Channel::FlightMode).unwrap().values;
        let modes: Vec<_> = modes.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(modes, ["Takeoff", "Waypoints"]);
    }

    #[test]
    fn a_row_of_another_width_is_left_out() {
        let text = log(&[
            (
                "Date/Time (UTC)",
                &[
                    "06/01/2024 10:00:01",
                    "06/01/2024 10:00:02",
                    "06/01/2024 10:00:03",
                ],
            ),
            ("Elapsed Time (sec)", &["1", "2", "3"]),
            ("Aircraft Barometric Altitude (ft)", &["10", "20", "30"]),
        ]);
        let flight = import(&text.replace("3\t30\n", "3\n"));
        assert_eq!(flight.main_timeline().unwrap().t, [0.0, 1.0]);
    }

    #[test]
    fn photos_taken_without_a_stop_are_told_by_the_room_on_the_card() {
        // A photo each 2 s, written in two rows after it, while the camera never says it stops
        let mut text = format!(
            "{ABOUT}Date/Time (UTC)\tElapsed Time (sec)\tAircraft Camera Single Capture\t\
            Aircraft Camera SD Card Remaining (%)\n"
        );
        let mut room = 100.0;
        for row in 0..80 {
            let taking = u8::from(row >= 10);
            if row >= 10 && [13, 14].contains(&(row % 20)) {
                room -= 0.01;
            }
            let t = f64::from(row) / 10.0;
            text += &format!("06/01/2024 10:00:01\t{t}\t{taking}\t{room:.2}\n");
        }
        let flight = import(&text);
        let photos = flight
            .events()
            .iter()
            .filter(|e| e.kind == EventKind::Photo);
        let photos: Vec<f64> = photos.map(|e| (e.t * 10.0).round() / 10.0).collect();
        assert_eq!(photos, [1.0, 3.3, 5.3, 7.3]);
    }

    #[test]
    fn the_models_have_their_commercial_names() {
        assert_eq!(model("Mavic Pro"), "Mavic Pro");
        assert_eq!(model("DJI_MAVIC_3_ENTERPRISE_SERIES"), "Mavic 3 Enterprise");
        assert_eq!(model("DJI_MATRICE_300_RTK"), "Matrice 300 RTK");
    }

    #[test]
    fn its_files_are_known_from_their_first_line() {
        let format = |head: &str| {
            let found = crate::importer_for("flight.log", head.as_bytes());
            found.map(Importer::format)
        };
        assert_eq!(format(ABOUT), Some("DroneDeploy log"));
        assert_eq!(format("[info] DroneDeploy started"), None);
    }
}
