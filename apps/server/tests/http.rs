//! The server as its clients see it, through the network.

mod common;

use std::collections::BTreeSet;

use common::start;
use dronerefly_library::series::{fixture, keychains, log};
use dronerefly_library::{
    Added, Edit, EquipmentKind, Fields, FlightRow, FlightState, Form, Library, LibraryError,
    NewFlight, Page, Query, TagEdit, Was,
};
use dronerefly_library_remote::{KeptLibrary, RemoteLibrary};
use dronerefly_server::accounts::Role;
use dronerefly_server::{Settings, BASE};
use pollster::block_on;

const MAVIC: &str = "v8_mavicpro.txt";
const SPARK: &str = "v11_spark.txt";
const ENCRYPTED: &str = "v14_mini4pro.txt";

fn one(role: Role) -> [Option<Role>; 2] {
    [Some(role), None]
}

dronerefly_library::library_series!({
    let running = start(&[("anna", one(Role::Owner))], Settings::default());
    let library = running.library("anna");
    (running, library)
});

fn add(library: &dyn Library, name: &str) -> FlightRow {
    block_on(library.add(log(name))).unwrap().row().clone()
}

fn tagged(tag: &str) -> Edit {
    Edit {
        tags: TagEdit {
            add: vec![tag.into()],
            remove: Vec::new(),
        },
        ..Edit::default()
    }
}

fn row(library: &dyn Library, id: &str) -> FlightRow {
    block_on(library.detail(id)).unwrap().row
}

#[test]
fn several_clients_change_the_same_flights_at_once() {
    let people = ["anna", "ben", "chloe", "dan", "eli", "fay"];
    let all = people.map(|name| (name, one(Role::Owner)));
    let running = start(&all, Settings::default());
    let logs = [MAVIC, SPARK, "v4.txt", "v8.txt"];
    std::thread::scope(|scope| {
        for name in people {
            let library = running.library(name);
            scope.spawn(move || {
                // The same logs, sent by all together: each is one flight, and all are told so
                let ids = logs.map(|log| add(&library, log).id);
                for turn in 0..5 {
                    let tag = format!("{name} {turn}");
                    block_on(library.edit(&ids, &tagged(&tag))).unwrap();
                    block_on(library.flights(&Query::default(), &Page::default())).unwrap();
                }
            });
        }
    });
    let library = running.library("anna");
    let page = block_on(library.flights(&Query::default(), &Page::default())).unwrap();
    assert_eq!(page.total, Some(logs.len() as u64));
    for flight in &page.flights {
        // No change was lost
        assert_eq!(flight.tags.len(), people.len() * 5);
        // And it is of the one who came first
        let by = flight.added_by.as_deref().unwrap();
        assert!(people.contains(&by));
        assert_eq!(flight.own, by == "anna");
    }
    let info = block_on(library.info()).unwrap();
    assert_eq!(info.revision, Some((logs.len() + people.len() * 5) as u64));
}

#[test]
fn notes_written_by_two_people_at_once_are_not_lost() {
    let all = [("anna", one(Role::Owner)), ("ben", one(Role::Owner))];
    let running = start(&all, Settings::default());
    let (anna, ben) = (running.library("anna"), running.library("ben"));
    let id = [add(&anna, MAVIC).id];
    let write = |library: &RemoteLibrary, notes: &str| {
        let edit = Edit {
            set: Fields {
                notes: Some(notes.into()),
                ..Fields::default()
            },
            was: Some(Was {
                notes: String::new(),
            }),
            ..Edit::default()
        };
        block_on(library.edit(&id, &edit))
    };
    let before = block_on(ben.info()).unwrap().revision;
    write(&anna, "Windy\n— “été”").unwrap();
    // Ben learns that something changed, and by a refusal what it was
    assert!(block_on(ben.info()).unwrap().revision > before);
    let now = LibraryError::Conflict {
        notes: "Windy\n— “été”".into(),
    };
    assert_eq!(write(&ben, "Calm"), Err(now));
    assert_eq!(row(&ben, &id[0]).notes.as_deref(), Some("Windy\n— “été”"));
}

#[test]
fn nobody_does_more_than_they_can() {
    let people = [
        ("anna", one(Role::Owner)),
        ("ben", one(Role::Contributor)),
        ("chloe", one(Role::Reader)),
    ];
    let running = start(&people, Settings::default());
    let [anna, ben, chloe] = ["anna", "ben", "chloe"].map(|name| running.library(name));
    let of_anna = add(&anna, MAVIC);
    let of_ben = add(&ben, SPARK);
    assert_eq!(block_on(ben.info()).unwrap().can, Role::Contributor.can());

    // One's own flights only
    let forbidden = Err(LibraryError::Forbidden);
    let (hers, his) = ([of_anna.id.clone()], [of_ben.id.clone()]);
    let both = [of_ben.id.clone(), of_anna.id.clone()];
    block_on(ben.edit(&his, &tagged("mine"))).unwrap();
    assert_eq!(block_on(ben.edit(&hers, &tagged("mine"))), forbidden);
    assert_eq!(block_on(ben.edit(&both, &tagged("ours"))), forbidden);
    assert_eq!(row(&ben, &his[0]).tags, ["mine"]);
    assert_eq!(block_on(ben.delete(&both)), forbidden);
    block_on(ben.delete(&his)).unwrap();
    assert_eq!(block_on(ben.purge(&his)), forbidden);
    block_on(ben.restore(&his)).unwrap();

    // Reading only
    assert_eq!(row(&chloe, &hers[0]).name, None);
    assert!(!row(&chloe, &hers[0]).own);
    let file = block_on(chloe.content(&hers[0], Form::Log)).unwrap();
    assert_eq!(file.bytes, fixture(MAVIC));
    let added = block_on(chloe.add(log("v4.txt")));
    assert_eq!(added, Err(LibraryError::Forbidden));
    // Even one so large that it is refused before it is sent
    let large = NewFlight::new("large.txt", vec![0; 8 << 20]);
    let added = block_on(chloe.add(large));
    assert_eq!(added, Err(LibraryError::Forbidden));
    let kind = EquipmentKind::Aircraft;
    for refused in [
        block_on(chloe.edit(&hers, &tagged("a"))),
        block_on(chloe.delete(&hers)),
        block_on(chloe.restore(&hers)),
        block_on(chloe.purge(&hers)),
        block_on(chloe.name_equipment(kind, "1", Some("A"))),
        block_on(ben.name_equipment(kind, "1", Some("A"))),
    ] {
        assert_eq!(refused, forbidden);
    }
    assert_eq!(row(&anna, &hers[0]), of_anna);
}

#[test]
fn a_library_is_seen_by_its_members_only() {
    let people = [
        ("anna", [Some(Role::Owner), Some(Role::Owner)]),
        ("ben", [None, Some(Role::Owner)]),
        ("chloe", [None, None]),
    ];
    let running = start(&people, Settings::default());
    let names = |name: &str| -> BTreeSet<String> {
        let offered = block_on(running.remote(Some(running.token(name))).libraries()).unwrap();
        assert_eq!(offered.account.as_deref(), Some(name));
        let names = offered.libraries.into_iter().map(|one| one.info.name);
        names.collect()
    };
    assert_eq!(names("anna"), ["one", "two"].map(String::from).into());
    assert_eq!(names("ben"), ["two".to_owned()].into());
    assert!(names("chloe").is_empty());
    // Not even those who manage the server, unless they join it
    assert!(names("root").is_empty());

    let ask = |token: Option<&str>, path: &str| {
        let agent = ureq::Agent::config_builder().http_status_as_error(false);
        let agent = agent.build().new_agent();
        let mut asked = agent.get(format!("{}{BASE}{path}", running.address));
        if let Some(token) = token {
            asked = asked.header("Authorization", format!("Bearer {token}"));
        }
        let mut answer = asked.call().unwrap();
        let text = answer.body_mut().read_to_string().unwrap();
        (answer.status().as_u16(), text)
    };
    // One that isn't theirs is told as one that isn't there
    let id = &running
        .server
        .accounts
        .libraries_of(running.id("anna"))
        .unwrap();
    let id = id.iter().map(|(id, _)| id);
    let id = id.filter(|id| {
        running
            .server
            .accounts
            .role(id, running.id("ben"))
            .unwrap()
            .is_none()
    });
    let theirs = format!("/libraries/{}/flights", id.last().unwrap());
    let [anna, ben] = ["anna", "ben"].map(|name| running.token(name));
    let hidden = ask(Some(ben), &theirs);
    assert_eq!(hidden.0, 404);
    assert_eq!(hidden, ask(Some(ben), "/libraries/none/flights"));
    assert_eq!(ask(Some(anna), &theirs).0, 200);

    // Without a token, or with a wrong one, only what the service is
    for path in [theirs.as_str(), "/libraries"] {
        assert_eq!(ask(None, path).0, 401);
        assert_eq!(ask(Some("anna"), path).0, 401);
        assert_eq!(ask(Some(""), path).0, 401);
    }
    assert_eq!(ask(None, "/").0, 200);
    assert_eq!(ask(None, "").0, 200);
    let stranger = running.remote(None);
    assert_eq!(block_on(stranger.service()).unwrap().auth, ["oauth"]);
    let refused = block_on(stranger.libraries()).map(|_| ());
    assert_eq!(refused, Err(LibraryError::SignedOut));
    // A call it doesn't know, as of a client more recent
    let (status, body) = ask(Some(anna), "/holograms");
    assert_eq!(status, 404);
    assert!(body.contains("unsupported"), "{body}");
}

#[test]
fn an_encrypted_flight_opens_without_a_key() {
    let people = [("anna", one(Role::Owner)), ("chloe", one(Role::Reader))];
    let running = start(&people, Settings::default());
    let (anna, chloe) = (running.library("anna"), running.library("chloe"));
    let waiting = add(&anna, ENCRYPTED);
    assert_eq!(waiting.state, FlightState::Waiting);
    let refly = |id: &str| block_on(chloe.content(id, Form::Refly));
    assert_eq!(refly(&waiting.id).err(), Some(LibraryError::Unsupported));

    let complete = NewFlight {
        keychains: Some(keychains()),
        ..log(ENCRYPTED)
    };
    let ready = block_on(anna.add(complete)).unwrap().row().clone();
    let forms: Vec<Form> = ready.files.iter().map(|file| file.form).collect();
    assert_eq!(forms, [Form::Log, Form::Refly]);
    let file = refly(&ready.id).unwrap();
    assert_eq!(file.name, "v14_mini4pro.refly");
    let flight = dronerefly_flight_log::open(file.bytes, Default::default()).unwrap();
    assert_eq!(flight.meta.aircraft.model.as_deref(), Some("Mini 4 Pro"));
    assert_eq!(flight.meta.source.sha256, ready.sha256);
    // Its log doesn't tell its local time, the library found it
    assert!(ready.utc_offset.is_some());
    assert_eq!(flight.meta.utc_offset, ready.utc_offset);
}

#[test]
fn the_flight_file_of_a_log_is_made_once() {
    let running = start(&[("anna", one(Role::Owner))], Settings::default());
    let anna = running.library("anna");
    let flight = add(&anna, "v11_mavic2.txt");
    let refly = || block_on(anna.content(&flight.id, Form::Refly)).unwrap();
    let folder = running.folder().join("libraries/one/flights");
    let files = || -> Vec<_> {
        let files = std::fs::read_dir(&folder).unwrap();
        files.map(|file| file.unwrap().path()).collect()
    };
    let first = refly();
    let kept = files();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(std::fs::read(&kept[0]).unwrap(), first.bytes);

    // It is that one which is given
    std::fs::write(&kept[0], b"the one kept").unwrap();
    let again = refly();
    assert_eq!(again.bytes, b"the one kept");
    assert_eq!(again.name, first.name);

    // Made again once erased, and gone with its flight
    std::fs::remove_file(&kept[0]).unwrap();
    assert_eq!(refly().bytes, first.bytes);
    assert_eq!(files(), kept);
    let ids = [flight.id.clone()];
    block_on(anna.delete(&ids)).unwrap();
    block_on(anna.purge(&ids)).unwrap();
    assert!(files().is_empty());
}

#[test]
fn a_file_too_large_is_refused_and_a_strange_name_kept() {
    let settings = Settings {
        max_file: Some(2 << 20),
        ..Settings::default()
    };
    let running = start(&[("anna", one(Role::Owner))], settings);
    let library = running.library("anna");
    let limit = Some(2 << 20);
    // Refused by its length, then by what is received
    for size in [32 << 20, (2 << 20) + 1] {
        let large = NewFlight::new("large.txt", vec![b'a'; size]);
        let added = block_on(library.add(large));
        assert_eq!(added, Err(LibraryError::TooLarge { limit }));
    }

    let name = "Forêt \"du\" soir; a=b & 100%.txt";
    let flight = NewFlight::new(name, fixture(MAVIC));
    let Added::New(flight) = block_on(library.add(flight)).unwrap() else {
        panic!("it was there")
    };
    let kept = flight.files[0].name.clone().unwrap();
    assert!(
        kept.starts_with("Forêt ") && kept.ends_with("100%.txt"),
        "{kept}"
    );
    let file = block_on(library.content(&flight.id, Form::Log)).unwrap();
    assert_eq!((file.name, file.bytes), (kept, fixture(MAVIC)));
    // Nothing is left of what was received
    let incoming = std::fs::read_dir(running.folder().join("incoming"));
    assert_eq!(incoming.unwrap().count(), 0);
}

#[test]
fn a_server_that_is_gone_can_be_reached_later() {
    let running = start(&[("anna", one(Role::Owner))], Settings::default());
    let library = running.library("anna");
    drop(running);
    let gone = block_on(library.info());
    assert!(
        matches!(gone, Err(LibraryError::Unavailable(_))),
        "{gone:?}"
    );
}

#[test]
fn flights_are_found_by_who_added_them() {
    let people = [("anna", one(Role::Contributor)), ("ben", one(Role::Reader))];
    let running = start(&people, Settings::default());
    let anna = running.library("anna");
    add(&anna, MAVIC);
    let info = block_on(anna.info()).unwrap();
    assert!(info.has.people);
    let ben = running.library("ben");
    let there = block_on(ben.people()).unwrap();
    assert_eq!(there.len(), 1);
    assert_eq!((&*there[0].name, there[0].flights), ("anna", 1));
    let by = |name: &str| {
        let query = Query {
            people: vec![name.into()],
            ..Query::default()
        };
        block_on(ben.flights(&query, &Page::default()))
            .unwrap()
            .total
    };
    assert_eq!((by("anna"), by("ben")), (Some(1), Some(0)));
}

#[test]
fn what_was_seen_is_there_without_the_server() {
    let mut running = start(&[("anna", one(Role::Owner))], Settings::default());
    let folder = tempfile::tempdir().unwrap();
    let kept = folder.path().join("club");
    let library = KeptLibrary::new(running.library("anna"), kept.clone());
    let flight = add(&library, MAVIC);
    let (query, page) = (Query::default(), Page::default());
    let seen = block_on(library.flights(&query, &page)).unwrap();
    let log = block_on(library.content(&flight.id, Form::Log)).unwrap();
    let info = block_on(library.info()).unwrap();
    assert_eq!(library.away(), None);

    running.stop();
    assert_eq!(block_on(library.flights(&query, &page)).unwrap(), seen);
    assert!(library.away().unwrap().seen.is_some());
    assert_eq!(block_on(library.info()).unwrap(), info);
    let again = block_on(library.content(&flight.id, Form::Log)).unwrap();
    assert_eq!((again.name, again.bytes), (log.name, log.bytes));
    // What wasn't seen isn't made up, and nothing changes
    let unavailable = |error: LibraryError| matches!(error, LibraryError::Unavailable(_));
    assert!(unavailable(block_on(library.tags()).unwrap_err()));
    let changed = block_on(library.edit(&[flight.id], &tagged("sea")));
    assert!(unavailable(changed.unwrap_err()));
    assert!(dronerefly_library_remote::cache::size(&kept) > 0);
}

#[test]
fn what_was_kept_is_erased_when_the_access_ends() {
    let running = start(
        &[("anna", one(Role::Owner)), ("ben", one(Role::Owner))],
        Settings::default(),
    );
    let folder = tempfile::tempdir().unwrap();
    for (name, ended) in [
        ("anna", LibraryError::NoAccess),
        ("ben", LibraryError::SignedOut),
    ] {
        let kept = folder.path().join(name);
        let library = KeptLibrary::new(running.library(name), kept.clone());
        block_on(library.tags()).unwrap();
        assert!(kept.exists());
        match ended {
            LibraryError::NoAccess => {
                let id = block_on(library.info()).unwrap().id;
                let accounts = &running.server.accounts;
                accounts.set_role(&id, running.id(name), None).unwrap();
            }
            _ => block_on(running.remote(Some(running.token(name))).sign_out()).unwrap(),
        }
        assert_eq!(block_on(library.info()), Err(ended.clone()));
        assert!(!kept.exists());
        assert!(block_on(library.as_kept().tags()).is_err());
    }
}
