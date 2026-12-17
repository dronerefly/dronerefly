//! The CSV Airdata makes of a flight, from its page: a row per frame, with the unit of each
//! column in its name.
//!
//! It is made from the original log and has less: no aircraft, no serial numbers, no home point,
//! nor whether the aircraft is on the ground.
//!
//! Airdata fills some columns only for the users of its paid plans: the height above the ground,
//! the ground's elevation and the wind. For the others, the first row says "Available with any HD
//! 360 subscription" instead of a number and the next ones are empty: the flight then doesn't have
//! these channels.

use std::collections::{BTreeMap, HashMap};

use chrono::{NaiveDateTime, TimeDelta};
use dronerefly_model::{
    Angle, Axis, BatteryChannel, BatteryId, Channel, Derived, Event, EventKind, EventOrigin,
    FlightData, FlightLog, LogMeta, Series, Severity, Source, StateCategory, StateValue, States,
    Stick, Timeline,
};

use crate::{Confidence, ImportContext, ImportError, Importer, Needs, IMPORTER};

/// The raw value of a stick at its center, and from there to its end
const STICK: (f64, f64) = (1024.0, 660.0);

pub struct AirdataImporter;

impl Importer for AirdataImporter {
    fn format(&self) -> &'static str {
        "Airdata CSV"
    }

    fn sniff(&self, _name: &str, head: &[u8]) -> Confidence {
        let head = String::from_utf8_lossy(head).to_ascii_lowercase();
        let header = head.lines().next().unwrap_or_default();
        let has = |name: &str| header.contains(name);
        if has("time(millisecond)") && has("datetime(utc)") && has("latitude") {
            Confidence::Sure
        } else {
            Confidence::No
        }
    }

    fn needs(&self, _bytes: &[u8]) -> Result<Needs, ImportError> {
        Ok(Needs::Nothing)
    }

    fn import(&self, bytes: &[u8], _ctx: &ImportContext) -> Result<FlightLog, ImportError> {
        let table = Table::read(bytes)?;
        let timeline = timeline(&table)?;
        let (videos, recording) = videos(&table);
        let mut states = BTreeMap::new();
        states.extend(recording.map(|states| (Channel::CameraRecording, states)));
        states.extend(flight_modes(&table).map(|states| (Channel::FlightMode, states)));
        FlightLog::try_new(FlightData {
            meta: LogMeta {
                source: Source {
                    format: self.format().to_owned(),
                    format_version: None,
                    importer: IMPORTER.to_owned(),
                },
                ..LogMeta::default()
            },
            series: series(&table),
            states,
            events: events(&table, &timeline, &videos),
            traffic: Vec::new(),
            timeline,
        })
        .map_err(|error| ImportError::Parse(error.to_string()))
    }
}

/// The cells of the file, by the name of their column in lower case, without its unit
struct Table {
    /// The place and the unit of each column
    columns: HashMap<String, (usize, String)>,
    rows: Vec<csv::StringRecord>,
}

impl Table {
    fn read(bytes: &[u8]) -> Result<Self, ImportError> {
        let text = String::from_utf8_lossy(bytes);
        let mut reader = csv::ReaderBuilder::new()
            .flexible(true)
            .trim(csv::Trim::All)
            .from_reader(text.trim_start_matches('\u{feff}').as_bytes());
        let parse = |error: csv::Error| ImportError::Parse(error.to_string());
        let header = reader.headers().map_err(parse)?.clone();
        let mut columns = HashMap::new();
        for (place, name) in header.iter().enumerate() {
            let name = name.to_ascii_lowercase();
            let (name, unit) = match name.split_once('(') {
                Some((name, unit)) => (name, unit.trim_end_matches(')')),
                None => (name.as_str(), ""),
            };
            // The sticks have two columns of the same name: their raw values, and in percent
            let name = match unit {
                "percent" => format!("{name}_percent"),
                _ => name.to_owned(),
            };
            columns.entry(name).or_insert((place, unit.to_owned()));
        }
        let rows: Vec<_> = reader.records().collect::<Result<_, _>>().map_err(parse)?;
        if rows.is_empty() {
            return Err(ImportError::Parse("the file has no rows".to_owned()));
        }
        let mut table = Table { columns, rows };
        // Some rows aren't in the order of their times
        if let Some(times) = table.numbers("time") {
            let mut order: Vec<usize> = (0..times.len()).collect();
            order.sort_by(|&a, &b| times[a].total_cmp(&times[b]));
            table.rows = order.iter().map(|&row| table.rows[row].clone()).collect();
        }
        Ok(table)
    }

    /// The texts of a column, empty where it has none
    fn texts(&self, name: &str) -> Option<impl Iterator<Item = &str>> {
        let (place, _) = *self.columns.get(name).as_ref()?;
        Some(
            self.rows
                .iter()
                .map(move |row| row.get(*place).unwrap_or_default()),
        )
    }

    /// The numbers of a column, NaN where it has none
    fn numbers(&self, name: &str) -> Option<Vec<f64>> {
        let number = |text: &str| text.parse().ok().filter(|v: &f64| v.is_finite());
        Some(
            self.texts(name)?
                .map(|text| number(text).unwrap_or(f64::NAN))
                .collect(),
        )
    }

    /// The numbers of a column in the unit of the model; none in a unit not known, rather than
    /// wrong ones
    fn measures(&self, name: &str) -> Option<Vec<f64>> {
        let (_, unit) = self.columns.get(name)?;
        let to_model: fn(f64) -> f64 = match unit.as_str() {
            "feet" | "ft" => |v| v * 0.3048,
            "mph" => |v| v * 0.44704,
            "km/h" | "kmh" | "kmph" | "kph" => |v| v / 3.6,
            "knots" | "kn" => |v| v * 1852.0 / 3600.0,
            "f" => |v| (v - 32.0) / 1.8,
            "ma" => |v| v / 1000.0,
            "" | "meters" | "meter" | "m" | "m/s" | "c" | "v" | "a" | "degrees" | "percent" => {
                |v| v
            }
            _ => return None,
        };
        Some(self.numbers(name)?.into_iter().map(to_model).collect())
    }

    /// Where a column of 0 and 1 is 1
    fn marks(&self, name: &str) -> Option<Vec<bool>> {
        Some(self.numbers(name)?.into_iter().map(|v| v == 1.0).collect())
    }
}

fn timeline(table: &Table) -> Result<Timeline, ImportError> {
    let missing = || ImportError::Parse("the time of some rows is missing".to_owned());
    let mut ms = table.numbers("time").ok_or_else(missing)?;
    if ms.iter().any(|ms| ms.is_nan()) {
        return Err(missing());
    }
    // Some flights start later than 0: their times count from when the aircraft was turned on
    let first = ms[0];
    ms.iter_mut().for_each(|ms| *ms -= first);
    // The dates are to the second: the start each tells is off by less than one, either way, and
    // their middle is close
    let dates = table.texts("datetime").into_iter().flatten();
    let mut starts: Vec<_> = dates
        .zip(&ms)
        .filter_map(|(date, ms)| {
            let date = NaiveDateTime::parse_from_str(date, "%Y-%m-%d %H:%M:%S").ok()?;
            Some(date.and_utc() - TimeDelta::milliseconds(*ms as i64))
        })
        .collect();
    starts.sort_unstable();
    Ok(Timeline::new(
        starts.get(starts.len() / 2).copied(),
        ms.into_iter().map(|ms| ms / 1000.0).collect(),
    ))
}

fn series(table: &Table) -> BTreeMap<Channel, Series> {
    let mut series = BTreeMap::new();
    let mut add = |channel, values: Option<Vec<f64>>| {
        let Some(values) = values.filter(|values| values.iter().any(|v| !v.is_nan())) else {
            return;
        };
        series.insert(
            channel,
            match channel {
                Channel::Latitude | Channel::Longitude => Series::F64(values),
                _ => Series::F32(values.into_iter().map(|v| v as f32).collect()),
            },
        );
    };
    let measures = |name| table.measures(name);
    // A 0 is what Airdata writes for a value the log doesn't have: it can't be one of these
    let not_zero = |name: &str| {
        let values = table.measures(name)?;
        Some(
            values
                .into_iter()
                .map(|v| if v == 0.0 { f64::NAN } else { v })
                .collect::<Vec<_>>(),
        )
    };
    // Likewise, but for one that can be 0: when it always is
    let not_all_zero = |name| measures(name).filter(|v| v.iter().any(|v| *v != 0.0 && !v.is_nan()));

    // Without a position, both are 0
    let mut located = Vec::new();
    if let (Some(mut latitude), Some(mut longitude)) = (measures("latitude"), measures("longitude"))
    {
        for (latitude, longitude) in latitude.iter_mut().zip(&mut longitude) {
            let there = (*latitude != 0.0 || *longitude != 0.0)
                && latitude.abs() <= 90.0
                && longitude.abs() <= 180.0;
            if !there {
                (*latitude, *longitude) = (f64::NAN, f64::NAN);
            }
            located.push(there);
        }
        add(Channel::Latitude, Some(latitude));
        add(Channel::Longitude, Some(longitude));
    }
    add(
        Channel::HeightAboveTakeoff,
        measures("height_above_takeoff").or_else(|| measures("ascent")),
    );
    add(
        Channel::AltitudeMsl,
        measures("altitude_above_sealevel").or_else(|| measures("altitude")),
    );
    add(Channel::HeightAboveGroundMeasured, not_zero("height_sonar"));
    add(
        Channel::Derived(Derived::HeightAboveGround),
        measures("height_above_ground_at_drone_location"),
    );
    add(Channel::HorizontalSpeed, measures("speed"));
    add(Channel::Velocity(Axis::North), measures("xspeed"));
    add(Channel::Velocity(Axis::East), measures("yspeed"));
    // Positive down in the file
    let down = measures("zspeed");
    add(
        Channel::VerticalSpeed,
        down.map(|v| v.into_iter().map(|v| 0.0 - v).collect()),
    );
    // 0 as long as there is no position
    let distance = measures("distance").map(|mut distance| {
        for (distance, there) in distance.iter_mut().zip(&located) {
            if !there {
                *distance = f64::NAN;
            }
        }
        distance
    });
    add(Channel::DistanceToHome, distance);
    add(Channel::DistanceTraveled, measures("mileage"));

    let heading = |name| {
        let values = measures(name)?;
        Some(
            values
                .into_iter()
                .map(|v| v.rem_euclid(360.0))
                .collect::<Vec<_>>(),
        )
    };
    add(Channel::Attitude(Angle::Yaw), heading("compass_heading"));
    add(Channel::Attitude(Angle::Pitch), measures("pitch"));
    add(Channel::Attitude(Angle::Roll), measures("roll"));
    // The three angles are 0 in the rows that have none, often between others that have them
    let angles = ["gimbal_pitch", "gimbal_roll", "gimbal_heading"].map(&measures);
    let aimed: Vec<bool> = (0..table.rows.len())
        .map(|row| angles.iter().flatten().any(|values| values[row] != 0.0))
        .collect();
    let aims = |name, values: Option<Vec<f64>>| {
        not_all_zero(name)?;
        let mut values = values?;
        for (value, _) in values.iter_mut().zip(&aimed).filter(|(_, aimed)| !**aimed) {
            *value = f64::NAN;
        }
        Some(values)
    };
    for (angle, name, values) in [
        (Angle::Pitch, "gimbal_pitch", measures("gimbal_pitch")),
        (Angle::Roll, "gimbal_roll", measures("gimbal_roll")),
        (Angle::Yaw, "gimbal_heading", heading("gimbal_heading")),
    ] {
        add(Channel::Gimbal(angle), aims(name, values));
    }

    for (stick, name) in [
        (Stick::Roll, "rc_aileron"),
        (Stick::Pitch, "rc_elevator"),
        (Stick::Throttle, "rc_throttle"),
        (Stick::Yaw, "rc_rudder"),
    ] {
        // The raw values are finer than the percents
        let raw = table.numbers(name).map(|v| (v, STICK));
        let values =
            raw.or_else(|| Some((table.numbers(&format!("{name}_percent"))?, (0.0, 100.0))));
        let commands = values.map(|(values, (center, travel))| {
            let command = |v: f64| ((v - center) / travel).clamp(-1.0, 1.0);
            values.into_iter().map(command).collect::<Vec<_>>()
        });
        // One at the center all along wasn't in the log
        let moves = |values: &Vec<f64>| values.iter().any(|v| *v != 0.0 && !v.is_nan());
        let commands = commands.filter(moves);
        add(Channel::Stick(stick), commands);
    }

    add(Channel::Satellites, measures("satellites"));
    add(Channel::GnssSignalLevel, not_all_zero("gpslevel"));
    add(Channel::WindSpeed, measures("wind_speed"));
    add(Channel::WindDirection, heading("wind_direction"));

    let battery = |channel| Channel::Battery(BatteryId::Total, channel);
    add(
        battery(BatteryChannel::ChargeLevel),
        measures("battery_percent"),
    );
    let voltage = not_zero("voltage");
    // Before the first message of the battery, its voltage and its current are both 0
    let current = measures("current").map(|mut current| {
        for (current, voltage) in current.iter_mut().zip(voltage.iter().flatten()) {
            if voltage.is_nan() {
                *current = f64::NAN;
            }
        }
        current
    });
    // 0 all along on some flights whose log has one
    let current = current.filter(|v| v.iter().any(|v| *v != 0.0 && !v.is_nan()));
    add(battery(BatteryChannel::Voltage), voltage);
    add(battery(BatteryChannel::Current), current);
    add(
        battery(BatteryChannel::Temperature),
        // 32 °F all along when the log has none
        not_all_zero("battery_temperature"),
    );
    for cell in 1..=u8::MAX {
        let name = format!("voltagecell{cell}");
        if !table.columns.contains_key(&name) {
            break;
        }
        add(battery(BatteryChannel::CellVoltage(cell)), not_zero(&name));
    }
    series
}

/// The rows where a video starts, or the state of the camera: on some flights, the column marks
/// only the row of the start; on the others it stays on, and tells when the video stops too.
fn videos(table: &Table) -> (Vec<usize>, Option<States>) {
    let marks = table.marks("isvideo").unwrap_or_default();
    if marks.windows(2).any(|pair| pair == [true, true]) {
        let states = States::from_frames(marks.into_iter().map(StateValue::bool));
        return (Vec::new(), Some(states));
    }
    (rises(&marks).collect(), None)
}

/// The rows where a mark appears
fn rises(marks: &[bool]) -> impl Iterator<Item = usize> + '_ {
    (0..marks.len()).filter(|&i| marks[i] && (i == 0 || !marks[i - 1]))
}

fn events(table: &Table, timeline: &Timeline, videos: &[usize]) -> Vec<Event> {
    let event = |row: usize, kind, message: Option<&str>| Event {
        t: timeline.t[row],
        kind,
        severity: Severity::Info,
        message: message.map(str::to_owned),
        value: None,
        count: 1,
        origin: EventOrigin::Recorded,
    };
    let photos = table.marks("isphoto").unwrap_or_default();
    let messages = table.texts("message").into_iter().flatten().enumerate();
    let mut events: Vec<Event> = rises(&photos)
        .map(|row| event(row, EventKind::Photo, None))
        .chain(
            videos
                .iter()
                .map(|&row| event(row, EventKind::VideoStart, None)),
        )
        .chain(
            messages
                .filter(|(_, text)| !text.is_empty())
                .map(|(row, text)| event(row, EventKind::Message, Some(text))),
        )
        .collect();
    events.sort_by(|a, b| a.t.total_cmp(&b.t));
    events
}

/// The flight modes; with the number the log has, for one this version has no name for: those
/// shown under one name are one value
fn flight_modes(table: &Table) -> Option<States> {
    let names = table.texts("flycstate")?;
    if table.texts("flycstate")?.all(str::is_empty) {
        return None;
    }
    let codes = table.numbers("flycstateraw").unwrap_or_default();
    let modes = names.enumerate().map(|(row, name)| {
        let mode = flight_mode(name);
        match codes.get(row) {
            Some(code) if mode.category == StateCategory::Other && !code.is_nan() => {
                mode.with_code(*code as i64)
            }
            _ => mode,
        }
    });
    Some(States::from_frames(modes))
}

/// A flight mode from its name in the file, such as `Assisted_Takeoff`: under the name pilots
/// know where it has one, else its own
fn flight_mode(name: &str) -> StateValue {
    use StateCategory::*;
    let key: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let has = |part: &str| key.contains(part);
    let (label, category) = match key.as_str() {
        "" => ("Unknown", Other),
        "manual" => ("Manual", Manual),
        "pgps" | "gpsatti" | "hover" => ("P-GPS", Positioning),
        "atti" | "patti" | "attihover" | "attilimited" => ("Atti", Attitude),
        "tripod" => ("Tripod", Positioning),
        "cinematic" | "cine" => ("Cine", Positioning),
        "waypoint" | "waypoints" | "gpswaypoint" => ("Waypoints", Automatic),
        "activetrack" => ("ActiveTrack", Automatic),
        "tapfly" => ("TapFly", Automatic),
        "quickshot" => ("QuickShot", Automatic),
        "mastershot" | "mastershots" => ("MasterShots", Automatic),
        "pano" => ("Pano", Automatic),
        "joystick" => ("Joystick", Positioning),
        "gpsnovice" => ("Beginner", Positioning),
        "gpscl" => ("Course lock", Automatic),
        "gpshotpoint" => ("POI", Automatic),
        "palmcontrol" => ("Palm control", Automatic),
        // The Cine mode of the recent aircraft
        "detour" => ("Gentle", Positioning),
        _ if has("gohome") || has("returntohome") => ("Go home", ReturnHome),
        _ if has("takeoff") || has("motorsstarted") => ("Takeoff", Takeoff),
        _ if has("landing") => ("Landing", Landing),
        _ if has("sport") => ("Sport", Sport),
        _ => return StateValue::new(name.replace('_', " "), Other),
    };
    StateValue::new(label, category)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "time(millisecond),datetime(utc),latitude,longitude,height_above_takeoff(feet),\
        height_above_ground_at_drone_location(feet),altitude_above_seaLevel(feet),height_sonar(feet),\
        speed(mph),distance(feet),mileage(feet),satellites,gpslevel,voltage(v), xSpeed(mph), ySpeed(mph), zSpeed(mph), \
        compass_heading(degrees), pitch(degrees), roll(degrees),isPhoto,isVideo,rc_elevator,rc_elevator(percent),\
        gimbal_heading(degrees),gimbal_pitch(degrees),gimbal_roll(degrees),battery_percent,voltageCell1,voltageCell2,\
        voltageCell3,current(A),battery_temperature(f),flycStateRaw,flycState,message";
    const ROWS: &str = "\
        0,2024-06-01 10:00:00,0,0,0,Available with a subscription,1000,0,0,0,0,9,0,0,0,0,0,350, -2, 1,0,0,1024,0,-10,0,0,90,0,0,0,0,77,41,Motors_Started,\n\
        1000,2024-06-01 10:00:02,45,6,10,,1010,8,10,20,30,10,0,8.1,10,0,-5,0, -2, 1,1,1,1684,100,20,-90,0,90,4.05,4.1,0,12,77,11,AutoTakeoff,\"Fly safely, please\"\n\
        2000,2024-06-01 10:00:02,45.001,6,20,,1020,0,10,20,60,10,0,8,0,10,5,10, -2, 1,0,0,364,-100,20,-90,0,89,4,4.05,0,11,86,15,Go_Home,\n";

    fn import(text: &str) -> FlightLog {
        let importer = AirdataImporter;
        importer
            .import(text.as_bytes(), &ImportContext::default())
            .unwrap()
    }

    #[test]
    fn the_columns_are_in_the_units_and_the_signs_of_the_model() {
        let flight = import(&format!("{HEADER}\n{ROWS}"));
        let close = |channel: Channel, expected: [f64; 3]| {
            let values: Vec<f64> = flight.series(channel).unwrap().iter().collect();
            for (value, expected) in values.iter().zip(expected) {
                let same = value.is_nan() && expected.is_nan();
                assert!(
                    same || (value - expected).abs() < 1e-4,
                    "{channel:?} {values:?}"
                );
            }
        };
        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        let none = f64::NAN;
        close(Channel::Latitude, [none, 45.0, 45.001]);
        close(Channel::HeightAboveTakeoff, [0.0, 3.048, 6.096]);
        close(Channel::AltitudeMsl, [304.8, 307.848, 310.896]);
        close(Channel::HeightAboveGroundMeasured, [none, 2.4384, none]);
        close(Channel::HorizontalSpeed, [0.0, 4.4704, 4.4704]);
        close(Channel::VerticalSpeed, [0.0, 2.2352, -2.2352]);
        close(Channel::Gimbal(Angle::Yaw), [350.0, 20.0, 20.0]);
        close(Channel::DistanceToHome, [none, 6.096, 6.096]);
        close(Channel::Stick(Stick::Pitch), [0.0, 1.0, -1.0]);
        close(battery(BatteryChannel::Voltage), [none, 8.1, 8.0]);
        close(battery(BatteryChannel::Current), [none, 12.0, 11.0]);
        close(battery(BatteryChannel::Temperature), [25.0, 25.0, 30.0]);
        close(battery(BatteryChannel::CellImbalance), [none, 0.05, 0.05]);
        // What the file only has zeros or a sentence for
        for missing in [
            Channel::GnssSignalLevel,
            Channel::Gimbal(Angle::Roll),
            Channel::Derived(Derived::HeightAboveGround),
            battery(BatteryChannel::CellVoltage(3)),
        ] {
            assert!(!flight.has(missing), "{missing:?}");
        }
        // The middle of the starts the dates tell
        assert_eq!(
            flight.summary.start.unwrap().to_rfc3339(),
            "2024-06-01T10:00:00+00:00"
        );
    }

    #[test]
    fn the_marks_and_the_messages_are_events_and_the_modes_have_their_category() {
        let flight = import(&format!("{HEADER}\n{ROWS}"));
        let events = flight
            .events
            .iter()
            .filter(|e| e.origin == EventOrigin::Recorded);
        let events: Vec<_> = events
            .map(|e| (e.t, e.kind, e.message.as_deref()))
            .collect();
        assert_eq!(
            events,
            [
                (1.0, EventKind::Photo, None),
                (1.0, EventKind::VideoStart, None),
                (1.0, EventKind::Message, Some("Fly safely, please")),
            ]
        );
        // The end of the video isn't told
        assert!(!flight.has(Channel::CameraRecording));
        assert_eq!((flight.summary.photos, flight.summary.videos), (1, 1));
        let modes = &flight.states(Channel::FlightMode).unwrap().values;
        let modes: Vec<_> = modes
            .iter()
            .map(|m| (m.label.as_str(), m.category, m.code))
            .collect();
        assert_eq!(
            modes,
            [
                ("Takeoff", StateCategory::Takeoff, None),
                ("Go home", StateCategory::ReturnHome, None),
            ]
        );
    }

    #[test]
    fn a_file_in_metric_units_whose_video_mark_stays_on_is_read_too() {
        let flight = import(
            "\u{feff}time(millisecond),datetime(utc),latitude,longitude,speed(km/h),distance(leagues),isVideo,rc_rudder(percent)\r\n\
             0,2024-06-01 10:00:00,45,6,36,1,0,0\r\n\
             1000,2024-06-01 10:00:01,45,6,36,1,1,50\r\n\
             2000,2024-06-01 10:00:02,45,6,36,1,1,50\r\n\
             3000,2024-06-01 10:00:03,45,6,36,1,0,-50\r\n",
        );
        assert_eq!(flight.value_at(Channel::HorizontalSpeed, 0.0), Some(10.0));
        assert_eq!(flight.value_at(Channel::Stick(Stick::Yaw), 1.0), Some(0.5));
        // A unit not known: left out
        assert!(!flight.has(Channel::DistanceToHome));
        let recordings = flight.recordings();
        assert_eq!(recordings.len(), 1);
        assert_eq!(recordings[0].span, 1.0..3.0);
    }

    #[test]
    fn rows_out_of_order_and_a_late_first_time_are_mended() {
        let flight = import(
            "time(millisecond),datetime(utc),latitude,longitude,speed(m/s),rc_rudder,current(A),battery_temperature(f),flycState\n\
             5000,,45,6,1,1024,0,32,Quick_Shot\n\
             5200,2024-06-01 10:00:00,45,6,3,1024,0,32,Detour\n\
             5100,2024-06-01 10:00:00,45,6,2,1024,0,32,Some_Mode\n",
        );
        assert_eq!(flight.timeline.t, [0.0, 0.1, 0.2]);
        let speed: Vec<f64> = flight
            .series(Channel::HorizontalSpeed)
            .unwrap()
            .iter()
            .collect();
        assert_eq!(speed, [1.0, 2.0, 3.0]);
        // Those at 0 all along, which the log doesn't have
        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        assert!(!flight.has(Channel::Stick(Stick::Yaw)));
        assert!(!flight.has(battery(BatteryChannel::Current)));
        assert!(!flight.has(battery(BatteryChannel::Temperature)));
        let modes = &flight.states(Channel::FlightMode).unwrap().values;
        let modes: Vec<_> = modes
            .iter()
            .map(|m| (m.label.as_str(), m.category))
            .collect();
        assert_eq!(
            modes,
            [
                ("QuickShot", StateCategory::Automatic),
                ("Some Mode", StateCategory::Other),
                ("Gentle", StateCategory::Positioning),
            ]
        );
    }

    #[test]
    fn the_gimbal_is_missing_in_the_rows_without_its_angles() {
        let flight = import(
            "time(millisecond),datetime(utc),latitude,longitude,gimbal_heading(degrees),gimbal_pitch(degrees),gimbal_roll(degrees)\n\
             0,2024-06-01 10:00:00,45,6,90,0,0\n\
             100,2024-06-01 10:00:00,45,6,0,0,0\n\
             200,2024-06-01 10:00:00,45,6,0,-20,0\n",
        );
        let values = |angle| -> Vec<Option<f64>> {
            let series = flight.series(Channel::Gimbal(angle)).unwrap();
            series.iter().map(|v| (!v.is_nan()).then_some(v)).collect()
        };
        assert_eq!(values(Angle::Yaw), [Some(90.0), None, Some(0.0)]);
        assert_eq!(values(Angle::Pitch), [Some(0.0), None, Some(-20.0)]);
    }

    #[test]
    fn only_its_files_are_recognized() {
        let sniff = |head: &str| AirdataImporter.sniff("flight.csv", head.as_bytes());
        assert_eq!(sniff(HEADER), Confidence::Sure);
        assert_eq!(sniff("time,latitude,longitude\n0,1,2"), Confidence::No);
        assert_eq!(sniff(""), Confidence::No);
        let empty = AirdataImporter.import(HEADER.as_bytes(), &ImportContext::default());
        assert!(matches!(empty, Err(ImportError::Parse(_))));
    }
}
