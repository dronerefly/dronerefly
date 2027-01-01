use pollster::block_on;
use rusqlite::Connection;

use super::*;
use dronerefly_library::series::{keychains, log, other_log, refly};
use dronerefly_library::{Bounds, Fields, Sort, TagEdit};
use dronerefly_library_local::{MemoryFolder, StoredLibrary};

fn library() -> MemoryLibrary {
    MemoryLibrary::new("This session", Readers::default())
}

dronerefly_library::library_series!(((), library()));

fn name(name: &str) -> Edit {
    let mut edit = Edit::default();
    edit.set.name = Some(name.into());
    edit
}

fn shown(library: &MemoryLibrary) -> Vec<String> {
    let page = block_on(library.flights(&Query::default(), &Page::default())).unwrap();
    page.flights.into_iter().map(|flight| flight.id).collect()
}

#[test]
fn two_logs_of_one_flight_are_shown_once_and_nothing_written_is_hidden() {
    let library = library();
    let add = |flight| [block_on(library.add(flight)).unwrap().row().id.clone()];
    let first = add(log("v11_spark.txt"));
    let second = add(other_log("v11_spark.txt"));
    assert_eq!(shown(&library), first);
    // What the user wrote is always shown
    block_on(library.edit(&second, &name("Mine"))).unwrap();
    assert_eq!(shown(&library), second);
    block_on(library.edit(&first, &name("Mine too"))).unwrap();
    assert_eq!(shown(&library).len(), 2);
    block_on(library.edit(&second, &name(""))).unwrap();
    assert_eq!(shown(&library), first);
    // The other takes its place once it is deleted
    block_on(library.delete(&first)).unwrap();
    assert_eq!(shown(&library), second);
}

#[test]
fn the_keychains_that_came_with_a_log_are_kept_with_it() {
    let library = library();
    let flight = NewFlight {
        keychains: Some(keychains()),
        ..log("v14_mini4pro.txt")
    };
    let bytes = flight.file.bytes.len() as u64;
    let id = block_on(library.add(flight)).unwrap().row().id.clone();
    assert!(library.keychains(&id).unwrap().is_some());
    assert_eq!(library.size(), bytes);
    assert!(library.keychains("0000").is_err());
}

/// What a library answers, but for what can't be the same: when flights were added, and the last
/// digits of the sums
fn answers(library: &dyn Library, query: &Query) -> impl PartialEq + std::fmt::Debug {
    let plain = |mut row: FlightRow| {
        row.added_at = None;
        row
    };
    let sorts = [
        Sort::Start,
        Sort::Name,
        Sort::AirTime,
        Sort::Distance,
        Sort::MaxHeight,
    ];
    let mut lists = Vec::new();
    for (sort, descending) in sorts.into_iter().flat_map(|s| [(s, false), (s, true)]) {
        let mut page = Page {
            sort,
            descending,
            after: None,
            limit: 3,
        };
        loop {
            let found = block_on(library.flights(query, &page)).unwrap();
            lists.push((found.flights.into_iter().map(plain).collect(), found.total));
            page.after = found.next;
            if page.after.is_none() {
                break;
            }
        }
    }
    let lists: Vec<(Vec<FlightRow>, Option<u64>)> = lists;

    let mut stats = block_on(library.stats(query)).unwrap();
    let round = |total: &mut dronerefly_library::Total| {
        total.time = (total.time * 1e3).round();
        total.distance = (total.distance * 1e3).round();
    };
    round(&mut stats.total);
    let equipment = stats.aircraft.iter_mut().chain(&mut stats.batteries);
    equipment.for_each(|one| round(&mut one.total));
    stats
        .months
        .iter_mut()
        .for_each(|one| round(&mut one.total));
    stats
        .days
        .iter_mut()
        .for_each(|one| one.time = (one.time * 1e3).round());
    let records = &mut stats.records;
    for record in [
        &mut records.longest,
        &mut records.farthest,
        &mut records.highest,
        &mut records.fastest,
    ] {
        *record = record.take().map(plain);
    }

    let maps = [0.0, 6.0, 15.0].map(|zoom| {
        let bounds = Bounds::WORLD;
        block_on(library.map(query, MapView { bounds, zoom })).unwrap()
    });
    let tags = block_on(library.tags()).unwrap();
    let equipment = block_on(library.equipment()).unwrap();
    (lists, stats, maps, tags, equipment)
}

/// The searches and the totals are written twice, in SQL and here: they say the same
#[test]
fn it_answers_as_a_library_on_a_disk() {
    let db = Connection::open_in_memory().unwrap();
    let folder = MemoryFolder::default();
    let stored = StoredLibrary::create(db, folder, "This session", Readers::default()).unwrap();
    let memory = library();
    let both: [&dyn Library; 2] = [&stored, &memory];

    let mut ids = Vec::new();
    for flight in [
        log("v4.txt"),
        log("v8.txt"),
        log("v8_mavicpro.txt"),
        log("v8_mavicpro_2017.txt"),
        log("v8_phantom3.txt"),
        log("v8_mavic2enterprise.txt"),
        log("v9_inspire1.txt"),
        log("v10_phantom4pro.txt"),
        refly("v11_mavic2.txt"),
        log("v11_mavic2.txt"),
        log("v11_spark.txt"),
        other_log("v11_spark.txt"),
        log("v14_mini4pro.txt"),
    ] {
        let added = both.map(|library| block_on(library.add(flight.clone())).unwrap());
        ids.push(added[0].row().id.clone());
        assert_eq!(added[0].row().id, added[1].row().id);
    }
    let edit = |ids: &[String], edit: Edit| {
        for library in both {
            block_on(library.edit(ids, &edit)).unwrap();
        }
    };
    let tags = |add: &[&str], remove: &[&str]| Edit {
        tags: TagEdit {
            add: add.iter().map(|tag| tag.to_string()).collect(),
            remove: remove.iter().map(|tag| tag.to_string()).collect(),
        },
        ..Edit::default()
    };
    edit(&ids[..4], tags(&["roof", "Été", "zoo"], &[]));
    edit(&ids[2..6], tags(&["alps", "Été"], &["zoo"]));
    edit(&ids[1..2], name("Forêt"));
    edit(&ids[4..5], name("forge"));
    let dated = Edit {
        set: Fields {
            start: Some("2020-12-31T23:30:00-05:00".into()),
            notes: Some("Encrypted".into()),
            color: Some("#FF0000".into()),
            ..Fields::default()
        },
        ..Edit::default()
    };
    edit(&ids[12..], dated);
    let mavic = block_on(stored.detail(&ids[2])).unwrap().row;
    let phantom = block_on(stored.detail(&ids[4])).unwrap().row;
    let serial = mavic.aircraft.serial.clone().unwrap();
    let battery = mavic.batteries.iter().find_map(|one| one.serial.clone());
    let battery = battery.unwrap();
    for library in both {
        for (kind, serial, name) in [
            (EquipmentKind::Aircraft, serial.as_str(), "Bébé"),
            (EquipmentKind::Battery, battery.as_str(), "Swollen"),
            (EquipmentKind::Battery, "never seen", "Spare"),
        ] {
            let named = library.name_equipment(kind, serial, Some(name));
            block_on(named).unwrap();
        }
        // To the trash in one, for good in the other
        block_on(library.delete(&ids[6..7])).unwrap();
    }

    let text = |text: &str| Query {
        text: text.into(),
        ..Query::default()
    };
    let [lat, lon] = phantom.takeoff.unwrap();
    let queries = [
        Query::default(),
        text("mavic"),
        text("ete roof"),
        text("BEBE"),
        text("swollen pro"),
        text("nothing like it"),
        Query {
            tags: vec!["Été".into(), "roof".into()],
            ..Query::default()
        },
        Query {
            aircraft: vec![serial, "none".into()],
            ..Query::default()
        },
        Query {
            batteries: vec![battery],
            ..Query::default()
        },
        Query {
            people: vec!["Anna".into()],
            ..Query::default()
        },
        Query {
            from: phantom.start,
            to: mavic.start,
            ..Query::default()
        },
        Query {
            bounds: Some(Bounds {
                south: lat - 1.0,
                west: lon - 1.0,
                north: lat + 1.0,
                east: lon + 1.0,
            }),
            ..Query::default()
        },
        Query {
            bounds: Some(Bounds {
                south: -90.0,
                west: lon + 1.0,
                north: 90.0,
                east: lon - 1.0,
            }),
            ..Query::default()
        },
    ];
    for query in queries {
        assert_eq!(
            answers(&memory, &query),
            answers(&stored, &query),
            "{query:?}"
        );
    }
}

#[test]
fn it_takes_no_more_than_its_limits() {
    let no_log = || NewFlight::new("a.txt", b"not a log".to_vec());
    let flight = include_bytes!("../../../apps/app/assets/examples/tip-over.refly");
    let new = || NewFlight::new("a.refly", flight.to_vec());
    let size = flight.len() as u64;
    let of = |flights, bytes| {
        MemoryLibrary::new("", Readers::default()).with_limits(Limits { flights, bytes })
    };
    for library in [of(1, size * 9), of(9, size + 1)] {
        let id = block_on(library.add(new())).unwrap().row().id.clone();
        // Before it is read: this one is no log
        assert_eq!(block_on(library.add(no_log())), Err(LibraryError::Full));
        assert_eq!(library.check_room(b"not a log"), Err(LibraryError::Full));
        assert_eq!(library.check_room(flight), Ok(()));
        // One that is there takes no room
        let again = block_on(library.add(new())).unwrap();
        assert!(matches!(again, Added::AlreadyThere(_)));
        block_on(library.delete(&[id])).unwrap();
        assert_eq!(
            block_on(library.add(no_log())),
            Err(LibraryError::UnknownFormat)
        );
    }
}

#[test]
fn without_edits_nothing_is_written() {
    let library = library().without_edits();
    let added = block_on(library.add(log("v11_spark.txt"))).unwrap();
    let id = [added.row().id.clone()];
    let info = block_on(library.info()).unwrap();
    assert!(!info.can.edit && !info.can.edit_own && !info.has.tags && !info.has.notes);
    let refused = Err(LibraryError::Unsupported);
    assert_eq!(block_on(library.edit(&id, &name("Mine"))), refused);
    let named = library.name_equipment(EquipmentKind::Battery, "1", Some("Spare"));
    assert_eq!(block_on(named), refused);
    block_on(library.delete(&id)).unwrap();
}

#[test]
fn a_flight_read_elsewhere_is_the_same_as_one_read_here() {
    let (here, elsewhere) = (library(), library());
    let new = || log("v11_spark.txt");
    let bytes = new().file.bytes;
    let options = dronerefly_flight_log::OpenOptions::default();
    let mut flight = dronerefly_flight_log::open(bytes.clone(), options).unwrap();
    // Found only where the map of the time zones is built in, as with the server
    flight.meta.utc_offset = None;
    let reading = Reading::of_flight(form_of(&bytes), &flight, None);
    // Its hash comes with it
    assert_eq!(
        reading.detail.meta.source.sha256,
        Some(Hashes::of(&bytes).file)
    );
    block_on(elsewhere.add_read(new(), reading)).unwrap();
    block_on(here.add(new())).unwrap();
    let answers = |library| answers(library, &Query::default());
    assert_eq!(answers(&elsewhere), answers(&here));
}

#[test]
fn what_is_taken_off_is_put_back_as_it_was() {
    let library = library().with_limits(Limits {
        flights: 2,
        bytes: u64::MAX,
    });
    let add = |name| block_on(library.add(log(name))).unwrap().row().id.clone();
    let ids = ["v11_spark.txt", "v11_mavic2.txt"].map(add);
    block_on(library.edit(&ids[..1], &name("Mine"))).unwrap();
    let before = shown(&library);
    let taken = Taken::default();
    library.take(&ids, &taken).unwrap();
    assert!(shown(&library).is_empty());
    library.put_back(&taken).unwrap();
    assert_eq!(shown(&library), before);
    let back = block_on(library.detail(&ids[0])).unwrap().row;
    assert_eq!(back.name.as_deref(), Some("Mine"));
    assert!(block_on(library.content(&ids[0], Form::Log)).is_ok());

    // Another took the room
    library.take(&ids[..1], &taken).unwrap();
    add("v8_phantom3.txt");
    assert_eq!(library.put_back(&taken), Err(LibraryError::Full));
    // Added again meanwhile, it stays as it is
    library.take(&ids[1..], &Taken::default()).unwrap();
    add("v11_spark.txt");
    library.put_back(&taken).unwrap();
    assert_eq!(block_on(library.detail(&ids[0])).unwrap().row.name, None);
}
