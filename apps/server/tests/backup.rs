//! A backup made while the server runs, by the command as it asks for it, and put back.

mod common;

use std::fs;

use common::{start, Running};
use dronerefly_library::series::log;
use dronerefly_library::Library;
use dronerefly_library_local::Opening;
use dronerefly_server::accounts::Role;
use dronerefly_server::backup::Last;
use dronerefly_server::control::{answer, ask_backup};
use dronerefly_server::{Server, Settings};
use pollster::block_on;

fn club() -> Running {
    start(&[("anna", [Some(Role::Owner), None])], Settings::default())
}

fn opening() -> Opening {
    Opening {
        computer: "another".into(),
        take: false,
        readers: Default::default(),
    }
}

#[test]
fn a_backup_put_back_is_the_same_server() {
    let running = club();
    let anna = running.library("anna");
    block_on(anna.add(log("v11_spark.txt"))).unwrap();
    let place = tempfile::tempdir().unwrap();
    let to = place.path().join("backup");
    let data = running.folder();
    // Nobody to ask
    assert!(ask_backup(data, &to, None)
        .unwrap_err()
        .contains("no server is running"));
    let control = running.block_on(answer(&running.server, data)).unwrap();

    let first = ask_backup(data, &to, None).unwrap();
    assert_eq!((first.libraries, first.files, first.copied), (2, 1, 1));
    assert_eq!(first.problems, Vec::<String>::new());
    let last = Last::of(&running.server.accounts).unwrap();
    assert!(last.made.is_some() && last.failed.is_none());
    block_on(anna.add(log("v8.txt"))).unwrap();
    let second = ask_backup(data, &to, None).unwrap();
    assert_eq!((second.files, second.copied), (2, 1));
    let one = ask_backup(data, &to, Some("one")).unwrap();
    assert_eq!((one.libraries, one.copied), (1, 0));
    assert!(ask_backup(data, &to, Some("three")).is_err());

    #[cfg(unix)]
    for secret in [to.join("server.db"), data.join("running.json")] {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(secret).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    drop(control);
    assert!(!data.join("running.json").exists());

    // Put back: the same people, signed in, and the same flights
    let server = Server::open(&to, opening(), Settings::default()).unwrap();
    let (account, _) = server
        .accounts
        .of_token(running.token("anna"))
        .unwrap()
        .unwrap();
    assert_eq!(account.name, "anna");
    let libraries = server.accounts.libraries_of(&account.id).unwrap();
    assert_eq!((libraries.len(), &libraries[0].1), (1, &Role::Owner));
    let copy = to.join("libraries/one");
    drop(server);
    let copy = dronerefly_library_local::LocalLibrary::open(&copy, &opening()).unwrap();
    let info = block_on(copy.library().info()).unwrap();
    assert_eq!(info.count, Some(2));
    drop(copy);
    // It is a server now: nothing is written over it
    assert!(running.server.back_up(&to, None).is_err());
}

#[test]
fn a_backup_goes_nowhere_it_would_harm() {
    let (running, other) = (club(), club());
    let server = &running.server;
    let place = tempfile::tempdir().unwrap();
    // Itself, inside itself, another server, and the backup of another
    let to = place.path().join("backup");
    other.server.back_up(&to, None).unwrap();
    let before = fs::read(to.join("server.db")).unwrap();
    let data = running.folder();
    for wrong in [data, &data.join("libraries/new"), other.folder(), &to] {
        assert!(server.back_up(wrong, None).is_err(), "{}", wrong.display());
    }
    assert!(server.back_up("backup".as_ref(), None).is_err());
    assert!(!data.join("libraries/new").exists());
    assert_eq!(fs::read(to.join("server.db")).unwrap(), before);
    assert!(Last::of(&server.accounts).unwrap().failed.is_some());
}

#[test]
fn what_is_missing_is_told_and_the_rest_is_copied() {
    let running = club();
    let anna = running.library("anna");
    block_on(anna.add(log("v11_spark.txt"))).unwrap();
    let data = running.folder();
    fs::remove_dir_all(data.join("libraries/one/logs")).unwrap();
    // One that didn't open
    fs::create_dir_all(data.join("libraries/broken/backups")).unwrap();
    let place = tempfile::tempdir().unwrap();
    let report = running.server.back_up(place.path(), None).unwrap();
    assert_eq!((report.libraries, report.files, report.copied), (2, 1, 0));
    assert_eq!(report.problems.len(), 2, "{:?}", report.problems);
    assert!(place.path().join("server.db").exists());
    assert!(place.path().join("libraries/one/library.db").exists());
    assert!(Last::of(&running.server.accounts).unwrap().made.is_none());
    // Stopped, it says so
    running.server.stop();
    fs::remove_dir_all(place.path().join("libraries")).unwrap();
    assert!(running.server.back_up(place.path(), None).is_err());
}
