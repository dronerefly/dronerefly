//! The app and a server of its own, on this computer

use std::path::Path;

use dronerefly_library::Rights;
use dronerefly_library_remote::Remote;
use dronerefly_server::accounts::Role;
use dronerefly_server::Settings;
use pollster::block_on;

use super::places::Place;
use super::tests::{ctx, draw, fixture, ids, settle, texts};
use super::*;

#[path = "../../../server/tests/common/mod.rs"]
mod common;
use common::{start, Running};

const MAVIC: &str = "v8_mavicpro.txt";
const SPARK: &str = "v11_spark.txt";

/// The app of someone, signed in, with a library of this computer beside
fn app(ctx: &egui::Context, running: &Running, name: &str, folder: &Path) -> Libraries {
    let mut libraries = Libraries::only(ctx, folder.join("Mine"));
    settle(&mut libraries);
    libraries.servers.cache = Some(folder.join("cache"));
    signs_in(&mut libraries, running, name);
    libraries
}

/// As when the browser comes back
fn signs_in(libraries: &mut Libraries, running: &Running, name: &str) {
    let address = running.remote(None).address().to_owned();
    libraries.act(ServerAction::Connect(None));
    let remote = Remote::new(&address, Some(running.token(name).into())).unwrap();
    let offered = block_on(remote.libraries()).unwrap();
    let kept = libraries
        .servers
        .secrets
        .save(&address, running.token(name));
    libraries.signs_in_for_test(remote, offered, kept.err());
    settle(libraries);
}

fn info(libraries: &Libraries) -> &dronerefly_library::LibraryInfo {
    libraries.shelf().unwrap().facts.info.as_ref().unwrap()
}

/// Looks at what the others did, as it does at times
fn looks(libraries: &mut Libraries) {
    libraries.look();
    settle(libraries);
}

fn has(texts: &[String], part: &str) -> bool {
    texts.iter().any(|text| text.contains(part))
}

fn notes(text: &str, was: &str) -> Edit {
    let mut edit = Edit::default();
    edit.set.notes = Some(text.into());
    edit.was = Some(Was { notes: was.into() });
    edit
}

fn club(anna: Role, ben: Role) -> Running {
    let people = [("anna", [Some(anna), None]), ("ben", [Some(ben), None])];
    start(&people, Settings::default())
}

#[test]
fn two_people_share_a_library_and_its_notes() {
    let ctx = ctx();
    let running = club(Role::Owner, Role::Owner);
    let folders = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let mut anna = app(&ctx, &running, "anna", folders[0].path());
    let mut ben = app(&ctx, &running, "ben", folders[1].path());
    assert_eq!(anna.name(), "one");
    assert_eq!(anna.kept.places.len(), 2);
    assert_eq!(anna.server().unwrap().account.as_deref(), Some("anna"));

    anna.import(vec![fixture(MAVIC)]);
    settle(&mut anna);
    assert!(ids(&ben).is_empty());
    looks(&mut ben);
    let id = ids(&ben)[0].clone();
    assert_eq!(ids(&anna), std::slice::from_ref(&id));
    ben.import(vec![fixture(SPARK)]);
    settle(&mut ben);
    looks(&mut anna);
    let shelf = anna.shelf_mut().unwrap();
    assert_eq!(shelf.facts.people.len(), 2);
    shelf.query.people = vec!["ben".into()];
    shelf.filter();
    settle(&mut anna);
    assert_eq!(ids(&anna).len(), 1);
    let texts = draw(&ctx, &mut anna, Vec::new());
    assert!(has(&texts, "Added by ben"), "{texts:?}");
    anna.shelf_mut().unwrap().clear_filters();
    settle(&mut anna);

    // Both write from the same notes: the second one chooses, and nothing is lost
    anna.act(Action::Edit(vec![id.clone()], notes("Windy", "")));
    settle(&mut anna);
    ben.act(Action::Edit(vec![id.clone()], notes("New battery", "")));
    settle(&mut ben);
    draw(&ctx, &mut ben, Vec::new());
    let texts = draw(&ctx, &mut ben, Vec::new());
    for part in ["Someone changed these notes too", "Windy", "New battery"] {
        assert!(has(&texts, part), "{part}: {texts:?}");
    }
    assert_eq!(ben.clashes[0].keep, Keep::Both);
    ben.settle_clash(Keep::Both);
    settle(&mut ben);
    looks(&mut anna);
    let row = anna.shelf().unwrap().row(&id).unwrap();
    assert_eq!(row.flight.notes.as_deref(), Some("Windy\n\nNew battery"));
}

#[test]
fn a_library_is_there_without_its_server() {
    let ctx = ctx();
    let mut running = club(Role::Owner, Role::Reader);
    let folder = tempfile::tempdir().unwrap();
    let mut libraries = app(&ctx, &running, "anna", folder.path());
    libraries.import(vec![fixture(MAVIC)]);
    settle(&mut libraries);
    let id = ids(&libraries)[0].clone();

    // A change kept from before is sent as soon as the server answers
    let path = libraries.kept.places[1].path.clone();
    libraries.kept.unsent.push(Unsent {
        library: path,
        flights: vec![id.clone()],
        edit: notes("From the train", ""),
    });
    settle(&mut libraries);
    assert!(libraries.kept.unsent.is_empty());
    let row = libraries.shelf().unwrap().row(&id).unwrap();
    assert_eq!(row.flight.notes.as_deref(), Some("From the train"));

    running.stop();
    looks(&mut libraries);
    let shelf = libraries.shelf().unwrap();
    assert!(shelf.away().is_some_and(|away| away.seen.is_some()));
    assert_eq!(shelf.can(), Rights::default());
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(has(&texts, "This is the library as of today"), "{texts:?}");
    // From the start, as after a launch
    libraries.act(Action::Retry);
    settle(&mut libraries);
    assert_eq!(ids(&libraries), std::slice::from_ref(&id));
    // What was never asked is told so
    let shelf = libraries.shelf_mut().unwrap();
    shelf.query.text = "sea".into();
    shelf.filter();
    settle(&mut libraries);
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(has(&texts, "Not without the server"), "{texts:?}");

    // A change under way when it went is kept, and a log is asked where to go
    libraries.act(Action::Edit(vec![id], notes("Late", "From the train")));
    settle(&mut libraries);
    assert_eq!(libraries.kept.unsent.len(), 1);
    assert_eq!(libraries.takes(), Takes::No(Why::NotOpen));
    libraries.import(vec![fixture(SPARK)]);
    assert!(libraries.asks_where());
    libraries.chosen_where();
    settle(&mut libraries);
    assert_eq!((libraries.name(), ids(&libraries).len()), ("My flights", 1));
    assert_eq!(libraries.kept.places[1].instead, None);
}

#[test]
fn a_log_goes_elsewhere_when_a_library_is_read_only() {
    let ctx = ctx();
    let running = club(Role::Owner, Role::Reader);
    let folder = tempfile::tempdir().unwrap();
    let anna = running.library("anna");
    let log = |name: &str| block_on(files::read(fixture(name))).unwrap();
    let mavic = log(MAVIC);
    block_on(anna.add(NewFlight::new(mavic.name.clone(), mavic.bytes.clone()))).unwrap();
    let mut ben = app(&ctx, &running, "ben", folder.path());
    assert_eq!(ben.takes(), Takes::No(Why::ReadOnly));

    // One that is there plays from there
    ben.look_then_ask(1, mavic, Why::ReadOnly);
    settle(&mut ben);
    assert!(!ben.asks_where());
    let added = |asked: &Asked| matches!(asked, Asked::Added(1, ..));
    assert!(ben.asked.iter().any(added));

    ben.look_then_ask(2, log(SPARK), Why::ReadOnly);
    settle(&mut ben);
    assert!(ben
        .asked
        .iter()
        .any(|asked| matches!(asked, Asked::Waits(2, _))));
    draw(&ctx, &mut ben, Vec::new());
    let texts = draw(&ctx, &mut ben, Vec::new());
    assert!(has(&texts, "Do the same each time in one"), "{texts:?}");
    ben.chosen_where();
    settle(&mut ben);
    assert_eq!(ben.takes(), Takes::Now);
    // The next time, it isn't asked
    ben.act(Action::Switch(1));
    settle(&mut ben);
    ben.import(vec![fixture(SPARK)]);
    settle(&mut ben);
    assert!(!ben.asks_where());
    assert_eq!((ben.kept.current, ids(&ben).len()), (0, 1));
}

#[test]
fn what_a_server_gave_goes_with_the_access() {
    let ctx = ctx();
    let running = club(Role::Owner, Role::Owner);
    let folder = tempfile::tempdir().unwrap();
    let mut libraries = app(&ctx, &running, "anna", folder.path());
    let kept = libraries.kept.places[1].path.clone();
    assert!(kept.exists());
    libraries.act(ServerAction::ClearKept);
    settle(&mut libraries);
    assert!(!kept.exists() && libraries.shelf().is_some());
    looks(&mut libraries);

    libraries.act(ServerAction::SignOut);
    settle(&mut libraries);
    assert!(!kept.exists());
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(has(&texts, "You are signed out of 127.0.0.1"), "{texts:?}");
    assert!(block_on(running.remote(Some(running.token("anna"))).libraries()).is_err());

    // Someone else signs in on the same computer, then loses the library
    signs_in(&mut libraries, &running, "ben");
    assert_eq!(libraries.kept.places.len(), 2);
    assert_eq!(libraries.server().unwrap().account.as_deref(), Some("ben"));
    let id = info(&libraries).id.clone();
    let accounts = &running.server.accounts;
    accounts.set_role(&id, running.id("ben"), None).unwrap();
    looks(&mut libraries);
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(
        has(&texts, "You no longer have access to “one”"),
        "{texts:?}"
    );
    assert!(!kept.exists());
    libraries.act(ServerAction::Forget);
    settle(&mut libraries);
    assert_eq!(libraries.kept.places.len(), 1);
    assert!(libraries.shelf().is_some());
}

#[test]
fn a_server_is_removed_with_its_libraries() {
    let ctx = ctx();
    let running = club(Role::Owner, Role::Owner);
    let folder = tempfile::tempdir().unwrap();
    let mut libraries = app(&ctx, &running, "anna", folder.path());
    libraries.act(ServerAction::RemoveServer);
    let confirm = libraries.confirm.take().unwrap();
    libraries.confirmed(confirm.yes);
    settle(&mut libraries);
    assert!(libraries.kept.servers.is_empty());
    assert_eq!(
        (libraries.kept.places.len(), libraries.kept.current),
        (1, 0)
    );
    assert!(libraries.shelf().is_some());
    assert!(libraries.server().is_none());
}

#[test]
fn a_wrong_address_is_told_and_what_was_typed_stays() {
    let ctx = ctx();
    let folder = tempfile::tempdir().unwrap();
    let mut libraries = Libraries::only(&ctx, folder.path().join("Mine"));
    settle(&mut libraries);
    // A port that nothing listens to
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = port.local_addr().unwrap().to_string();
    drop(port);
    libraries.act(ServerAction::Connect(Some(address.clone())));
    settle(&mut libraries);
    let connect = libraries.servers.connect.as_ref().unwrap();
    assert_eq!(connect.typed, address);
    assert!(connect
        .error
        .as_ref()
        .unwrap()
        .starts_with("No DroneRefly server"));
    draw(&ctx, &mut libraries, Vec::new());
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(has(&texts, "Connect to a server"), "{texts:?}");
}

/// The web app of a server. Its cookie is a token here: only a browser has one.
/// What is said without any library
fn nothing(ctx: &egui::Context, libraries: &Libraries) -> Vec<String> {
    texts(ctx, |ui| {
        super::nothing(libraries, ui);
    })
}

fn own(ctx: &egui::Context, running: &Running, name: &str, kept: Kept) -> Libraries {
    let remote = running.remote(Some(running.token(name)));
    let mut libraries = Libraries::of_own_server(ctx, kept, remote, "Alpine Club".into());
    libraries.servers.cache = Some(running.folder().join("seen"));
    libraries
}

#[test]
fn the_app_of_a_server_opens_on_its_library() {
    let ctx = ctx();
    let both = [Some(Role::Owner), Some(Role::Reader)];
    let people = [("anna", both), ("ben", [None, None])];
    let running = start(&people, Settings::default());
    let mut anna = own(&ctx, &running, "anna", Kept::default());
    // Nothing is said meanwhile
    assert!(matches!(anna.state, State::Opening) && !anna.any());
    settle(&mut anna);
    assert_eq!((anna.name(), anna.kept.places.len()), ("one", 2));
    let server = anna.server().unwrap().clone();
    assert!(anna.is_own(&server) && server.host == "Alpine Club");
    assert!(server.page.is_some() && server.manage.is_none());

    assert!(!has(&draw(&ctx, &mut anna, Vec::new()), "Read only"));

    // The last one in this browser the next time, but one that is gone
    anna.act(Action::Switch(1));
    settle(&mut anna);
    assert!(has(&draw(&ctx, &mut anna, Vec::new()), "Read only"));
    assert_eq!(anna.name(), "two");
    // Nor does a log go to the other one, that takes some
    assert!(anna.refuses_logs().is_some());
    anna.import(vec![PathBuf::from("a.txt")]);
    settle(&mut anna);
    assert!(!anna.asks_where() && anna.given.is_empty() && anna.name() == "two");
    let kept = anna.kept.clone();
    let mut again = own(&ctx, &running, "anna", kept.clone());
    settle(&mut again);
    assert_eq!((again.name(), again.kept.places.len()), ("two", 2));
    let two = info(&again).id.clone();
    let accounts = &running.server.accounts;
    accounts.set_role(&two, running.id("anna"), None).unwrap();
    let mut again = own(&ctx, &running, "anna", kept.clone());
    settle(&mut again);
    assert_eq!((again.name(), again.kept.places.len()), ("one", 1));

    // It has nothing else: what the browser kept of another server goes
    let mut mixed = kept.clone();
    mixed.places.insert(
        0,
        Place {
            in_memory: true,
            ..Place::default()
        },
    );
    mixed.current = 1;
    let mut again = own(&ctx, &running, "anna", mixed);
    settle(&mut again);
    assert_eq!((again.name(), again.kept.places.len()), ("one", 1));

    // What someone else didn't send isn't sent by the next one
    let mut other = kept;
    other.unsent.push(Unsent {
        library: other.places[0].path.clone(),
        flights: Vec::new(),
        edit: notes("Anna's", ""),
    });
    let mut ben = own(&ctx, &running, "ben", other);
    settle(&mut ben);
    assert!(ben.kept.unsent.is_empty());
    assert!(!ben.any() && ben.own_server().is_some());
    assert!(ben.refuses_logs().unwrap().contains("shared with you"));
    let texts = nothing(&ctx, &ben);
    assert!(
        has(&texts, "No library is shared with you yet"),
        "{texts:?}"
    );
    // Shared meanwhile, it opens
    let one = info(&again).id.clone();
    accounts
        .set_role(&one, running.id("ben"), Some(Role::Reader))
        .unwrap();
    ben.ask_own();
    settle(&mut ben);
    assert_eq!(ben.name(), "one");

    // A log goes nowhere, as none of them takes it
    assert!(ben.refuses_logs().unwrap().contains("not add any"));
    ben.import(vec![PathBuf::from("a.txt")]);
    settle(&mut ben);
    assert!(!ben.asks_where() && ben.given.is_empty());

    // Taken away, there is none again, nor a new one on this computer
    accounts.set_role(&one, running.id("ben"), None).unwrap();
    ben.ask_own();
    settle(&mut ben);
    assert!(!ben.any() && matches!(ben.state, State::Away));
}

#[test]
fn the_app_of_a_server_that_does_not_answer_says_so() {
    let ctx = ctx();
    let mut running = club(Role::Owner, Role::Owner);
    let mut anna = own(&ctx, &running, "anna", Kept::default());
    settle(&mut anna);
    let kept = anna.kept.clone();
    running.stop();
    let mut again = own(&ctx, &running, "anna", kept);
    settle(&mut again);
    let texts = draw(&ctx, &mut again, Vec::new());
    assert!(has(&texts, "Can't reach Alpine Club"), "{texts:?}");
    let mut first = own(&ctx, &running, "anna", Kept::default());
    settle(&mut first);
    assert!(!first.any());
    let texts = nothing(&ctx, &first);
    assert!(has(&texts, "Can't open the libraries of"), "{texts:?}");
    // Asked again
    first.act(Action::Retry);
    assert!(matches!(first.state, State::Opening));
    settle(&mut first);
    assert!(matches!(first.state, State::Closed(..)));
}

#[test]
fn a_phone_lists_the_flights_of_the_server() {
    let ctx = ctx();
    let mut running = club(Role::Owner, Role::Reader);
    let mut anna = own(&ctx, &running, "anna", Kept::default());
    settle(&mut anna);
    let phone = |libraries: &mut Libraries| {
        texts(&ctx, |ui| {
            on_a_phone(libraries, None, ui);
        })
    };
    let told = phone(&mut anna);
    assert!(
        has(&told, "one") && has(&told, "No flights yet"),
        "{told:?}"
    );
    anna.import(vec![fixture(MAVIC)]);
    settle(&mut anna);
    let title = anna.shelf().unwrap().rows[0].title();
    let told = phone(&mut anna);
    assert!(has(&told, &title), "{told:?}");

    // Without its server, they are there still, and it is said
    running.stop();
    looks(&mut anna);
    let told = phone(&mut anna);
    assert!(has(&told, "Can't reach") && has(&told, &title), "{told:?}");
}

#[test]
fn the_libraries_are_listed_by_their_names() {
    let running = start(
        &[("anna", [Some(Role::Owner), Some(Role::Reader)])],
        Settings::default(),
    );
    let folder = tempfile::tempdir().unwrap();
    let ctx = ctx();
    let mut libraries = app(&ctx, &running, "anna", folder.path());
    let listed = |libraries: &Libraries| {
        let all = bar::in_order(libraries).into_iter();
        let all = all.map(|(server, index, place)| {
            assert_eq!(libraries.kept.places[index].name, place.name);
            (server.is_some(), place.name.clone())
        });
        all.collect::<Vec<_>>()
    };
    for (place, name) in libraries
        .kept
        .places
        .iter_mut()
        .zip(["Mine", "two", "École"])
    {
        place.name = name.into();
    }
    for name in ["zoo", "Élan", "alps"] {
        libraries.kept.places.push(Place {
            path: folder.path().join(name),
            name: name.into(),
            ..Place::default()
        });
    }
    let here = ["alps", "Élan", "Mine", "zoo"].map(|name| (false, name.to_owned()));
    let there = ["École", "two"].map(|name| (true, name.to_owned()));
    assert_eq!(listed(&libraries), [&here[..], &there[..]].concat());
}
