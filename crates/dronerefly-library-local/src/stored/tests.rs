use std::sync::atomic::{AtomicBool, Ordering};

use dronerefly_flight_log::{ExportFlight, Format, KeychainError, Keychains, KeychainsRequest};
use dronerefly_import::KeychainProvider;
use pollster::block_on;

use super::*;
use crate::{FileInfo, MemoryFolder};
use dronerefly_library::series::{fixture, keychains, log, other_log};
use dronerefly_library::{FlightRow, Sort};

fn library() -> StoredLibrary {
    stored(MemoryFolder::default(), Readers::default())
}

fn stored(folder: impl Folder + 'static, readers: Readers) -> StoredLibrary {
    let db = Connection::open_in_memory().unwrap();
    StoredLibrary::create(db, folder, "My flights", readers).unwrap()
}

dronerefly_library::library_series!(((), library()));

fn add(library: &StoredLibrary, flight: NewFlight) -> FlightRow {
    block_on(library.add(flight)).unwrap().row().clone()
}

fn paths(folder: &MemoryFolder) -> Vec<String> {
    let files = block_on(folder.list("")).unwrap();
    files.into_iter().map(|file| file.path).collect()
}

fn shown(library: &StoredLibrary) -> Vec<String> {
    let page = block_on(library.flights(&Query::default(), &Page::default())).unwrap();
    page.flights.into_iter().map(|flight| flight.id).collect()
}

fn name(name: &str) -> Edit {
    let mut edit = Edit::default();
    edit.set.name = Some(name.into());
    edit
}

#[test]
fn a_database_is_opened_again_unless_it_is_newer_or_no_library() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.db");
    let logs = MemoryFolder::default();
    let connect = || Connection::open(&path).unwrap();
    let open = |db| StoredLibrary::open(db, logs.clone(), Readers::default());

    assert!(matches!(open(connect()), Err(LibraryError::Damaged(_))));
    let readers = Readers::default();
    let library = StoredLibrary::create(connect(), logs.clone(), "Été", readers).unwrap();
    let flight = add(&library, log("v11_spark.txt"));
    let info = block_on(library.info()).unwrap();
    assert_eq!(info.name, "Été");
    library.rename(" Hiver ").unwrap();
    assert!(library.rename(" ").is_err());
    let renamed = block_on(library.info()).unwrap();
    assert_eq!(renamed.name, "Hiver");
    assert!(renamed.revision > info.revision);
    let info = renamed;
    drop(library);

    let library = open(connect()).unwrap();
    assert_eq!(block_on(library.info()).unwrap(), info);
    assert_eq!(shown(&library), [flight.id]);
    drop(library);

    connect().pragma_update(None, "user_version", 2).unwrap();
    assert!(matches!(open(connect()), Err(LibraryError::Newer)));
    std::fs::write(&path, "This is not a database. ".repeat(100)).unwrap();
    assert!(matches!(open(connect()), Err(LibraryError::Damaged(_))));
}

#[test]
fn logs_are_kept_under_their_name_in_the_year_of_the_flight() {
    let folder = MemoryFolder::default();
    let library = stored(folder.clone(), Readers::default());
    let named = |name: &str, log: &str| NewFlight::new(name, fixture(log));
    let mavic = add(&library, named("../flight.txt", "v8_mavicpro.txt"));
    let phantom = add(&library, named("flight.txt", "v8_phantom3.txt"));
    let second = format!("logs/2018/flight-{}.txt", &phantom.id[..8]);
    assert_eq!(paths(&folder), [second.as_str(), "logs/2018/flight.txt"]);

    // Emptying the trash erases the logs of its flights only
    let id = [mavic.id];
    block_on(library.delete(&id)).unwrap();
    assert_eq!(paths(&folder).len(), 2);
    block_on(library.purge(&id)).unwrap();
    assert_eq!(paths(&folder), [second]);
}

#[test]
fn logs_of_one_name_added_at_once_are_all_kept() {
    let folder = MemoryFolder::default();
    let library = stored(folder.clone(), Readers::default());
    let logs = [
        "v8_mavicpro.txt",
        "v8_phantom3.txt",
        "v8_mavic2enterprise.txt",
    ];
    std::thread::scope(|scope| {
        for log in logs.iter().chain(&logs) {
            let library = library.clone();
            scope.spawn(move || add(&library, NewFlight::new("a.txt", fixture(log))));
        }
    });
    assert_eq!(shown(&library).len(), 3);
    assert_eq!(paths(&folder).len(), 3);
    for id in shown(&library) {
        let file = block_on(library.content(&id, Form::Log)).unwrap();
        assert_eq!(dronerefly_flight_log::sha256(&file.bytes), id);
    }
}

#[test]
fn a_log_left_by_an_add_that_stopped_is_taken_again() {
    let folder = MemoryFolder::default();
    let left = "logs/2019/v11_spark.txt";
    block_on(folder.write(left, &fixture("v11_spark.txt"))).unwrap();
    let library = stored(folder.clone(), Readers::default());
    add(&library, log("v11_spark.txt"));
    assert_eq!(paths(&folder), [left]);
}

#[test]
fn a_log_missing_or_damaged_comes_back_with_its_import() {
    let folder = MemoryFolder::default();
    let library = stored(folder.clone(), Readers::default());
    let id = add(&library, log("v11_spark.txt")).id;
    block_on(library.edit(std::slice::from_ref(&id), &name("Kept"))).unwrap();
    let path = "logs/2019/v11_spark.txt";
    let content = || block_on(library.content(&id, Form::Log));

    block_on(folder.remove(path)).unwrap();
    let missing = content().unwrap_err();
    assert_eq!(missing, LibraryError::NotFound(path.into()));
    assert_eq!(
        add(&library, log("v11_spark.txt")).name.as_deref(),
        Some("Kept")
    );
    assert_eq!(content().unwrap().bytes, fixture("v11_spark.txt"));

    block_on(folder.write(path, b"broken")).unwrap();
    add(&library, log("v11_spark.txt"));
    assert_eq!(content().unwrap().bytes, fixture("v11_spark.txt"));
}

/// A key that is set later
#[derive(Default)]
struct LateKey(AtomicBool);

impl KeychainProvider for LateKey {
    fn fetch<'a>(
        &'a self,
        _: &'a [KeychainsRequest],
    ) -> BoxFuture<'a, Result<Keychains, KeychainError>> {
        let set = self.0.load(Ordering::Relaxed);
        Box::pin(async move { set.then(keychains).ok_or(KeychainError::NoKey) })
    }
}

#[test]
fn a_waiting_log_is_read_once_there_is_a_key_and_needs_it_no_more() {
    let key = Arc::new(LateKey::default());
    let readers = Readers {
        keychains: key.clone(),
        ..Readers::default()
    };
    let library = stored(MemoryFolder::default(), readers);
    add(&library, log("v11_spark.txt"));
    let id = add(&library, log("v14_mini4pro.txt")).id;
    assert_eq!(library.to_read_again().unwrap(), [id.as_str()]);
    let state = || block_on(library.read_again(&id)).unwrap().state;
    assert_eq!(state(), FlightState::Waiting);
    assert!(library.keychains(&id).unwrap().is_none());

    key.0.store(true, Ordering::Relaxed);
    assert_eq!(state(), FlightState::Ready);
    assert!(library.keychains(&id).unwrap().is_some());
    assert!(library.to_read_again().unwrap().is_empty());
    key.0.store(false, Ordering::Relaxed);
    assert_eq!(state(), FlightState::Ready);
}

#[test]
fn a_flight_is_read_from_its_flight_file_when_its_log_cant_be() {
    let options = dronerefly_flight_log::OpenOptions {
        keychains: Some(keychains()),
        ..Default::default()
    };
    let flight = dronerefly_flight_log::open(fixture("v14_mini4pro.txt"), options).unwrap();
    let file = flight.export(Format::Refly).unwrap();

    let library = library();
    let waiting = add(&library, log("v14_mini4pro.txt"));
    assert_eq!(waiting.state, FlightState::Waiting);
    let ready = add(&library, NewFlight::new("a.refly", file));
    assert_eq!(ready.id, waiting.id);
    assert_eq!((ready.state, ready.files.len()), (FlightState::Ready, 2));
    // Again too, though its log comes first and still waits
    assert_eq!(block_on(library.read_again(&ready.id)).unwrap(), ready);
}

#[test]
fn two_logs_of_one_flight_are_shown_once_and_nothing_written_is_hidden() {
    let library = library();
    let first = add(&library, log("v11_spark.txt"));
    let second = add(&library, other_log("v11_spark.txt"));
    assert_ne!(first.id, second.id);
    let (first, second) = ([first.id], [second.id]);

    assert_eq!(shown(&library), first);
    assert_eq!(block_on(library.info()).unwrap().count, Some(1));
    // The other takes its place once it is deleted, and leaves it when it is back
    block_on(library.delete(&first)).unwrap();
    assert_eq!(shown(&library), second);
    block_on(library.restore(&first)).unwrap();
    assert_eq!(shown(&library), first);
    // What the user wrote is always shown
    block_on(library.edit(&second, &name("Mine"))).unwrap();
    assert_eq!(shown(&library), second);
    block_on(library.edit(&first, &name("Mine too"))).unwrap();
    assert_eq!(shown(&library).len(), 2);
    block_on(library.edit(&second, &name(""))).unwrap();
    assert_eq!(shown(&library), first);
    // Erased, it leaves the other as any flight
    block_on(library.delete(&first)).unwrap();
    block_on(library.purge(&first)).unwrap();
    assert_eq!(shown(&library), second);
}

#[test]
fn each_user_does_what_they_can() {
    let library = library();
    let actor = |id: &str, can| {
        library.acting_as(Actor {
            id: Some(id.into()),
            name: Some(id.to_uppercase()),
            can,
        })
    };
    let own = Rights {
        add: true,
        edit_own: true,
        delete_own: true,
        ..Rights::default()
    };
    let editor = Rights {
        add: true,
        edit: true,
        delete: true,
        ..Rights::default()
    };
    let (anna, ben) = (actor("anna", own), actor("ben", own));
    let editor = actor("eve", editor);
    let reader = actor("rob", Rights::default());

    let flight = add(&anna, log("v11_spark.txt"));
    assert_eq!(flight.added_by.as_deref(), Some("ANNA"));
    let id = [flight.id.clone()];
    let row = |library: &StoredLibrary| block_on(library.detail(&id[0])).unwrap().row;
    assert!(row(&anna).own);
    assert!(!row(&ben).own && !row(&reader).own && !row(&library).own);
    assert_eq!(block_on(reader.info()).unwrap().can, Rights::default());

    let refused = Err(LibraryError::Forbidden);
    for other in [&ben, &reader] {
        assert_eq!(block_on(other.edit(&id, &name("No"))), refused);
        assert_eq!(block_on(other.delete(&id)), refused);
        assert_eq!(block_on(other.restore(&id)), refused);
        assert_eq!(block_on(other.purge(&id)), refused);
        let name = other.name_equipment(EquipmentKind::Aircraft, "1", Some("No"));
        assert_eq!(block_on(name), refused);
    }
    let added = block_on(reader.add(log("v4.txt")));
    assert_eq!(added, Err(LibraryError::Forbidden));
    assert_eq!(row(&library).name, None);

    // One of someone else, and nothing is changed
    let both = [add(&ben, log("v4.txt")).id, id[0].clone()];
    assert_eq!(block_on(ben.edit(&both, &name("No"))), refused);
    assert_eq!(block_on(ben.detail(&both[0])).unwrap().row.name, None);

    block_on(anna.edit(&id, &name("Mine"))).unwrap();
    block_on(editor.edit(&both, &name("Ours"))).unwrap();
    block_on(anna.delete(&id)).unwrap();
    assert_eq!(block_on(anna.purge(&id)), refused);
    block_on(library.purge(&id)).unwrap();
}

/// A folder whose disk is full, or that was taken away
struct Broken(LibraryError);

impl Folder for Broken {
    fn list<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<Vec<FileInfo>>> {
        Box::pin(async { Err(self.0.clone()) })
    }

    fn read<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<Vec<u8>>> {
        Box::pin(async { Err(LibraryError::NotFound(path.into())) })
    }

    fn write<'a>(&'a self, _: &'a str, _: &'a [u8]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Err(self.0.clone()) })
    }

    fn remove<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Err(self.0.clone()) })
    }
}

#[test]
fn a_flight_whose_log_isnt_written_isnt_added() {
    let library = stored(Broken(LibraryError::Full), Readers::default());
    let added = block_on(library.add(log("v11_spark.txt")));
    assert_eq!(added, Err(LibraryError::Full));
    assert!(shown(&library).is_empty());
    assert_eq!(block_on(library.info()).unwrap().revision, Some(0));
}

#[test]
fn a_check_tells_what_is_missing_damaged_or_of_no_flight() {
    let folder = MemoryFolder::default();
    let library = stored(folder.clone(), Readers::default());
    let spark = add(&library, log("v11_spark.txt")).id;
    let mavic = add(&library, log("v8_mavicpro.txt")).id;
    add(&library, log("v4.txt"));
    let check = || block_on(library.check(&|_, _| true)).unwrap();
    let whole = Check {
        files: 3,
        ..Check::default()
    };
    assert_eq!(check(), whole);

    let at = |flight: &str, path: &str| FlightPath {
        flight: flight.into(),
        path: path.into(),
    };
    let missing = at(&spark, "logs/2019/v11_spark.txt");
    let damaged = at(&mavic, "logs/2018/v8_mavicpro.txt");
    block_on(folder.remove(&missing.path)).unwrap();
    block_on(folder.write(&damaged.path, b"broken")).unwrap();
    // Not where an import would put them
    let alone = "logs/1999/odd.txt";
    block_on(folder.write(alone, &fixture("v8_phantom3.txt"))).unwrap();
    block_on(folder.write("logs/note.md", b"hello")).unwrap();
    let found = check();
    assert_eq!(found.missing, [missing]);
    assert_eq!(found.damaged, [damaged]);
    assert_eq!(found.unknown, [alone, "logs/note.md"]);
    assert_eq!(shown(&library).len(), 3);

    let adopted = block_on(library.adopt_all(&found.unknown, &|_, _| true)).unwrap();
    assert!(matches!(adopted[0].1, Ok(Added::New(_))));
    assert_eq!(adopted[1].1, Err(LibraryError::UnknownFormat));
    assert_eq!(check().unknown, ["logs/note.md"]);
    assert_eq!(
        paths(&folder)
            .iter()
            .filter(|path| path.contains("odd"))
            .count(),
        1
    );

    let stopped = block_on(library.check(&|done, _| done < 1));
    assert_eq!(stopped, Err(LibraryError::Stopped));
}

#[test]
fn a_change_waits_for_its_backup() {
    let library = library();
    library.before_changes(|_| Err(LibraryError::Full));
    let added = block_on(library.add(log("v4.txt")));
    assert_eq!(added, Err(LibraryError::Full));
    assert!(shown(&library).is_empty());
}

/// How long the questions of the app take:
/// `cargo test -p dronerefly-library-local --release -- --ignored --nocapture ten_thousand`
#[test]
#[ignore = "a measure, in release"]
fn ten_thousand_flights() {
    let library = library();
    for name in [
        "v8_mavicpro.txt",
        "v11_spark.txt",
        "v8.txt",
        "v8_phantom3.txt",
    ] {
        add(&library, log(name));
    }
    // Copies of the four, at other times
    library
        .change(|tx| {
            tx.execute_batch(
                "CREATE TEMP TABLE n AS WITH RECURSIVE n(i) AS
                     (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2499) SELECT i FROM n;
                 INSERT INTO flights (key, id, added_at, name)
                     SELECT f.key + 4 * i, f.id || i, f.added_at + i, 'Flight ' || i FROM flights f, n;
                 INSERT INTO readings SELECT r.flight + 4 * i, importer, state, error,
                     start + 3600000 * i, utc_offset, duration, air_time, distance, max_distance,
                     max_height, max_speed, photos, videos, warnings, latitude, longitude, place,
                     model, serial, 'flight ' || i || char(10) || text, NULL FROM readings r, n;
                 INSERT INTO tracks SELECT flight + 4 * i, points FROM tracks, n;
                 INSERT INTO batteries SELECT flight + 4 * i, slot, serial, cycles FROM batteries, n;
                 INSERT INTO tags SELECT key, 'tag ' || (key % 50) FROM flights;",
            )
            .map_err(sql)
        })
        .unwrap();
    let ask = |what: &str, query: Query, sort| {
        let page = Page {
            sort,
            ..Page::default()
        };
        let started = std::time::Instant::now();
        let answer = block_on(library.flights(&query, &page)).unwrap();
        println!(
            "{what}: {:?} flights, {:?}",
            answer.total.unwrap(),
            started.elapsed()
        );
    };
    let text = |text: &str| Query {
        text: text.into(),
        ..Query::default()
    };
    ask("all", Query::default(), Sort::Start);
    ask("all, again", Query::default(), Sort::Start);
    ask("by name", Query::default(), Sort::Name);
    ask("two words", text("mavic 24"), Sort::Start);
    ask("a word nowhere", text("nowhere"), Sort::Start);
    let tags = vec!["tag 7".into()];
    ask(
        "a tag",
        Query {
            tags,
            ..Query::default()
        },
        Sort::Start,
    );
    for (what, query) in [("all", Query::default()), ("two words", text("mavic 24"))] {
        let started = std::time::Instant::now();
        let stats = block_on(library.stats(&query)).unwrap();
        let (flights, spent) = (stats.total.flights, started.elapsed());
        println!("totals, {what}: {flights} flights, {spent:?}");
    }
    // Over France, as those of someone who flies a lot
    library
        .change(|tx| {
            let spread = "UPDATE readings SET latitude = 43 + abs(random() % 700000) / 1e5,
                 longitude = -1 + abs(random() % 800000) / 1e5";
            tx.execute(spread, []).map_err(sql)
        })
        .unwrap();
    let near = dronerefly_library::Bounds {
        south: 45.0,
        west: 3.0,
        north: 45.3,
        east: 3.3,
    };
    for (zoom, bounds) in [
        (0.0, dronerefly_library::Bounds::WORLD),
        (6.0, dronerefly_library::Bounds::WORLD),
        (10.0, dronerefly_library::Bounds::WORLD),
        (12.0, near),
    ] {
        let started = std::time::Instant::now();
        let map = block_on(library.map(
            &Query::default(),
            dronerefly_library::MapView { bounds, zoom },
        ))
        .unwrap();
        let (clusters, tracks, spent) = (map.clusters.len(), map.flights.len(), started.elapsed());
        println!("map, zoom {zoom}: {clusters} clusters, {tracks} tracks, {spent:?}");
    }
    let ids: Vec<String> = (1..=500)
        .map(|i| format!("{}{i}", shown_id(&library)))
        .collect();
    let started = std::time::Instant::now();
    block_on(library.edit(&ids, &name("Renamed"))).unwrap();
    println!("500 renamed: {:?}", started.elapsed());
}

/// The id of the first flight added
fn shown_id(library: &StoredLibrary) -> String {
    let id = library
        .db()
        .query_row("SELECT id FROM flights WHERE key = 1", [], |row| row.get(0));
    id.unwrap()
}

/// Adds every log of a folder of one's own: `LIBRARY_LOGS_DIR=… cargo test -p dronerefly-library-local
/// --release -- --ignored --nocapture real_logs`
#[test]
#[ignore = "needs a folder of logs"]
fn real_logs() {
    let folder = std::env::var_os("LIBRARY_LOGS_DIR").expect("LIBRARY_LOGS_DIR is set");
    let library = library();
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if !path.is_file() {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap();
        let started = std::time::Instant::now();
        let flight = match block_on(library.add(NewFlight::new(&*name, bytes))) {
            Ok(added) => added.row().clone(),
            Err(error) => {
                println!("{name}: {error}");
                continue;
            }
        };
        let points = flight.track.as_deref().map(|track| {
            let points = dronerefly_library::track::decode(track).unwrap().len();
            assert!((1..=dronerefly_library::track::MAX_POINTS).contains(&points));
            points
        });
        println!(
            "{name}: {:?}, {:?}, {:?} s, {points:?} points, {} ms",
            flight.state,
            flight.aircraft.model,
            flight.duration.map(f64::round),
            started.elapsed().as_millis()
        );
    }
    println!(
        "{} flights",
        block_on(library.info()).unwrap().count.unwrap()
    );
}

#[test]
fn a_flight_file_made_from_a_log_is_kept_until_something_changes_it() {
    let folder = MemoryFolder::default();
    let library = stored(folder.clone(), Readers::default());
    let id = add(&library, log("v11_spark.txt")).id;
    let made = || block_on(library.made(&id)).unwrap();
    assert!(made().is_none());
    let path = library.made_path(&id).unwrap();
    block_on(library.keep_made(&id, &path, b"made")).unwrap();
    let kept = made().unwrap();
    assert_eq!(
        (&*kept.name, &*kept.bytes),
        ("v11_spark.refly", &b"made"[..])
    );
    // Neither a file of the flight, nor one that no flight has
    assert_eq!(library.files().unwrap().len(), 1);
    assert!(block_on(library.unknown_files()).unwrap().is_empty());

    // Its local time is in it
    let change = |tx: &Transaction| {
        tx.execute("UPDATE readings SET utc_offset = 7200", [])
            .map_err(sql)
    };
    library.change(change).unwrap();
    assert!(made().is_none());
    // Made of what it was before
    block_on(library.keep_made(&id, &path, b"late")).unwrap();
    assert!(made().is_none());
    let next = library.made_path(&id).unwrap();
    block_on(library.keep_made(&id, &next, b"again")).unwrap();
    assert_eq!(made().unwrap().bytes, b"again");
    assert!(!paths(&folder).contains(&path));

    block_on(library.delete(std::slice::from_ref(&id))).unwrap();
    block_on(library.purge(std::slice::from_ref(&id))).unwrap();
    assert!(paths(&folder).is_empty());
}
