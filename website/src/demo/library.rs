//! Serves a library to take the site's pictures of the app from (`npm run app`, scripts/app.mjs): real
//! flights of the examples and of the tests' logs, given the names, the aircraft and the recent dates
//! of someone who flies a lot, then older ones, the same flown elsewhere. Made up, not recorded.
//!
//! `demo-library <new folder> <address> <folder of the web app> [club]`, from the root of the
//! repository. It writes the cookie of the one who is signed in, once it answers. With `club`, the
//! library is the one of a club, whose members each added a part of the flights.

use std::error::Error;
use std::path::Path;

use dronerefly_flight_log::{log_id, open, Flight, OpenOptions, TimeZones};
use dronerefly_library::{EquipmentKind, Library, NewFlight, Readers, Zones};
use dronerefly_library_local::{LocalLibrary, Opening};
use dronerefly_model::{BatteryId, BatteryInfo, Channel, StreamData, Values};
use dronerefly_server::accounts::{Guest, NewAccount, Role};
use dronerefly_server::{secret, Server, Settings};
use jiff::civil::DateTime;
use jiff::tz::Offset;

const RED: &str = "#e5484d";
const ORANGE: &str = "#f5a524";
const GREEN: &str = "#30a46c";
const BLUE: &str = "#3e63dd";
const PURPLE: &str = "#8e4ec6";

const ROCKIES: &str = "apps/app/assets/examples/rockies.refly";
const FOOTHILLS: &str = "apps/app/assets/examples/foothills.refly";
const PLAINS: &str = "apps/app/assets/examples/plains.refly";
const CAME_HOME: &str = "apps/app/assets/examples/came-home.refly";
const NO_BRAKES: &str = "apps/app/assets/examples/no-brakes.refly";
const LONG: &str = "apps/app/assets/examples/good-battery.refly";
const TIP_OVER: &str = "apps/app/assets/examples/tip-over.refly";
const CIRCLES: &str = "tests/fixtures/v8_mavicpro.txt";
const OUT_AND_BACK: &str = "tests/fixtures/v8_mavicpro_2017.txt";
const LOW: &str = "tests/fixtures/v11_mavic2enterprise.txt";
const LOGS: [&str; 10] = [
    ROCKIES,
    FOOTHILLS,
    PLAINS,
    CAME_HOME,
    NO_BRAKES,
    LONG,
    TIP_OVER,
    CIRCLES,
    OUT_AND_BACK,
    LOW,
];

/// The model of each aircraft, its serial number, its name and how many batteries it has
const FLEET: [(&str, &str, &str, u32); 5] = [
    ("Mavic 3 Pro", "DEMO-M3P", "Mavic 3 Pro", 3),
    ("Mini 4 Pro", "DEMO-M4P", "Travel Mini", 2),
    ("Air 3S", "DEMO-A3S", "Air 3S", 2),
    ("Avata 2", "DEMO-AV2", "Avata", 3),
    ("Matrice 350 RTK", "DEMO-M350", "Survey Matrice", 2),
];

/// A flight by its log, its place in the fleet, when it started in its local time, and what its
/// pilot says of it
struct Told {
    log: &'static str,
    aircraft: usize,
    start: &'static str,
    name: &'static str,
    color: Option<&'static str>,
    tags: &'static [&'static str],
    notes: Option<&'static str>,
}

const fn told(
    log: &'static str,
    aircraft: usize,
    start: &'static str,
    name: &'static str,
    color: Option<&'static str>,
    tags: &'static [&'static str],
) -> Told {
    Told {
        log,
        aircraft,
        start,
        name,
        color,
        tags,
        notes: None,
    }
}

/// The last ones, where they were flown
const RECENT: [Told; 13] = [
    told(FOOTHILLS, 2, "2026-12-30T16:27:41", "Foothills at sunset", Some(ORANGE), &["sunset", "video"]),
    Told {
        notes: Some("Wind picked up on the way out. Good light on the ridge, go back in the spring for the same loop."),
        ..told(ROCKIES, 0, "2026-12-28T13:39:43", "Ridge loop", Some(BLUE), &["mountains", "video", "windy"])
    },
    told(PLAINS, 4, "2026-12-22T12:54:14", "Reservoir survey", Some(GREEN), &["survey", "client"]),
    told(CIRCLES, 1, "2026-12-20T10:12:38", "Orbit practice", None, &["practice"]),
    told(NO_BRAKES, 3, "2026-12-13T15:16:58", "Fast laps", Some(RED), &["FPV", "practice"]),
    told(CAME_HOME, 0, "2026-12-09T14:57:20", "Low battery return", Some(PURPLE), &["to review"]),
    told(OUT_AND_BACK, 2, "2026-12-05T12:21:48", "Creek, out and back", None, &["video"]),
    told(LONG, 0, "2026-11-29T11:20:32", "Battery B endurance", Some(PURPLE), &["battery test"]),
    told(LOW, 4, "2026-11-20T15:01:21", "Solar farm, block C", Some(GREEN), &["survey", "client"]),
    told(TIP_OVER, 1, "2026-11-14T10:32:33", "Windy landing", Some(RED), &["windy", "to review"]),
    told(PLAINS, 2, "2026-11-08T12:04:10", "Harvest from above", Some(ORANGE), &["video"]),
    told(CIRCLES, 3, "2026-11-03T16:40:02", "Gates, second try", None, &["FPV"]),
    told(ROCKIES, 0, "2026-11-01T09:18:30", "First snow", Some(BLUE), &["mountains", "video"]),
];

/// What the older ones are called, with their color and their tags
type Kind = (&'static str, Option<&'static str>, &'static [&'static str]);
const OLDER: [Kind; 12] = [
    ("Lake at dawn", Some(ORANGE), &["sunset", "video"]),
    ("Quarry survey", Some(GREEN), &["survey", "client"]),
    ("Canyon run", Some(BLUE), &["mountains"]),
    ("Figure eights", None, &["practice"]),
    ("Roof inspection", Some(GREEN), &["client"]),
    ("Forest trail", None, &["FPV"]),
    ("Above the clouds", Some(BLUE), &["mountains", "video"]),
    ("Battery A check", Some(PURPLE), &["battery test"]),
    ("Tower inspection", Some(GREEN), &["survey", "client"]),
    ("Old bridge", None, &["video"]),
    ("Gusts on the ridge", Some(RED), &["windy"]),
    ("Evening flight", None, &[]),
];
const OLDER_FLIGHTS: usize = 128;

/// Where the older ones were flown, as latitudes and longitudes
const PLACES: [[f64; 2]; 9] = [
    [40.02, -105.34],
    [39.74, -105.24],
    [40.38, -105.52],
    [39.58, -105.64],
    [40.58, -105.12],
    [39.19, -106.82],
    [38.87, -104.90],
    [39.64, -106.37],
    [40.16, -105.10],
];

/// The same numbers each time, from 0 to 1
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as f64 / (1u64 << 31) as f64
    }

    fn under(&mut self, count: usize) -> usize {
        ((self.roll() * count as f64) as usize).min(count - 1)
    }
}

const LEFT_BEHIND: [Channel; 5] = [
    Channel::HomeLatitude,
    Channel::HomeLongitude,
    Channel::DistanceToHome,
    Channel::PilotLatitude,
    Channel::PilotLongitude,
];

/// Turns the path around its first point, sizes it and moves it there
fn moved(flight: &Flight, to: [f64; 2], turn: f64, size: f64) -> Flight {
    let mut data = flight.data();
    for stream in &mut data.streams {
        let StreamData::Sampled { series, .. } = &mut stream.data else {
            continue;
        };
        let (Some(lat), Some(lon)) = (
            series.get(&Channel::Latitude),
            series.get(&Channel::Longitude),
        ) else {
            continue;
        };
        let (Values::F64(lat), Values::F64(lon)) = (lat, lon) else {
            continue;
        };
        let Some(first) = lat
            .iter()
            .zip(lon)
            .position(|(lat, lon)| lat.is_finite() && lon.is_finite())
        else {
            continue;
        };
        let (from, wide) = ([lat[first], lon[first]], lat[first].to_radians().cos());
        let (sin, cos) = turn.sin_cos();
        let points = lat.iter().zip(lon).map(|(lat, lon)| {
            let (north, east) = ((lat - from[0]) * size, (lon - from[1]) * wide * size);
            [
                to[0] + north * cos - east * sin,
                to[1] + (north * sin + east * cos) / to[0].to_radians().cos(),
            ]
        });
        let (lat, lon): (Vec<f64>, Vec<f64>) = points.map(|[lat, lon]| (lat, lon)).unzip();
        // Home stayed where it was: the distance is then told from the takeoff
        series.retain(|channel, _| !LEFT_BEHIND.contains(channel));
        series.insert(Channel::Latitude, Values::F64(lat));
        series.insert(Channel::Longitude, Values::F64(lon));
    }
    Flight::new(data)
}

/// The flight as its aircraft would have recorded it that day, in a file
fn dressed(
    mut flight: Flight,
    aircraft: usize,
    start: DateTime,
    battery: u32,
    cycles: u32,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let (model, serial, _, _) = FLEET[aircraft];
    // Summer time in Colorado, near enough
    let hours = if (4..=10).contains(&start.month()) {
        -6
    } else {
        -7
    };
    flight.start = Some(Offset::constant(hours).to_timestamp(start)?);
    let meta = &mut flight.meta;
    meta.utc_offset = Some(i32::from(hours) * 3600);
    meta.source.sha256 = Some(log_id(format!("{serial} {start}").as_bytes()));
    meta.aircraft.name = None;
    meta.aircraft.model = Some(model.into());
    meta.aircraft.serial = Some(serial.into());
    meta.address = None;
    let known = meta.batteries.first().cloned();
    meta.batteries = vec![BatteryInfo {
        id: BatteryId::Total,
        serial: Some(format!("{serial}-{battery}")),
        cycle_count: Some(cycles),
        cell_count: known.as_ref().and_then(|known| known.cell_count),
        full_capacity: known.as_ref().and_then(|known| known.full_capacity),
        health: None,
        firmware: None,
    }];
    Ok(dronerefly_format::write(&flight)?)
}

/// The members of the club, after the one who is signed in, and who is invited. Made up.
const OWNER: &str = "Nora Lind";
const MEMBERS: [(&str, Role); 5] = [
    ("Sam Rivera", Role::Editor),
    ("Ines Costa", Role::Contributor),
    ("Jonas Berg", Role::Contributor),
    ("Mei Tanaka", Role::Contributor),
    ("Theo Blanc", Role::Reader),
];
const INVITED: [(&str, Role); 2] = [
    ("Alba Ferrer", Role::Contributor),
    ("omar@hilltop.example", Role::Reader),
];

/// Adds the flights to the library, in turn by each of those it is seen by
async fn fill(seen_by: &[impl Library]) -> Result<(), Box<dyn Error>> {
    let library = &seen_by[0];
    let turn = std::cell::Cell::new(0);
    let zones = TimeZones::bundled();
    let read = |log: &str| -> Result<Flight, Box<dyn Error>> {
        let options = OpenOptions {
            name: Path::new(log)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
            time_zones: Some(zones),
            ..OpenOptions::default()
        };
        Ok(open(std::fs::read(log)?, options)?)
    };
    let add = |name: &str,
               start: DateTime,
               bytes,
               color: Option<&str>,
               tags: &[&str],
               notes: Option<&str>| {
        turn.set(turn.get() + 1);
        seen_by[(turn.get() * 7 / 3) % seen_by.len()].add(NewFlight {
            name: Some(name.into()),
            notes: notes.map(Into::into),
            color: color.map(Into::into),
            tags: tags.iter().map(|tag| (*tag).into()).collect(),
            ..NewFlight::new(
                format!("{}.refly", start.strftime("%Y-%m-%d_%H-%M-%S")),
                bytes,
            )
        })
    };
    for (index, one) in RECENT.iter().enumerate() {
        let start: DateTime = one.start.parse()?;
        let battery = index as u32 % FLEET[one.aircraft].3;
        let bytes = dressed(
            read(one.log)?,
            one.aircraft,
            start,
            battery,
            60 - index as u32,
        )?;
        add(one.name, start, bytes, one.color, one.tags, one.notes).await?;
    }
    let logs: Vec<Flight> = LOGS.iter().map(|log| read(log)).collect::<Result<_, _>>()?;
    let (mut dice, mut day) = (Dice(7), "2026-10-29T00:00:00".parse::<DateTime>()?);
    for index in 0..OLDER_FLIGHTS {
        // More in summer than in winter, a few on the same day
        let idle = if (4..=10).contains(&day.month()) {
            6.0
        } else {
            13.0
        };
        day = day.checked_sub(jiff::Span::new().days((dice.roll() * idle) as i64))?;
        let minutes = 8 * 60 + dice.under(11 * 60) as i64;
        let start = day.checked_add(
            jiff::Span::new()
                .minutes(minutes)
                .seconds(dice.under(60) as i64),
        )?;
        let (name, color, tags) = OLDER[dice.under(OLDER.len())];
        let aircraft = match tags {
            [first, ..] if *first == "FPV" => 3,
            [first, ..] if *first == "survey" => 4,
            _ => dice.under(3),
        };
        let place = PLACES[dice.under(PLACES.len())];
        let near = [
            place[0] + dice.roll() * 0.08 - 0.04,
            place[1] + dice.roll() * 0.08 - 0.04,
        ];
        let flight = moved(
            &logs[dice.under(logs.len())],
            near,
            dice.roll() * std::f64::consts::TAU,
            0.7 + dice.roll() * 0.6,
        );
        let battery = dice.under(FLEET[aircraft].3 as usize) as u32;
        let cycles = 46u32.saturating_sub(index as u32 / 3);
        add(
            name,
            start,
            dressed(flight, aircraft, start, battery, cycles)?,
            color,
            tags,
            None,
        )
        .await?;
    }
    for (_, serial, name, batteries) in FLEET {
        library
            .name_equipment(EquipmentKind::Aircraft, serial, Some(name))
            .await?;
        for battery in 0..batteries {
            let letter = char::from(b'A' + battery as u8);
            let (serial, name) = (format!("{serial}-{battery}"), format!("{name}, {letter}"));
            library
                .name_equipment(EquipmentKind::Battery, &serial, Some(&name))
                .await?;
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (folder, address, app, club) = match arguments.as_slice() {
        [folder, address, app] => (folder, address, app, false),
        [folder, address, app, club] if club == "club" => (folder, address, app, true),
        _ => {
            return Err("demo-library <new folder> <address> <folder of the web app> [club]".into())
        }
    };
    let folder = Path::new(folder);
    let opening = || Opening {
        computer: "demo".into(),
        take: false,
        readers: Readers {
            time_zones: Zones::Here(TimeZones::bundled()),
            ..Readers::default()
        },
    };
    let settings = Settings {
        name: Some(if club { "Hilltop Flyers" } else { "DroneRefly" }.into()),
        app: Some(app.into()),
        ..Settings::default()
    };
    let server = Server::open(folder, opening(), settings.clone())?;
    let id = server.create_library(if club { "Club flights" } else { "My flights" })?;
    let password = secret::hash_password("only for the pictures").ok_or("no password")?;
    let new = NewAccount {
        name: if club { OWNER } else { "demo" },
        password: &password,
    };
    let account = server.accounts.set_up(&new, std::slice::from_ref(&id))?;
    let token = server.accounts.sign_in(&account.id, "demo")?;
    let mut actors = vec![account.with(Role::Owner)];
    if club {
        for (name, role) in MEMBERS {
            let link = server.accounts.invite(&account.id, &id, role, name)?;
            let new = NewAccount {
                name,
                password: &password,
            };
            let member = server.accounts.accept(&link, Guest::New(&new))?;
            server.accounts.sign_in(&member.id, "demo")?;
            if role != Role::Reader {
                actors.push(member.with(role));
            }
        }
        for (guest, role) in INVITED {
            server.accounts.invite(&account.id, &id, role, guest)?;
        }
    }
    // Filled by itself, as its server has no other way in than its calls
    server.stop();
    drop(server);
    let library = LocalLibrary::open(
        &folder.join(if club {
            "libraries/club-flights"
        } else {
            "libraries/my-flights"
        }),
        &opening(),
    )?;
    let seen_by: Vec<_> = actors
        .into_iter()
        .map(|actor| library.library().acting_as(actor))
        .collect();
    fill(&seen_by).await?;
    drop(seen_by);
    drop(library);

    let server = Server::open(folder, opening(), settings)?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    println!("dronerefly_session={token}");
    axum::serve(listener, server.router()).await?;
    Ok(())
}
