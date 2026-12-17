//! The CSV Litchi records of each flight, in its folder `flightlogs`.
//!
//! Most values are there twice: in the units the pilot chose, rounded to the foot and to the
//! degree by the old versions, and raw, as the aircraft sent them. The raw ones are read, the others
//! where a file doesn't have them.

use std::collections::BTreeMap;

use dji_log_parser::record::osd::FlightMode;
use dronerefly_model::{
    Aircraft, Angle, App, Axis, BatteryChannel, BatteryId, BatteryInfo, Channel, Device, Direction,
    Event, EventKind, EventOrigin, Flag, FlightData, FlightLog, Link, LogMeta, Series, Severity,
    Source, StateCategory, StateValue, States, Stick, Timeline,
};

use crate::table::{date, insert, rises, without_zeros, Table};
use crate::{airdata, dji, Confidence, ImportContext, ImportError, Importer, Needs, IMPORTER};

/// The raw value of a stick at its end, from 0 at its center
const STICK: f64 = 660.0;

pub struct LitchiImporter;

impl Importer for LitchiImporter {
    fn format(&self) -> &'static str {
        "Litchi CSV"
    }

    fn sniff(&self, _name: &str, head: &[u8]) -> Confidence {
        let head = String::from_utf8_lossy(head).to_ascii_lowercase();
        let header = head.lines().next().unwrap_or_default();
        let has = |name: &str| header.contains(name);
        // A flight, rather than a mission or the flight of another app, which have none of these
        let own = has("isflying") || has("planename") || has("dronetype");
        let time = has("time(millisecond)") || has("datetime(utc)");
        if own && time && has("latitude") {
            Confidence::Sure
        } else {
            Confidence::No
        }
    }

    fn needs(&self, _bytes: &[u8]) -> Result<Needs, ImportError> {
        Ok(Needs::Nothing)
    }

    fn import(&self, bytes: &[u8], _ctx: &ImportContext) -> Result<FlightLog, ImportError> {
        let mut table = Table::read(bytes)?;
        // The last row can be cut where the recording stopped: its last number is then wrong
        let width = table.rows[0].len();
        if table.rows.len() > 1 && table.rows.last().is_some_and(|row| row.len() < width) {
            table.rows.pop();
        }
        // Some rows are written twice
        let time = table.columns.get("time").or(table.columns.get("datetime"));
        if let Some(&(time, _)) = time {
            table.rows.dedup_by(|b, a| b.get(time) == a.get(time));
        }
        let timeline = table.timeline();
        FlightLog::try_new(FlightData {
            meta: meta(&table, self.format()),
            series: series(&table),
            states: states(&table),
            events: events(&table, &timeline),
            traffic: Vec::new(),
            timeline,
        })
        .map_err(|error| ImportError::Parse(error.to_string()))
    }
}

fn meta(table: &Table, format: &str) -> LogMeta {
    // Written once, in the first row
    let text = |name: &str| {
        let mut texts = table.texts(name)?;
        let none = ["", "0", "null", "(null)"];
        texts.find(|text| !none.contains(text)).map(str::to_owned)
    };
    let number = |name: &str| text(name)?.parse::<f64>().ok();
    // "Litchi_iOS_2.7.0", "Litchi_4.26.9-g": only the one of iOS names its system
    let app = text("appversion").map(|app| {
        let version = app.strip_prefix("Litchi_").unwrap_or(&app);
        let (platform, version) = match version.strip_prefix("iOS_") {
            Some(version) => ("iOS", version),
            None => ("Android", version),
        };
        App {
            name: Some("Litchi".to_owned()),
            platform: Some(platform.to_owned()),
            version: Some(version.to_owned()),
        }
    });
    let cells = (1..=6).filter(|cell| number(&format!("battery_cell{cell}")).is_some());
    let battery = BatteryInfo {
        id: BatteryId::Total,
        serial: text("batteryserialnumber"),
        cell_count: Some(cells.count() as u8).filter(|&cells| cells > 0),
        cycle_count: number("dischargecount").map(|cycles| cycles as u32),
        full_capacity: number("center_battery.fullcapacity").map(|capacity| capacity as u32),
        health: None,
        firmware: None,
    };
    LogMeta {
        source: Source {
            format: format.to_owned(),
            format_version: None,
            importer: IMPORTER.to_owned(),
        },
        aircraft: Aircraft {
            name: text("planename"),
            manufacturer: Some("DJI".to_owned()),
            // The numbers are Litchi's: those seen in a flight of the aircraft
            model: match number("dronetype") {
                Some(21.0) => Some("Spark".to_owned()),
                Some(22.0) => Some("Mavic Air".to_owned()),
                _ => None,
            },
            serial: text("flycontrollerserialnumber"),
            firmware: None,
        },
        remote: Device {
            serial: text("remoteserialnumber"),
            ..Device::default()
        }
        .known(),
        batteries: vec![battery],
        app,
        utc_offset: utc_offset(table),
        ..LogMeta::default()
    }
}

/// Seconds the local times are ahead of those in UTC: to a quarter of an hour, as the two are
/// written a moment apart
fn utc_offset(table: &Table) -> Option<i32> {
    let mut dates = table.texts("datetime")?.zip(table.texts("datetime_local")?);
    let ahead = dates.find_map(|(utc, local)| Some(date(local)? - date(utc)?))?;
    let quarters = (ahead.num_seconds() as f64 / 900.0).round() as i32;
    Some(quarters * 900)
}

fn series(table: &Table) -> BTreeMap<Channel, Series> {
    let mut series = BTreeMap::new();
    let mut add = |channel, values| insert(&mut series, channel, values);
    let scaled = |name: &str, scale: f64| {
        let values = table.numbers(name)?;
        values.iter().any(|v| !v.is_nan()).then_some(())?;
        Some(values.into_iter().map(|v| v * scale).collect::<Vec<_>>())
    };
    // The raw values are in decimeters, decimeters per second and tenths of a degree
    let raw_or = |raw: &str, name: &str| scaled(raw, 0.1).or_else(|| table.measures(name));
    let negated = |values: Option<Vec<f64>>| -> Option<Vec<f64>> {
        Some(values?.into_iter().map(|v| 0.0 - v).collect())
    };
    let heading = |values: Option<Vec<f64>>| -> Option<Vec<f64>> {
        Some(values?.into_iter().map(|v| v.rem_euclid(360.0)).collect())
    };
    // Millivolts, or volts: no cell nor battery is near 100 V
    let volts = |values: Option<Vec<f64>>| -> Option<Vec<f64>> {
        let values = without_zeros(values?).into_iter();
        Some(
            values
                .map(|v| if v > 100.0 { v / 1000.0 } else { v })
                .collect(),
        )
    };
    // 0 all along on the aircraft or the phones that don't have it
    let not_all_zero =
        |values: Option<Vec<f64>>| values.filter(|v| v.iter().any(|v| *v != 0.0 && !v.is_nan()));

    let mut located = Vec::new();
    if let Some((latitude, longitude, there)) = table.positions("latitude", "longitude") {
        add(Channel::Latitude, Some(latitude));
        add(Channel::Longitude, Some(longitude));
        located = there;
    }
    if let Some((latitude, longitude, there)) = table.positions("home_latitude", "home_longitude") {
        add(Channel::HomeLatitude, Some(latitude));
        add(Channel::HomeLongitude, Some(longitude));
        for (located, home) in located.iter_mut().zip(there) {
            *located &= home;
        }
    }
    // 0 without a position or a home point
    let distance = raw_or("distanceraw", "distance").map(|mut distance| {
        for (distance, _) in distance
            .iter_mut()
            .zip(&located)
            .filter(|(_, there)| !**there)
        {
            *distance = f64::NAN;
        }
        distance
    });
    add(Channel::DistanceToHome, distance);
    add(
        Channel::HeightAboveTakeoff,
        raw_or("altituderaw", "altitude"),
    );
    add(
        Channel::HeightAboveGroundMeasured,
        table.measures("ultrasonicheight").map(without_zeros),
    );

    // Its column named speed is that in three dimensions: the model computes both
    add(
        Channel::Velocity(Axis::North),
        raw_or("velocityxraw", "velocityx"),
    );
    add(
        Channel::Velocity(Axis::East),
        raw_or("velocityyraw", "velocityy"),
    );
    // Positive down in the file
    let down = raw_or("velocityzraw", "velocityz");
    add(Channel::VerticalSpeed, negated(down));

    let yaw = raw_or("yawraw", "yaw");
    add(Channel::Attitude(Angle::Yaw), heading(yaw));
    // The raw one is positive nose down, the other nose up
    let pitch = negated(scaled("pitchraw", 0.1)).or_else(|| table.measures("pitch"));
    add(Channel::Attitude(Angle::Pitch), pitch);
    add(Channel::Attitude(Angle::Roll), raw_or("rollraw", "roll"));
    let gimbal = |angle: &str| {
        let written = [format!("gimbal{angle}"), format!("gimbal_{angle}")];
        let written = written.iter().find_map(|name| table.measures(name));
        scaled(&format!("gimbal{angle}raw"), 0.1).or(written)
    };
    add(Channel::Gimbal(Angle::Pitch), gimbal("pitch"));
    add(Channel::Gimbal(Angle::Roll), gimbal("roll"));
    // It can go past a turn
    add(Channel::Gimbal(Angle::Yaw), heading(gimbal("yaw")));

    for (stick, name) in [
        (Stick::Roll, "rc_aileron"),
        (Stick::Pitch, "rc_elevator"),
        (Stick::Throttle, "rc_throttle"),
        (Stick::Yaw, "rc_rudder"),
    ] {
        let values = scaled(name, 1.0 / STICK);
        let values = values.map(|v| v.into_iter().map(|v| v.clamp(-1.0, 1.0)).collect());
        add(Channel::Stick(stick), values);
    }
    for (link, name) in [
        (Link::Uplink, "uplinksignalquality"),
        (Link::Downlink, "downlinksignalquality"),
    ] {
        add(Channel::Signal(link), not_all_zero(table.numbers(name)));
    }
    add(Channel::Satellites, table.numbers("satellites"));
    for (direction, name) in [
        (Direction::Front, "frontavoiddist"),
        (Direction::Back, "backavoiddist"),
        (Direction::Left, "leftavoiddist"),
        (Direction::Right, "rightavoiddist"),
        (Direction::Up, "upavoiddist"),
        (Direction::Down, "downavoiddist"),
    ] {
        let values = table.numbers(name).map(without_zeros);
        add(Channel::Obstacle(direction), values);
    }

    let battery = |channel| Channel::Battery(BatteryId::Total, channel);
    let voltage = table.numbers("currentvoltage");
    let voltage = volts(voltage.or_else(|| table.measures("voltage")));
    // Before the first message of the battery, all its values are 0
    let sent = |values: Option<Vec<f64>>| {
        let mut values = values?;
        for (value, voltage) in values.iter_mut().zip(voltage.iter().flatten()) {
            if voltage.is_nan() {
                *value = f64::NAN;
            }
        }
        Some(values)
    };
    add(
        battery(BatteryChannel::ChargeLevel),
        sent(table.numbers("remainpowerpercent")),
    );
    // Negative when discharging
    let current = scaled("currentcurrent", -0.001);
    add(battery(BatteryChannel::Current), sent(current));
    add(
        battery(BatteryChannel::RemainingCapacity),
        sent(
            table
                .numbers("currentelectricity")
                .or_else(|| table.numbers("center_battery.remainedcapacity")),
        ),
    );
    // In tenths of a kelvin, or in degrees Celsius
    let temperature = table.measures("batterytemperature").map(without_zeros);
    let celsius = |v: f64| if v > 200.0 { v / 10.0 - 273.15 } else { v };
    add(
        battery(BatteryChannel::Temperature),
        temperature.map(|v| v.into_iter().map(celsius).collect()),
    );
    for cell in 1..=6 {
        let values = volts(table.numbers(&format!("battery_cell{cell}")));
        add(battery(BatteryChannel::CellVoltage(cell)), values);
    }
    add(battery(BatteryChannel::Voltage), voltage);
    series
}

fn states(table: &Table) -> BTreeMap<Channel, States> {
    let mut states = BTreeMap::new();
    for (channel, name) in [
        (Channel::MotorsOn, "ismotorson"),
        (Channel::CameraRecording, "istakingvideo"),
        (Channel::Flag(Flag::ObstacleBraking), "isbrakingtoavoid"),
    ] {
        if let Some(marks) = table.marks(name) {
            let values = marks.into_iter().map(StateValue::bool);
            states.insert(channel, States::from_frames(values));
        }
    }
    if let Some(flying) = table.marks("isflying") {
        let values = flying.into_iter().map(|flying| match flying {
            true => StateValue::new("In air", StateCategory::Off),
            false => StateValue::new("On ground", StateCategory::On),
        });
        states.insert(Channel::OnGround, States::from_frames(values));
    }
    let rows = table.rows.len();
    let codes = table.numbers("flystate");
    let names = table.texts("flightmode").map(Iterator::collect::<Vec<_>>);
    if codes.is_some() || names.is_some() {
        let codes = codes.unwrap_or_else(|| vec![f64::NAN; rows]);
        let names = names.unwrap_or_else(|| vec![""; rows]);
        let modes = codes.into_iter().zip(names);
        let modes = modes.map(|(code, name)| flight_mode(code, name));
        states.insert(Channel::FlightMode, States::from_frames(modes));
    }
    states
}

/// A flight mode from its number, the same in all the versions of Litchi while its name changes:
/// "NAVI", "WP" and "F-WP" are one mode
fn flight_mode(code: f64, name: &str) -> StateValue {
    // Positioned by the camera below, without satellites: under the number of P-GPS
    if name.to_ascii_lowercase().contains("opti") {
        return StateValue::new("OPTI", StateCategory::Positioning);
    }
    if (0.0..=255.0).contains(&code) {
        dji::flight_mode(FlightMode::from(code as u8))
    } else {
        airdata::flight_mode(name)
    }
}

fn events(table: &Table, timeline: &Timeline) -> Vec<Event> {
    let event = |row: usize, kind, severity, message: Option<&str>| Event {
        t: timeline.t[row],
        kind,
        severity,
        message: message.map(str::to_owned),
        value: None,
        count: 1,
        origin: EventOrigin::Recorded,
    };
    let photos = table.marks("istakingphoto").unwrap_or_default();
    let mut events: Vec<Event> = rises(&photos)
        .map(|row| event(row, EventKind::Photo, Severity::Info, None))
        .collect();
    for (name, severity) in [
        ("app_tip", Severity::Info),
        ("app_warning", Severity::Warning),
    ] {
        // One message can hold over several rows
        let mut last = "";
        for (row, text) in table.texts(name).into_iter().flatten().enumerate() {
            if !text.is_empty() && text != last {
                events.push(event(row, EventKind::Message, severity, Some(text)));
            }
            last = text;
        }
    }
    events.sort_by(|a, b| a.t.total_cmp(&b.t));
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "latitude,longitude,altitude(feet),ultrasonicHeight(feet),speed(mph),time(millisecond),\
        datetime(utc),datetime(local),satellites,home_latitude,home_longitude,isflying,istakingphoto,\
        remainPowerPercent,currentCurrent,currentElectricity,currentVoltage,batteryTemperature,dischargeCount,\
        flightmode,isMotorsOn,isTakingVideo,Rc_elevator,Battery_Cell1,Battery_Cell2,Battery_Cell3,Dronetype,\
        AppVersion,Planename,FlyControllerSerialNumber,RemoteSerialNumber,BatterySerialNumber,pitchRaw,yawRaw,\
        gimbalPitchRaw,gimbalYawRaw,flyState,altitudeRaw,distanceRaw,velocityXRaw,velocityYRaw,velocityZRaw,\
        App_Tip,App_Warning,downlinkSignalQuality,uplinkSignalQuality,frontAvoidDist,isBrakingToAvoid";
    const ROWS: &str = "\
        0,0,1,0,9,0,2024-06-01 10:00:00.250,2024-06-01 15:30:00.251,9,0,0,1,0,0,0,0,0,0,40,OPTI,1,0,0,0,0,0,21,\
        Litchi_iOS_2.7.0,Bee,SN1,(null),SN2,20,-100,0,5300,6,3,0,0,0,-40,,,90,0,0,0\n\
        45,6,10,8,9,100,2024-06-01 10:00:00.350,2024-06-01 15:30:00.351,10,45,6,1,1,90,-5000,1000,8100,2981.5,40,NAVI,1,1,\
        660,4050,4050,0,21,,,,,,-20,100,-900,-5300,14,30,50,30,40,0,Hello,Too far,80,0,5.5,1\n\
        45,6,10,8,9,100,2024-06-01 10:00:00.350,2024-06-01 15:30:00.351,10,45,6,1,1,90,-5000,1000,8100,2981.5,40,NAVI,1,1,\
        660,4050,4050,0,21,,,,,,-20,100,-900,-5300,14,30,50,30,40,0,Hello,Too far,80,0,5.5,1\n\
        45,6,10,0,9,200,2024-06-01 10:00:00.450,2024-06-01 15:30:00.451,10,45,6,0,0,89,-1000,990,8000,2991.5,40,UNKNOWN,0,0,\
        -330,4000,4000,0,21,,,,,,0,0,0,0,33,0,60,0,0,10,,Too far,80,0,0,0\n\
        45,6,10,0,9,300,2024-06-01 10:00:00.550,2024-06-01 15:3";

    fn import() -> FlightLog {
        let text = format!("{HEADER}\n{ROWS}");
        let importer = LitchiImporter;
        importer
            .import(text.as_bytes(), &ImportContext::default())
            .unwrap()
    }

    #[test]
    fn the_raw_columns_are_in_the_units_and_the_signs_of_the_model() {
        let flight = import();
        // Without the row written twice, nor the last one, cut
        assert_eq!(flight.timeline.t, [0.0, 0.1, 0.2]);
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
        close(Channel::Latitude, [none, 45.0, 45.0]);
        close(Channel::HomeLongitude, [none, 6.0, 6.0]);
        close(Channel::DistanceToHome, [none, 5.0, 6.0]);
        close(Channel::HeightAboveTakeoff, [0.3, 3.0, 0.0]);
        close(Channel::HeightAboveGroundMeasured, [none, 2.4384, none]);
        // Not the speed of the file, which counts the climb
        close(Channel::HorizontalSpeed, [0.0, 5.0, 0.0]);
        close(Channel::VerticalSpeed, [4.0, 0.0, -1.0]);
        close(Channel::Attitude(Angle::Pitch), [-2.0, 2.0, 0.0]);
        close(Channel::Attitude(Angle::Yaw), [350.0, 10.0, 0.0]);
        close(Channel::Gimbal(Angle::Pitch), [0.0, -90.0, 0.0]);
        close(Channel::Gimbal(Angle::Yaw), [170.0, 190.0, 0.0]);
        close(Channel::Stick(Stick::Pitch), [0.0, 1.0, -0.5]);
        close(Channel::Signal(Link::Downlink), [90.0, 80.0, 80.0]);
        close(Channel::Obstacle(Direction::Front), [none, 5.5, none]);
        close(battery(BatteryChannel::ChargeLevel), [none, 90.0, 89.0]);
        close(battery(BatteryChannel::Voltage), [none, 8.1, 8.0]);
        close(battery(BatteryChannel::Current), [none, 5.0, 1.0]);
        close(battery(BatteryChannel::Temperature), [none, 25.0, 26.0]);
        for missing in [
            Channel::Signal(Link::Uplink),
            battery(BatteryChannel::CellVoltage(3)),
        ] {
            assert!(!flight.has(missing), "{missing:?}");
        }
    }

    #[test]
    fn the_aircraft_the_app_and_the_local_time_are_told() {
        let flight = import();
        let meta = &flight.meta;
        assert_eq!(meta.aircraft.name.as_deref(), Some("Bee"));
        assert_eq!(meta.aircraft.model.as_deref(), Some("Spark"));
        assert_eq!(meta.aircraft.serial.as_deref(), Some("SN1"));
        assert_eq!(meta.remote, None);
        let app = meta.app.as_ref().unwrap();
        assert_eq!(app.platform.as_deref(), Some("iOS"));
        assert_eq!(app.version.as_deref(), Some("2.7.0"));
        let battery = &meta.batteries[0];
        assert_eq!(
            (battery.cell_count, battery.cycle_count),
            (Some(2), Some(40))
        );
        assert_eq!(meta.utc_offset, Some(19_800));
        assert_eq!(
            flight.summary.start.unwrap().to_rfc3339(),
            "2024-06-01T10:00:00.250+00:00"
        );
    }

    #[test]
    fn the_states_and_the_events_are_told() {
        let flight = import();
        let modes = &flight.states(Channel::FlightMode).unwrap().values;
        let modes: Vec<_> = modes.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(modes, ["OPTI", "Waypoints", "Landing"]);
        let on = |channel, t| flight.state_at(channel, t).unwrap().category == StateCategory::On;
        assert!(!on(Channel::OnGround, 0.1) && on(Channel::OnGround, 0.2));
        assert!(on(Channel::MotorsOn, 0.1) && !on(Channel::MotorsOn, 0.2));
        assert!(on(Channel::Flag(Flag::ObstacleBraking), 0.1));
        assert_eq!(flight.recordings().len(), 1);
        let events = flight
            .events
            .iter()
            .filter(|e| e.origin == EventOrigin::Recorded);
        let events: Vec<_> = events
            .map(|e| (e.t, e.kind, e.severity, e.message.as_deref()))
            .collect();
        assert_eq!(
            events,
            [
                (0.1, EventKind::Photo, Severity::Info, None),
                (0.1, EventKind::Message, Severity::Info, Some("Hello")),
                (0.1, EventKind::Message, Severity::Warning, Some("Too far")),
            ]
        );
    }

    #[test]
    fn a_file_without_the_raw_columns_nor_the_times_is_read_from_the_others() {
        let text = "datetime(utc),latitude,longitude,altitude(feet),speed(mph),velocityX(mps),velocityY(mps),\
            velocityZ(mps),pitch(deg),yaw(deg),voltage(v),currentCurrent,batteryTemperature,Battery_Cell1,flightmode,Planename\n\
            2024-06-01 10:00:00,45,6,10,9,3,4,-1,-5,-90,8.1,-5000,25.5,4.05,F-WP,Bee\n\
            ,45,6,10,9,3,4,-1,-5,-90,8.1,-5000,25.5,4.05,F-WP,\n\
            2024-06-01 10:00:01,45,6,10,9,3,4,-1,-5,-90,8.1,-5000,25.5,4.05,F-WP,\n";
        let importer = crate::importer_for("flight.csv.txt", text.as_bytes()).unwrap();
        assert_eq!(importer.format(), "Litchi CSV");
        let flight = importer
            .import(text.as_bytes(), &ImportContext::default())
            .unwrap();
        // Without the row that has no time
        assert_eq!(flight.timeline.t, [0.0, 1.0]);
        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        for (channel, expected) in [
            (Channel::HeightAboveTakeoff, 3.048),
            (Channel::HorizontalSpeed, 5.0),
            (Channel::VerticalSpeed, 1.0),
            (Channel::Attitude(Angle::Pitch), -5.0),
            (Channel::Attitude(Angle::Yaw), 270.0),
            (battery(BatteryChannel::Voltage), 8.1),
            (battery(BatteryChannel::CellVoltage(1)), 4.05),
            (battery(BatteryChannel::Current), 5.0),
            (battery(BatteryChannel::Temperature), 25.5),
        ] {
            let value = flight.value_at(channel, 0.0).unwrap();
            assert!((value - expected).abs() < 1e-4, "{channel:?} {value}");
        }
        let mode = flight.state_at(Channel::FlightMode, 0.0).unwrap();
        assert_eq!(mode.label, "Waypoints");
    }

    #[test]
    fn its_flights_are_told_from_its_missions_and_from_the_other_formats() {
        let format = |head: &str| {
            let importer = crate::importer_for("flight.csv", head.as_bytes());
            importer.map(|importer| importer.format())
        };
        assert_eq!(format(HEADER), Some("Litchi CSV"));
        let airdata = "time(millisecond),datetime(utc),latitude,longitude";
        assert_eq!(format(airdata), Some("Airdata CSV"));
        assert_eq!(format("latitude,longitude,altitude(ft),heading(deg)"), None);
    }
}
