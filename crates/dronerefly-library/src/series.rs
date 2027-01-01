//! What every library must do, whatever it is made of: one series of tests, over the trait alone,
//! with the logs of the repository. [`library_series`](crate::library_series) makes them the tests
//! of a crate.

use std::collections::BTreeSet;
use std::path::PathBuf;

use dronerefly_flight_log::{open, Export, ExportFlight, Format, Keychains, OpenOptions};
use dronerefly_model::LogMeta;
use jiff::Timestamp;

use crate::making::fold;
use crate::track::{decode, MAX_POINTS};
use crate::{
    Added, Bounds, Edit, Equipment, EquipmentKind, Fields, FlightRow, FlightState, Form, Library,
    LibraryError, MapFlights, MapView, NewFlight, Page, Query, Sort, Stats, TagCount, TagEdit, Was,
};

/// The tests of the series, each on an empty library, all rights given. The expression makes what
/// must outlive it, as a folder of the test, and the library.
#[macro_export]
macro_rules! library_series {
    ($library:expr) => {
        $crate::library_series!($library;
            logs_are_added_and_read,
            a_log_sent_twice_is_one_flight,
            an_encrypted_log_waits_for_its_keychains,
            a_damaged_log_is_kept_and_an_unknown_file_refused,
            a_flight_file_and_its_log_are_one_flight,
            flights_are_searched,
            pages_follow_one_another,
            a_date_is_written_where_the_log_tells_none,
            only_what_is_edited_changes,
            an_edit_is_whole_or_not_at_all,
            notes_changed_since_are_not_lost,
            tags_are_counted,
            totals_are_those_of_the_list,
            the_map_shows_the_flights_that_fit,
            the_trash_keeps_all_until_it_is_emptied,
            equipment_has_a_name_for_all_its_flights,
            an_aircraft_without_a_serial_is_found_by_its_model,
            the_revision_goes_up_at_each_change,
        );
    };
    ($library:expr; $($test:ident,)*) => {
        $(
            #[test]
            fn $test() {
                let (_held, library) = $library;
                pollster::block_on($crate::series::$test(&library));
            }
        )*
    };
}

const MAVIC: &str = "v8_mavicpro.txt";
const PHANTOM: &str = "v8_phantom3.txt";
const SPARK: &str = "v11_spark.txt";
const ENCRYPTED: &str = "v14_mini4pro.txt";

/// The logs that need no keychains, one of them twice
const LOGS: [&str; 12] = [
    "v10_phantom4pro.txt",
    "v11_mavic2.txt",
    "v11_mavic2enterprise.txt",
    SPARK,
    "v4.txt",
    "v8.txt",
    "v8_mavic2enterprise.txt",
    MAVIC,
    "v8_mavicpro_2017.txt",
    PHANTOM,
    "v9_inspire1.txt",
    "v8.txt",
];

pub fn fixture(name: &str) -> Vec<u8> {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    std::fs::read(fixtures.join(name)).unwrap()
}

pub fn keychains() -> Keychains {
    serde_json::from_slice(&fixture("v14_mini4pro.keychains.json")).unwrap()
}

pub fn log(name: &str) -> NewFlight {
    NewFlight::new(name, fixture(name))
}

/// The flight file of a log
pub fn refly(name: &str) -> NewFlight {
    let flight = open(fixture(name), OpenOptions::default()).unwrap();
    let bytes = flight.export(Export::new(Format::Refly)).unwrap();
    NewFlight::new(name.replace(".txt", ".refly"), bytes)
}

/// Another log of the same flight, a little different, as the phone's and the aircraft's
pub fn other_log(name: &str) -> NewFlight {
    let mut flight = open(fixture(name), OpenOptions::default()).unwrap();
    flight.meta.source.sha256 = Some("ab".repeat(32));
    let bytes = flight.export(Export::new(Format::Refly)).unwrap();
    NewFlight::new("other.refly", bytes)
}

async fn add(library: &dyn Library, name: &str) -> FlightRow {
    library.add(log(name)).await.unwrap().row().clone()
}

async fn all(library: &dyn Library) -> Vec<FlightRow> {
    search(library, &Query::default()).await
}

async fn search(library: &dyn Library, query: &Query) -> Vec<FlightRow> {
    let page = library.flights(query, &Page::default()).await.unwrap();
    assert_eq!(page.total, Some(page.flights.len() as u64));
    assert_eq!(page.next, None);
    page.flights
}

fn text(text: &str) -> Query {
    Query {
        text: text.into(),
        ..Query::default()
    }
}

fn ids(flights: &[FlightRow]) -> Vec<String> {
    flights.iter().map(|flight| flight.id.clone()).collect()
}

fn name(name: &str) -> Edit {
    Edit {
        set: Fields {
            name: Some(name.into()),
            ..Fields::default()
        },
        ..Edit::default()
    }
}

fn notes(notes: &str, was: Option<&str>) -> Edit {
    Edit {
        set: Fields {
            notes: Some(notes.into()),
            ..Fields::default()
        },
        was: was.map(|notes| Was {
            notes: notes.into(),
        }),
        ..Edit::default()
    }
}

fn tags(add: &[&str], remove: &[&str]) -> Edit {
    let list = |tags: &[&str]| tags.iter().map(|tag| tag.to_string()).collect();
    Edit {
        tags: TagEdit {
            add: list(add),
            remove: list(remove),
        },
        ..Edit::default()
    }
}

pub async fn logs_are_added_and_read(library: &dyn Library) {
    let info = library.info().await.unwrap();
    assert_eq!(info.count, Some(0));
    assert!(info.can.add && info.has.search);
    assert!(all(library).await.is_empty());

    for log in LOGS {
        add(library, log).await;
    }
    let flights = all(library).await;
    assert_eq!(flights.len(), 11);
    assert_eq!(library.info().await.unwrap().count, Some(11));
    // The latest first
    let starts: Vec<_> = flights.iter().map(|flight| flight.start.unwrap()).collect();
    assert!(starts.is_sorted_by(|a, b| a >= b));
    for flight in &flights {
        assert_eq!(flight.state, FlightState::Ready);
        assert_eq!(flight.sha256.as_ref(), Some(&flight.id));
        assert!(flight.own && flight.added_at.is_some() && flight.deleted_at.is_none());
        if let Some(track) = &flight.track {
            let points = decode(track).unwrap().len();
            assert!((1..=MAX_POINTS).contains(&points));
        }
    }

    // The row and the panel tell what the log does
    let mavic = add(library, MAVIC).await;
    let read = open(fixture(MAVIC), OpenOptions::default()).unwrap();
    assert_eq!(Some(&mavic.id), read.meta.source.sha256.as_ref());
    // To the millisecond, as all the dates of a library
    let millisecond = |at: Option<Timestamp>| at.map(Timestamp::as_millisecond);
    assert_eq!(millisecond(mavic.start), millisecond(read.summary.start));
    assert_eq!(mavic.duration, Some(read.summary.duration));
    assert_eq!(mavic.air_time, read.summary.air_time);
    assert_eq!(mavic.distance, read.summary.distance_traveled);
    assert_eq!(mavic.max_height, read.summary.max_height);
    assert_eq!(mavic.takeoff, read.summary.takeoff_position);
    assert_eq!(mavic.aircraft.model.as_deref(), Some("Mavic Pro"));
    assert_eq!(mavic.aircraft.serial.as_deref(), Some("08RDD9100100KG"));
    assert_eq!(mavic.batteries.len(), read.meta.batteries.len());
    let detail = library.detail(&mavic.id).await.unwrap();
    assert_eq!(detail.row, mavic);
    // The time zones are the library's to have or not, and the import's by its features
    let meta = LogMeta {
        utc_offset: detail.meta.utc_offset,
        ..read.meta
    };
    assert_eq!(detail.meta, meta);
    assert_eq!(detail.summary, read.summary);

    let file = library.content(&mavic.id, Form::Log).await.unwrap();
    assert_eq!(file.name, MAVIC);
    assert_eq!(file.bytes, fixture(MAVIC));
    assert_eq!(mavic.files[0].size, Some(file.bytes.len() as u64));
    let missing = library.detail("0000").await;
    assert_eq!(missing, Err(LibraryError::NotFound("0000".into())));
}

pub async fn a_log_sent_twice_is_one_flight(library: &dyn Library) {
    let first = NewFlight {
        name: Some(" Harbour ".into()),
        tags: vec!["sea".into(), " sea ".into(), "".into()],
        color: Some("#7DD3FC".into()),
        ..log(MAVIC)
    };
    let Added::New(first) = library.add(first).await.unwrap() else {
        panic!("it was there already")
    };
    assert_eq!(first.name.as_deref(), Some("Harbour"));
    assert_eq!(first.tags, ["sea"]);
    assert_eq!(first.color.as_deref(), Some("#7dd3fc"));

    // Whatever its name is now, and what is said of it
    let again = NewFlight {
        name: Some("Other".into()),
        ..NewFlight::new("copy.txt", fixture(MAVIC))
    };
    let again = library.add(again).await.unwrap();
    assert_eq!(again, Added::AlreadyThere(first));
    assert_eq!(all(library).await.len(), 1);
}

pub async fn an_encrypted_log_waits_for_its_keychains(library: &dyn Library) {
    let waiting = add(library, ENCRYPTED).await;
    assert_eq!(waiting.state, FlightState::Waiting);
    assert!(waiting.error.is_some());
    // Not known, rather than zero
    assert_eq!((waiting.duration, waiting.photos), (None, None));
    let id = std::slice::from_ref(&waiting.id);
    library.edit(id, &name("Kept")).await.unwrap();
    assert_eq!(all(library).await.len(), 1);

    let complete = NewFlight {
        keychains: Some(keychains()),
        ..log(ENCRYPTED)
    };
    let Added::AlreadyThere(ready) = library.add(complete).await.unwrap() else {
        panic!("it wasn't there")
    };
    assert_eq!(ready.id, waiting.id);
    assert_eq!((ready.state, ready.error), (FlightState::Ready, None));
    assert_eq!(ready.name.as_deref(), Some("Kept"));
    assert_eq!(ready.aircraft.model.as_deref(), Some("Mini 4 Pro"));
    // For good: sent again without them, it stays read
    assert_eq!(add(library, ENCRYPTED).await.state, FlightState::Ready);
}

pub async fn a_damaged_log_is_kept_and_an_unknown_file_refused(library: &dyn Library) {
    let text = NewFlight::new("shopping.txt", b"Eggs, milk".to_vec());
    let refused = library.add(text).await;
    assert_eq!(refused, Err(LibraryError::UnknownFormat));
    assert!(all(library).await.is_empty());

    let mut file = refly(PHANTOM).file.bytes;
    let half = file.len() / 2;
    file.truncate(half);
    let damaged = NewFlight::new("half.refly", file.clone());
    let damaged = library.add(damaged).await.unwrap().row().clone();
    assert_eq!(damaged.state, FlightState::Failed);
    assert!(damaged.error.is_some());
    let kept = library.content(&damaged.id, Form::Refly).await.unwrap();
    assert_eq!(kept.bytes, file);
}

pub async fn a_flight_file_and_its_log_are_one_flight(library: &dyn Library) {
    let file = library.add(refly(MAVIC)).await.unwrap().row().clone();
    assert_eq!(file.state, FlightState::Ready);
    assert_eq!(file.files.len(), 1);
    assert_eq!(file.files[0].form, Form::Refly);

    let Added::AlreadyThere(both) = library.add(log(MAVIC)).await.unwrap() else {
        panic!("its log is another flight")
    };
    assert_eq!(both.id, file.id);
    let forms: Vec<Form> = both.files.iter().map(|file| file.form).collect();
    assert_eq!(forms, [Form::Log, Form::Refly]);
    for form in forms {
        library.content(&both.id, form).await.unwrap();
    }
    assert_eq!(all(library).await.len(), 1);
}

pub async fn flights_are_searched(library: &dyn Library) {
    let mavic = add(library, MAVIC).await;
    let phantom = add(library, PHANTOM).await;
    let spark = add(library, SPARK).await;
    let edit = Edit {
        set: Fields {
            name: Some("Forêt de Fontainebleau".into()),
            notes: Some("100% sun_shine".into()),
            ..Fields::default()
        },
        ..tags(&["Été", "roof"], &[])
    };
    let id = std::slice::from_ref(&mavic.id);
    library.edit(id, &edit).await.unwrap();
    let id = std::slice::from_ref(&spark.id);
    library.edit(id, &tags(&["roof"], &[])).await.unwrap();

    let found = async |query: Query| ids(&search(library, &query).await);
    for words in [
        "foret",
        "FORÊT",
        "fontaine mavic",
        "ete",
        "100%",
        "sun_shine",
        "  roof  mavic",
    ] {
        assert_eq!(found(text(words)).await, [mavic.id.as_str()], "{words}");
    }
    // Neither a pattern nor SQL
    for words in ["f%u", "sun-shine", "' OR 1=1 --", "\"", "foret spark"] {
        assert!(found(text(words)).await.is_empty(), "{words}");
    }
    assert_eq!(found(text("humacao")).await, [phantom.id.as_str()]);

    let tagged = |tags: &[&str]| Query {
        tags: tags.iter().map(|tag| tag.to_string()).collect(),
        ..Query::default()
    };
    assert_eq!(found(tagged(&["roof"])).await.len(), 2);
    let both = found(tagged(&["roof", "Été", "roof"])).await;
    assert_eq!(both, [mavic.id.as_str()]);
    assert!(found(tagged(&["roof", "none"])).await.is_empty());

    let aircraft = Query {
        aircraft: vec![mavic.aircraft.serial.clone().unwrap(), "none".into()],
        ..Query::default()
    };
    assert_eq!(found(aircraft).await, [mavic.id.as_str()]);
    // By its model only when its log tells no serial
    let model = mavic.aircraft.model.clone().unwrap();
    let by_model = Query {
        models: vec![model.clone()],
        ..Query::default()
    };
    assert!(found(by_model).await.is_empty());
    let either = Query {
        aircraft: mavic.aircraft.serial.clone().into_iter().collect(),
        models: vec![model],
        ..Query::default()
    };
    assert_eq!(found(either).await, [mavic.id.as_str()]);

    // From its start on, and until just before the end
    let between = |from: &FlightRow, to: &FlightRow| Query {
        from: from.start,
        to: to.start,
        ..Query::default()
    };
    assert_eq!(
        found(between(&phantom, &mavic)).await,
        [phantom.id.as_str()]
    );

    let around = |[lat, lon]: [f64; 2], west: f64, east: f64| Query {
        bounds: Some(Bounds {
            south: lat - 0.01,
            north: lat + 0.01,
            west: lon + west,
            east: lon + east,
        }),
        ..Query::default()
    };
    let at = phantom.takeoff.unwrap();
    assert_eq!(found(around(at, -0.01, 0.01)).await, [phantom.id.as_str()]);
    // All but a band, across the antimeridian
    assert!(found(around(at, 0.01, -0.01)).await.is_empty());
    let sides = found(around(at, -0.01, -0.02)).await;
    assert_eq!(sides, [phantom.id.as_str()]);

    // One that tells nothing is called by its file, and found by it
    let waiting = add(library, ENCRYPTED).await;
    let text = |text: &str| Query {
        text: text.into(),
        ..Query::default()
    };
    assert_eq!(found(text("Mini4")).await, [waiting.id.as_str()]);
    // Not by its folder nor its extension
    assert!(found(text("logs")).await.is_empty());
    assert!(found(text("txt")).await.is_empty());
    let unplaced = Query {
        unplaced: true,
        ..Query::default()
    };
    assert_eq!(found(unplaced).await, [waiting.id.as_str()]);
    let undated = Query {
        undated: true,
        ..Query::default()
    };
    assert_eq!(found(undated.clone()).await, [waiting.id.as_str()]);
    let dated = Edit {
        set: Fields {
            start: Some("2031-04-13T16:03:00+02:00".into()),
            ..Fields::default()
        },
        ..Edit::default()
    };
    let id = std::slice::from_ref(&waiting.id);
    library.edit(id, &dated).await.unwrap();
    assert!(found(undated).await.is_empty());
}

pub async fn pages_follow_one_another(library: &dyn Library) {
    for log in LOGS {
        add(library, log).await;
    }
    // With no start nor any other value
    let waiting = add(library, ENCRYPTED).await;
    let flights = all(library).await;
    for (flight, called) in flights.iter().zip(["b", "É", "a", "e", "a"]) {
        let id = std::slice::from_ref(&flight.id);
        library.edit(id, &name(called)).await.unwrap();
    }
    let sorts = [
        Sort::Start,
        Sort::Added,
        Sort::Name,
        Sort::AirTime,
        Sort::Distance,
        Sort::MaxHeight,
    ];
    for sort in sorts {
        for descending in [false, true] {
            let mut page = Page {
                sort,
                descending,
                after: None,
                limit: 5,
            };
            let mut seen = Vec::new();
            loop {
                let answer = library.flights(&Query::default(), &page).await.unwrap();
                assert_eq!(answer.total, Some(12));
                assert!(answer.flights.len() <= 5);
                seen.extend(answer.flights);
                page.after = answer.next;
                if page.after.is_none() {
                    break;
                }
            }
            assert_eq!(seen.len(), 12, "{sort:?}");
            assert_eq!(ids(&seen).iter().collect::<BTreeSet<_>>().len(), 12);
            // In order, and those that don't tell last
            let value = |flight: &FlightRow| match sort {
                Sort::Start => flight.start.map(|at| at.as_millisecond() as f64),
                Sort::Added => flight.added_at.map(|at| at.as_millisecond() as f64),
                // Named, or called after its file
                Sort::Name => {
                    let title = |flight: &FlightRow| flight.title().map(fold);
                    let own = title(flight)?;
                    let before = seen.iter().filter_map(title).filter(|one| *one < own);
                    Some(before.count() as f64)
                }
                Sort::AirTime => flight.air_time.or(flight.duration),
                Sort::Distance => flight.distance,
                Sort::MaxHeight => flight.max_height,
            };
            let values: Vec<Option<f64>> = seen.iter().map(value).collect();
            let known: Vec<f64> = values.iter().copied().map_while(|value| value).collect();
            assert!(
                values[known.len()..].iter().all(Option::is_none),
                "{sort:?}"
            );
            match descending {
                true => assert!(known.is_sorted_by(|a, b| a >= b), "{sort:?}"),
                false => assert!(known.is_sorted(), "{sort:?}"),
            }
            if sort == Sort::Start {
                assert_eq!(seen[11].id, waiting.id);
            }
        }
    }

    // A flight deleted between two pages hides no other
    let mut page = Page {
        limit: 4,
        ..Page::default()
    };
    let first = library.flights(&Query::default(), &page).await.unwrap();
    library.delete(&ids(&first.flights)[3..]).await.unwrap();
    page.after = first.next;
    let second = library.flights(&Query::default(), &page).await.unwrap();
    assert_eq!(ids(&second.flights), ids(&flights[4..8]));

    page.after = Some("nonsense".into());
    assert!(library.flights(&Query::default(), &page).await.is_err());
}

pub async fn a_date_is_written_where_the_log_tells_none(library: &dyn Library) {
    let start = |text: &str| Edit {
        set: Fields {
            start: Some(text.into()),
            ..Fields::default()
        },
        ..Edit::default()
    };
    let mavic = add(library, MAVIC).await;
    let waiting = add(library, ENCRYPTED).await;
    assert_eq!((waiting.start, waiting.own_start), (None, false));
    let ids = [mavic.id.clone(), waiting.id.clone()];
    let text = "2031-04-13T16:03:00+02:00";
    library.edit(&ids, &start(text)).await.unwrap();

    // The latest first
    let flights = all(library).await;
    let at: Timestamp = text.parse().unwrap();
    assert_eq!(flights[0].id, waiting.id);
    assert_eq!((flights[0].start, flights[0].own_start), (Some(at), true));
    assert_eq!(flights[0].utc_offset, Some(7200));
    // What a log tells is left as it is
    assert_eq!(flights[1], mavic);

    let id = std::slice::from_ref(&waiting.id);
    let wrong = library.edit(id, &start("yesterday")).await;
    assert!(matches!(wrong, Err(LibraryError::Other(_))), "{wrong:?}");
    library.edit(id, &start("")).await.unwrap();
    assert_eq!(all(library).await[1], waiting);

    // Once it is read, its log is right
    library.edit(id, &start(text)).await.unwrap();
    let complete = NewFlight {
        keychains: Some(keychains()),
        ..log(ENCRYPTED)
    };
    let ready = library.add(complete).await.unwrap().row().clone();
    assert!(ready.start.is_some() && ready.start != Some(at) && !ready.own_start);
}

pub async fn only_what_is_edited_changes(library: &dyn Library) {
    let ids = [add(library, MAVIC).await.id, add(library, SPARK).await.id];
    let id = std::slice::from_ref(&ids[0]);
    library.edit(id, &name("Harbour")).await.unwrap();
    library.edit(id, &notes("Windy", None)).await.unwrap();
    library
        .edit(&ids, &tags(&["sea", "to sort"], &[]))
        .await
        .unwrap();
    let both = Edit {
        set: Fields {
            color: Some("#ff0000".into()),
            ..Fields::default()
        },
        ..tags(&["boat"], &["to sort", "none"])
    };
    library.edit(&ids, &both).await.unwrap();

    let flight = library.detail(&ids[0]).await.unwrap().row;
    assert_eq!(flight.name.as_deref(), Some("Harbour"));
    assert_eq!(flight.notes.as_deref(), Some("Windy"));
    assert_eq!(flight.tags, ["boat", "sea"]);
    let other = library.detail(&ids[1]).await.unwrap().row;
    assert_eq!((other.name, other.notes), (None, None));
    assert_eq!(other.color.as_deref(), Some("#ff0000"));
    assert_eq!(other.tags, ["boat", "sea"]);
    let colored = |color: &str| Query {
        colors: vec![color.into(), "#000000".into()],
        ..Query::default()
    };
    assert_eq!(search(library, &colored("#FF0000")).await.len(), 2);
    assert!(search(library, &colored("#ff0001")).await.is_empty());

    // An empty field is cleared, and no longer found
    library.edit(id, &name("")).await.unwrap();
    assert_eq!(library.detail(&ids[0]).await.unwrap().row.name, None);
    assert!(search(library, &text("harbour")).await.is_empty());
}

pub async fn an_edit_is_whole_or_not_at_all(library: &dyn Library) {
    let mavic = add(library, MAVIC).await;
    let ids = [mavic.id.clone(), "0000".into()];
    let missing = Err(LibraryError::NotFound("0000".into()));
    assert_eq!(library.edit(&ids, &name("Harbour")).await, missing);
    assert_eq!(library.delete(&ids).await, missing);
    let wrong = Edit {
        set: Fields {
            name: Some("Harbour".into()),
            color: Some("red".into()),
            ..Fields::default()
        },
        ..Edit::default()
    };
    assert!(library.edit(&ids[..1], &wrong).await.is_err());
    assert_eq!(library.detail(&mavic.id).await.unwrap().row, mavic);
}

pub async fn notes_changed_since_are_not_lost(library: &dyn Library) {
    let id = [add(library, MAVIC).await.id];
    library.edit(&id, &notes("Windy", Some(""))).await.unwrap();
    let late = library.edit(&id, &notes("Calm", Some(""))).await;
    let now = LibraryError::Conflict {
        notes: "Windy".into(),
    };
    assert_eq!(late, Err(now));
    let seen = notes("Windy, then calm", Some("Windy"));
    library.edit(&id, &seen).await.unwrap();
    // Sent twice, as over a network that cuts
    library.edit(&id, &seen).await.unwrap();
    let flight = library.detail(&id[0]).await.unwrap().row;
    assert_eq!(flight.notes.as_deref(), Some("Windy, then calm"));
}

pub async fn totals_are_those_of_the_list(library: &dyn Library) {
    let empty = library.stats(&Query::default()).await.unwrap();
    assert_eq!(empty, Stats::default());

    for log in LOGS {
        add(library, log).await;
    }
    let waiting = add(library, ENCRYPTED).await;
    let mavic = add(library, MAVIC).await;
    let serial = mavic.aircraft.serial.clone().unwrap();
    let edit = tags(&["roof"], &[]);
    let id = std::slice::from_ref(&mavic.id);
    library.edit(id, &edit).await.unwrap();
    let named = library.name_equipment(EquipmentKind::Aircraft, &serial, Some("Old one"));
    named.await.unwrap();

    let time = |flight: &FlightRow| flight.air_time.or(flight.duration);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
    let queries = [
        Query::default(),
        text("mavic"),
        Query {
            tags: vec!["roof".into()],
            ..Query::default()
        },
        Query {
            aircraft: vec![serial.clone()],
            ..Query::default()
        },
        Query {
            from: mavic.start,
            ..Query::default()
        },
    ];
    for query in queries {
        let flights = search(library, &query).await;
        let stats = library.stats(&query).await.unwrap();
        let sum = |of: &dyn Fn(&FlightRow) -> Option<f64>| flights.iter().filter_map(of).sum();
        let count = flights.len() as u64;
        assert_eq!(stats.total.flights, count);
        assert!(near(stats.total.time, sum(&time)));
        assert!(near(stats.total.distance, sum(&|flight| flight.distance)));
        let without = flights.iter().filter(|flight| time(flight).is_none());
        assert_eq!(stats.total.without_time, without.count() as u64);
        let photos: u32 = flights.iter().filter_map(|flight| flight.photos).sum();
        assert_eq!(stats.photos, u64::from(photos));

        // Each flight is of one aircraft, known or not, and of one month when it has a date
        let of_all: u64 = stats.aircraft.iter().map(|one| one.total.flights).sum();
        assert_eq!(of_all, count);
        // The most flown first, with a serial or only a model, then the flights that tell neither
        assert!(stats.aircraft.is_sorted_by_key(|one| {
            let unknown = one.serial.is_none() && one.model.is_none();
            (unknown, -one.total.time)
        }));
        let of_months: u64 = stats.months.iter().map(|one| one.total.flights).sum();
        let dated = flights.iter().filter(|flight| flight.start.is_some());
        assert_eq!(of_months, dated.count() as u64);
        assert!(stats.months.is_sorted_by(|a, b| a.month < b.month));
        assert!(stats.days.is_sorted_by(|a, b| a.day < b.day));
        for one in &stats.days {
            // The filter finds the flights of the day
            let of_day = Query {
                days: Some((one.day, one.day)),
                ..query.clone()
            };
            let found = library.stats(&of_day).await.unwrap().total;
            assert_eq!(found.flights, one.flights);
            assert!(near(found.time, one.time));
        }
        let of_days: u64 = stats.days.iter().map(|one| one.flights).sum();
        assert_eq!(of_days, of_months);

        let most = |of: &dyn Fn(&FlightRow) -> Option<f64>| {
            let all = flights.iter().filter_map(of).filter(|value| *value > 0.0);
            all.max_by(f64::total_cmp)
        };
        let records = stats.records;
        assert_eq!(records.longest.as_ref().and_then(time), most(&time));
        let highest = records.highest.and_then(|flight| flight.max_height);
        assert_eq!(highest, most(&|flight| flight.max_height));
    }

    let stats = library.stats(&Query::default()).await.unwrap();
    assert_eq!(stats.total.without_time, 1);
    let one = stats
        .aircraft
        .iter()
        .find(|one| one.serial.as_ref() == Some(&serial));
    let one = one.unwrap();
    assert_eq!(one.name.as_deref(), Some("Old one"));
    assert_eq!(one.model, mavic.aircraft.model);
    let battery = mavic
        .batteries
        .iter()
        .find_map(|battery| battery.serial.clone());
    let battery = battery.unwrap();
    assert!(stats
        .batteries
        .iter()
        .any(|one| one.serial.as_ref() == Some(&battery)));

    // The trash counts for nothing
    library.delete(&[waiting.id, mavic.id]).await.unwrap();
    let stats = library.stats(&Query::default()).await.unwrap();
    assert_eq!((stats.total.flights, stats.total.without_time), (10, 0));
}

pub async fn the_map_shows_the_flights_that_fit(library: &dyn Library) {
    let view = |bounds, zoom| MapView { bounds, zoom };
    let world = |zoom| view(Bounds::WORLD, zoom);
    let empty = library.map(&Query::default(), world(0.0)).await.unwrap();
    assert_eq!(empty, MapFlights::default());

    for log in LOGS {
        add(library, log).await;
    }
    add(library, ENCRYPTED).await;
    let mavic = add(library, MAVIC).await;
    let flights = all(library).await;
    let placed: Vec<&FlightRow> = flights.iter().filter(|f| f.takeoff.is_some()).collect();
    for zoom in [0.0, 4.0, 12.0, 20.0] {
        let map = library.map(&Query::default(), world(zoom)).await.unwrap();
        // Each flight once, whatever the zoom
        let of_clusters: u64 = map.clusters.iter().map(|cluster| cluster.flights).sum();
        assert_eq!(of_clusters, placed.len() as u64);
        assert_eq!(map.without_position, (flights.len() - placed.len()) as u64);
        assert_eq!(map.flights.len(), placed.len());
        let around = map.bounds.unwrap();
        for flight in &map.flights {
            let row = flights.iter().find(|row| row.id == flight.id).unwrap();
            assert_eq!(
                (Some(flight.takeoff), &flight.track),
                (row.takeoff, &row.track)
            );
            assert!(around.contains(flight.takeoff));
        }
        for cluster in &map.clusters {
            assert_eq!(cluster.id.is_some(), cluster.flights == 1);
            // Its bounds find its flights in the list
            let there = Query {
                bounds: Some(cluster.bounds),
                ..Query::default()
            };
            let there = search(library, &there).await;
            assert!(there.len() as u64 >= cluster.flights);
            if let Some(id) = &cluster.id {
                assert!(there.iter().any(|flight| flight.id == *id));
            }
        }
    }
    let far = library.map(&Query::default(), world(0.0)).await.unwrap();
    let near = library.map(&Query::default(), world(20.0)).await.unwrap();
    assert!(far.clusters.len() < near.clusters.len());

    // Around one of them, then by a filter
    let [lat, lon] = mavic.takeoff.unwrap();
    let around = Bounds {
        south: lat - 0.001,
        west: lon - 0.001,
        north: lat + 0.001,
        east: lon + 0.001,
    };
    let there = library.map(&Query::default(), view(around, 14.0)).await;
    let there = there.unwrap();
    assert!(there.flights.iter().any(|flight| flight.id == mavic.id));
    assert!(there.flights.len() < placed.len());
    assert_eq!(there.bounds, near.bounds);
    let query = Query {
        aircraft: mavic.aircraft.serial.clone().into_iter().collect(),
        ..Query::default()
    };
    let its = library.map(&query, world(0.0)).await.unwrap();
    assert_eq!(its.flights.len(), search(library, &query).await.len());
}

pub async fn tags_are_counted(library: &dyn Library) {
    let ids = [add(library, MAVIC).await.id, add(library, SPARK).await.id];
    library.edit(&ids, &tags(&["roof"], &[])).await.unwrap();
    library
        .edit(&ids[..1], &tags(&["Alps"], &[]))
        .await
        .unwrap();
    let count = |tag: &str, flights| TagCount {
        tag: tag.into(),
        flights,
    };
    let counts = library.tags().await.unwrap();
    assert_eq!(counts, [count("Alps", 1), count("roof", 2)]);
    // Those of the trash aren't
    library.delete(&ids[..1]).await.unwrap();
    assert_eq!(library.tags().await.unwrap(), [count("roof", 1)]);
}

/// Or, in a library without one, what is deleted is gone
pub async fn the_trash_keeps_all_until_it_is_emptied(library: &dyn Library) {
    if !library.info().await.unwrap().has.trash {
        return a_deletion_is_for_good(library).await;
    }
    let mavic = add(library, MAVIC).await;
    let spark = add(library, SPARK).await;
    let id = std::slice::from_ref(&mavic.id);
    let edit = Edit {
        set: name("Harbour").set,
        ..tags(&["sea"], &[])
    };
    library.edit(id, &edit).await.unwrap();
    let trash = Query {
        trash: true,
        ..Query::default()
    };

    library.delete(id).await.unwrap();
    let deleted = search(library, &trash).await;
    assert_eq!(ids(&deleted), [mavic.id.as_str()]);
    assert!(deleted[0].deleted_at.is_some());
    assert_eq!(ids(&all(library).await), [spark.id.as_str()]);
    // Again, and it is since the first time
    library.delete(id).await.unwrap();
    assert_eq!(search(library, &trash).await, deleted);

    library.restore(id).await.unwrap();
    let back = library.detail(&mavic.id).await.unwrap().row;
    assert_eq!(back.name.as_deref(), Some("Harbour"));
    assert_eq!((back.tags, back.deleted_at), (vec!["sea".into()], None));

    // Importing it again takes it out too
    library.delete(id).await.unwrap();
    let Added::Restored(back) = library.add(log(MAVIC)).await.unwrap() else {
        panic!("it wasn't in the trash")
    };
    assert_eq!(back.name.as_deref(), Some("Harbour"));

    // One that isn't in the trash is never erased
    let shown = library.purge(id).await;
    assert_eq!(shown, Err(LibraryError::NotFound(mavic.id.clone())));
    library.delete(id).await.unwrap();
    library.purge(id).await.unwrap();
    library.purge(id).await.unwrap();
    assert!(search(library, &trash).await.is_empty());
    assert!(library.content(&mavic.id, Form::Log).await.is_err());

    // Nothing is remembered of it
    let Added::New(new) = library.add(log(MAVIC)).await.unwrap() else {
        panic!("it was remembered")
    };
    assert_eq!((new.name, new.tags.len()), (None, 0));
}

async fn a_deletion_is_for_good(library: &dyn Library) {
    let mavic = add(library, MAVIC).await;
    let spark = add(library, SPARK).await;
    let id = std::slice::from_ref(&mavic.id);
    let edit = Edit {
        set: name("Harbour").set,
        ..tags(&["sea"], &[])
    };
    library.edit(id, &edit).await.unwrap();
    library.delete(id).await.unwrap();
    let gone = Err(LibraryError::NotFound(mavic.id.clone()));
    assert_eq!(library.delete(id).await, gone);
    assert_eq!(ids(&all(library).await), [spark.id.as_str()]);
    assert!(library.tags().await.unwrap().is_empty());
    assert!(library.content(&mavic.id, Form::Log).await.is_err());
    for refused in [library.restore(id).await, library.purge(id).await] {
        assert_eq!(refused, Err(LibraryError::Unsupported));
    }
    // Nothing is remembered of it
    let Added::New(new) = library.add(log(MAVIC)).await.unwrap() else {
        panic!("it was remembered")
    };
    assert_eq!((new.name, new.tags.len()), (None, 0));
}

pub async fn equipment_has_a_name_for_all_its_flights(library: &dyn Library) {
    let mavic = add(library, MAVIC).await;
    add(library, SPARK).await;
    let serial = mavic.aircraft.serial.as_deref().unwrap();
    let call = async |name| {
        let kind = EquipmentKind::Aircraft;
        library.name_equipment(kind, serial, name).await.unwrap();
    };
    call(Some("Old one")).await;
    call(Some("Bébé")).await;
    let named = Equipment {
        kind: EquipmentKind::Aircraft,
        serial: serial.into(),
        name: Some("Bébé".into()),
        model: mavic.aircraft.model.clone(),
        log_name: Some("DF019".into()),
        flights: 1,
    };
    let aircraft = async || {
        let mut all = library.equipment().await.unwrap();
        all.retain(|one| one.kind == EquipmentKind::Aircraft);
        all
    };
    // The other one is there too, without a name
    let there = aircraft().await;
    assert!(there.contains(&named) && there.len() == 2);
    assert!(there.iter().any(|one| one.name.is_none()));
    // By the name its log gives it too
    let found = search(library, &text("df019")).await;
    assert_eq!(ids(&found), [mavic.id.as_str()]);
    let found = search(library, &text("bebe pro")).await;
    assert_eq!(ids(&found), [mavic.id.as_str()]);

    // A battery's flights are found by its name too
    let battery = mavic.batteries.iter().find_map(|b| b.serial.clone());
    let battery = battery.expect("the log tells its battery");
    let kind = EquipmentKind::Battery;
    let name = Some("Swollen");
    library.name_equipment(kind, &battery, name).await.unwrap();
    let found = search(library, &text("swollen")).await;
    assert_eq!(ids(&found), [mavic.id.as_str()]);
    let by_serial = Query {
        batteries: vec![battery],
        ..Query::default()
    };
    assert_eq!(ids(&search(library, &by_serial).await), [mavic.id]);

    call(None).await;
    let there = aircraft().await;
    assert!(there.len() == 2 && there.iter().all(|one| one.name.is_none()));
    assert!(search(library, &text("bebe")).await.is_empty());
}

pub async fn an_aircraft_without_a_serial_is_found_by_its_model(library: &dyn Library) {
    add(library, MAVIC).await;
    let unnumbered = add(library, "v8_mavic2enterprise.txt").await;
    let model = unnumbered.aircraft.model.clone().unwrap();
    assert_eq!(unnumbered.aircraft.serial, None);
    let of_it = Query {
        models: vec![model.clone()],
        ..Query::default()
    };
    assert_eq!(ids(&search(library, &of_it).await), [unnumbered.id]);
    let stats = library.stats(&of_it).await.unwrap();
    assert_eq!(stats.aircraft.len(), 1);
    assert_eq!(stats.aircraft[0].model, Some(model));
}

pub async fn the_revision_goes_up_at_each_change(library: &dyn Library) {
    let revision = async || library.info().await.unwrap().revision.unwrap();
    let mut last = revision().await;
    let mut went_up = async || {
        let now = revision().await;
        let up = now > last;
        last = now;
        up
    };
    let id = [add(library, MAVIC).await.id];
    assert!(went_up().await);
    all(library).await;
    add(library, MAVIC).await;
    assert!(!went_up().await, "nothing changed");
    library.edit(&id, &name("Harbour")).await.unwrap();
    assert!(went_up().await);
    let kind = EquipmentKind::Aircraft;
    library.name_equipment(kind, "1", Some("A")).await.unwrap();
    assert!(went_up().await);
    library.delete(&id).await.unwrap();
    assert!(went_up().await);
    if !library.info().await.unwrap().has.trash {
        return;
    }
    library.restore(&id).await.unwrap();
    assert!(went_up().await);
    library.delete(&id).await.unwrap();
    library.purge(&id).await.unwrap();
    assert!(went_up().await);
}
