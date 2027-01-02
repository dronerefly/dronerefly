use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use dronerefly_library::series::{fixture, log};
use dronerefly_library::{Edit, FlightRow, Form, Library, NewFlight, Page, Query, TagEdit};
use jiff::civil::date;
use pollster::block_on;
use tempfile::TempDir;

use super::*;
use crate::Folder;

fn opening() -> Opening {
    Opening {
        computer: "This one".into(),
        take: false,
        readers: Readers::default(),
    }
}

/// A new library, in a folder of the test
fn library() -> (TempDir, LocalLibrary) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("My flights");
    let library = LocalLibrary::create(&root, "My flights", &opening()).unwrap();
    (folder, library)
}

fn open(root: &Path) -> Result<LocalLibrary> {
    LocalLibrary::open(root, &opening())
}

dronerefly_library::library_series!({
    let (folder, library) = library();
    (folder, library.library().clone())
});

fn add(library: &LocalLibrary, name: &str) -> String {
    let added = block_on(library.library().add(log(name))).unwrap();
    added.row().id.clone()
}

fn call(library: &LocalLibrary, id: &str, name: &str) {
    let mut edit = Edit::default();
    edit.set.name = Some(name.into());
    block_on(library.library().edit(&[id.into()], &edit)).unwrap();
}

fn flights(library: &LocalLibrary) -> Vec<FlightRow> {
    let (query, page) = (Query::default(), Page::default());
    let page = library.library().flights(&query, &page);
    block_on(page).unwrap().flights
}

fn name_of(library: &LocalLibrary, id: &str) -> Option<String> {
    block_on(library.library().detail(id)).unwrap().row.name
}

/// All the files of a folder, hidden ones too
fn tree(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let path = path.strip_prefix(root).unwrap();
                files.push(path.to_str().unwrap().replace('\\', "/"));
            }
        }
    }
    files.sort();
    files
}

fn check(library: &LocalLibrary) -> crate::Check {
    block_on(library.library().check(&|_, _| true)).unwrap()
}

/// Nothing missing, damaged nor alone
fn assert_whole(library: &LocalLibrary) {
    let found = check(library);
    let whole = crate::Check {
        files: found.files,
        ..Default::default()
    };
    assert_eq!(found, whole);
}

#[test]
fn a_library_is_a_database_and_its_logs() {
    let (_folder, library) = library();
    let root = library.root().to_owned();
    let id = add(&library, "v11_spark.txt");
    call(&library, &id, "Harbour");
    assert!(library.size().unwrap() > 495_411);
    drop(library);
    let files = tree(&root);
    // One file for the database, once closed. The first change of a new library has no backup
    // before it, the second has
    assert_eq!(files.len(), 3);
    assert!(files[0].starts_with("backups/"));
    assert_eq!(files[1..], ["library.db", "logs/2019/v11_spark.txt"]);

    let library = open(&root).unwrap();
    assert_eq!(name_of(&library, &id).as_deref(), Some("Harbour"));
    drop(library);
    let made = LocalLibrary::create(&root, "Other", &opening());
    assert!(made.is_err(), "it isn't empty");
}

#[test]
fn one_program_opens_it_at_a_time() {
    let (_folder, library) = library();
    let root = library.root().to_owned();
    let clone = library.library().clone();
    drop(library);
    // As long as a part of the app uses it
    let here = LibraryError::InUse("This one".into());
    assert_eq!(open(&root).unwrap_err(), here);
    drop(clone);
    open(&root).unwrap();
}

#[test]
fn another_computer_is_told_who_has_it_open() {
    let (_folder, library) = library();
    let root = library.root().to_owned();
    drop(library);
    let write = |by: Option<&str>| {
        let db = Connection::open(root.join(DATABASE)).unwrap();
        db.execute("UPDATE library SET opened_by = ?1", [by])
            .unwrap();
    };
    let told = || {
        let db = Connection::open(root.join(DATABASE)).unwrap();
        let by = "SELECT opened_by FROM library";
        db.query_row(by, [], |row| row.get::<_, Option<String>>(0))
            .unwrap()
    };
    // Stopped here without closing it: nothing to say
    write(Some("This one"));
    drop(open(&root).unwrap());
    assert_eq!(told(), None);

    write(Some("The other"));
    let other = LibraryError::InUse("The other".into());
    assert_eq!(open(&root).unwrap_err(), other);
    assert_eq!(told().as_deref(), Some("The other"), "it still has it");
    let take = Opening {
        take: true,
        ..opening()
    };
    drop(LocalLibrary::open(&root, &take).unwrap());
    assert_eq!(told(), None);
}

// Windows keeps a folder whose files are open from being renamed
#[cfg(not(windows))]
#[test]
fn a_disk_taken_away_is_neither_an_empty_library_nor_missing_logs() {
    let (folder, library) = library();
    let root = library.root().to_owned();
    let id = add(&library, "v11_spark.txt");
    let away = folder.path().join("away");
    fs::rename(&root, &away).unwrap();
    let gone = |error: LibraryError| assert!(matches!(error, LibraryError::Unavailable(_)));
    gone(block_on(library.library().content(&id, Form::Log)).unwrap_err());
    gone(block_on(library.library().check(&|_, _| true)).unwrap_err());
    gone(block_on(library.library().add(log("v4.txt"))).unwrap_err());
    assert!(!root.exists(), "nothing is written in its place");
    drop(library);
    gone(open(&root).unwrap_err());
    fs::rename(&away, &root).unwrap();
    assert_eq!(flights(&open(&root).unwrap()).len(), 1);
}

#[test]
fn a_backup_is_made_before_the_first_change_of_a_day_and_seven_are_kept() {
    let (_folder, library) = library();
    let id = add(&library, "v11_spark.txt");
    let backups = Backups::of(library.root());
    let note = library.root().join("backups/mine.db");
    let make = |day| {
        call(&library, &id, &format!("Day {day}"));
        let made = |db: &Connection| backups.make(db, date(2026, 1, day));
        library.library().with_database(made).unwrap();
    };
    for day in 1..=9 {
        make(day);
        fs::write(&note, "not ours").unwrap();
    }
    // That of today, made by the first change, is the latest
    let days = library.backups().unwrap();
    assert_eq!(days.len(), 7);
    assert_eq!(days[1..], [9, 8, 7, 6, 5, 4].map(|day| date(2026, 1, day)));
    assert!(note.exists());

    // Whole, open nowhere, and as it was that day
    let (_, path) = &backups.list().unwrap()[1];
    let db = Connection::open(path).unwrap();
    let read = "SELECT f.name, l.opened_by FROM flights f, library l";
    let read = db.query_row(read, [], |row| Ok((row.get(0)?, row.get(1)?)));
    let (name, by): (String, Option<String>) = read.unwrap();
    assert_eq!((&*name, by), ("Day 9", None));

    // The second change of the day makes none
    let before = fs::read(&backups.list().unwrap()[0].1).unwrap();
    call(&library, &id, "Later");
    assert_eq!(fs::read(&backups.list().unwrap()[0].1).unwrap(), before);
}

#[test]
fn a_backup_that_fails_is_told_and_the_change_made() {
    let (_folder, library) = library();
    let id = add(&library, "v11_spark.txt");
    // A file where the folder should be
    fs::write(library.root().join("backups"), "").unwrap();
    call(&library, &id, "Harbour");
    assert_eq!(name_of(&library, &id).as_deref(), Some("Harbour"));
    assert!(library.backup_error().is_some());
    fs::remove_file(library.root().join("backups")).unwrap();
    call(&library, &id, "Harbour 2");
    assert_eq!(library.backup_error(), None);
    assert_eq!(library.backups().unwrap().len(), 1);
}

fn recover_now(root: &Path) -> Result<Recovered> {
    block_on(recover(root, "Found again", &opening(), &|_, _| true))
}

/// A library of two flights, named before the backup and after it, and closed
fn with_backup() -> (TempDir, PathBuf, [String; 2]) {
    let (folder, library) = library();
    let first = add(&library, "v11_spark.txt");
    call(&library, &first, "Before");
    let made = |db: &Connection| Backups::of(library.root()).make(db, date(2030, 1, 1));
    library.library().with_database(made).unwrap();
    let second = add(&library, "v8_mavicpro.txt");
    call(&library, &second, "After");
    let root = library.root().to_owned();
    (folder, root, [first, second])
}

#[test]
fn a_damaged_database_is_set_aside_for_its_last_backup_and_the_logs_since() {
    let (_folder, root, [first, second]) = with_backup();
    assert!(recover_now(&root).is_err(), "it isn't damaged");
    let broken = b"This is not a database. ".repeat(500);
    fs::write(root.join(DATABASE), &broken).unwrap();
    // What SQLite left beside must not reach the new one
    fs::write(root.join("library.db-journal"), "left").unwrap();
    fs::write(root.join("logs/note.txt"), "hello").unwrap();
    assert!(matches!(open(&root), Err(LibraryError::Damaged(_))));

    // Stopped before its end, it is still to be done
    let stop = &|_, _| false;
    let stopped = block_on(recover(&root, "", &opening(), stop));
    assert_eq!(stopped.unwrap_err(), LibraryError::Stopped);
    assert!(matches!(open(&root), Err(LibraryError::Damaged(_))));
    let done = recover_now(&root).unwrap();
    assert_eq!(done.backup, Some(date(2030, 1, 1)));
    assert_eq!(done.added, 1);
    assert_eq!(
        done.left,
        [("logs/note.txt".into(), LibraryError::UnknownFormat)]
    );
    assert_eq!(fs::read(done.set_aside.unwrap()).unwrap(), broken);
    let library = done.library;
    assert_eq!(name_of(&library, &first).as_deref(), Some("Before"));
    assert_eq!(name_of(&library, &second), None);
    let info = block_on(library.library().info()).unwrap();
    assert_eq!(info.name, "My flights");
    drop(library);
    assert_eq!(flights(&open(&root).unwrap()).len(), 2);
}

#[test]
fn a_page_damaged_inside_is_seen_at_the_opening() {
    let (_folder, root, _) = with_backup();
    let mut bytes = fs::read(root.join(DATABASE)).unwrap();
    // All but the first page, which has the tables
    for page in bytes.chunks_mut(4096).skip(1) {
        page[..64].fill(0xAB);
    }
    fs::write(root.join(DATABASE), bytes).unwrap();
    assert!(matches!(open(&root), Err(LibraryError::Damaged(_))));
    assert_eq!(flights(&recover_now(&root).unwrap().library).len(), 2);
}

#[test]
fn a_damaged_backup_is_passed_over_and_the_logs_are_enough() {
    let (_folder, root, [first, _]) = with_backup();
    fs::write(root.join("backups/2030-01-01.db"), "broken").unwrap();
    fs::remove_file(root.join(DATABASE)).unwrap();
    // Its logs are there: it is broken, not away
    assert!(matches!(open(&root), Err(LibraryError::Damaged(_))));
    let done = recover_now(&root).unwrap();
    assert!(done.backup.is_some_and(|day| day < date(2030, 1, 1)));
    assert_eq!(done.set_aside, None);
    assert_eq!(
        name_of(&done.library, &first),
        None,
        "that backup came before"
    );
    drop(done);

    fs::remove_dir_all(root.join("backups")).unwrap();
    fs::write(root.join(DATABASE), "").unwrap();
    let done = recover_now(&root).unwrap();
    assert_eq!((done.backup, done.added), (None, 2));
    let info = block_on(done.library.library().info()).unwrap();
    assert_eq!((&*info.name, info.count), ("Found again", Some(2)));
    assert_whole(&done.library);
}

#[test]
fn a_copy_is_a_whole_library_made_while_the_other_is_open() {
    let (folder, library) = library();
    let id = add(&library, "v11_spark.txt");
    call(&library, &id, "Harbour");
    let lost = add(&library, "v4.txt");
    let path = library.library().files().unwrap();
    let path = &path
        .iter()
        .find(|(flight, _)| *flight == lost)
        .unwrap()
        .1
        .path;
    fs::remove_file(library.root().join(path)).unwrap();
    fs::write(library.root().join("logs/of no flight.txt"), "a").unwrap();

    let to = folder.path().join("Copies/Mine");
    let copied = block_on(save_copy(&library, &to, &|_, _| true)).unwrap();
    // The log, that of no flight, and the backup
    assert_eq!(copied.files, 3);
    assert_eq!(copied.missing, [path.as_str()]);
    let copy = open(&to).unwrap();
    assert_eq!(name_of(&copy, &id).as_deref(), Some("Harbour"));
    let file = block_on(copy.library().content(&id, Form::Log)).unwrap();
    assert_eq!(file.bytes, fixture("v11_spark.txt"));

    assert!(block_on(save_copy(&library, &to, &|_, _| true)).is_err());
    let inside = library.root().join("logs/copy");
    assert!(block_on(save_copy(&library, &inside, &|_, _| true)).is_err());
    // Stopped, it is no library
    let half = folder.path().join("Half");
    let stopped = block_on(save_copy(&library, &half, &|done, _| done < 1));
    assert_eq!(stopped, Err(LibraryError::Stopped));
    assert!(open(&half).is_err());
}

#[test]
fn a_backup_is_brought_up_to_date() {
    let (folder, library) = library();
    let id = add(&library, "v11_spark.txt");
    let to = folder.path().join("Backup");
    let again = || block_on(back_up(library.library(), &to, &|_, _| true)).unwrap();
    let logs = |to: &Path| {
        let logs = tree(to).into_iter();
        logs.filter(|path| path != DATABASE).collect::<Vec<_>>()
    };
    let first = again();
    assert_eq!((first.files, first.copied), (1, 1));
    assert_eq!(first.bytes, fixture("v11_spark.txt").len() as u64);

    // Only what is new is copied, and the names follow
    call(&library, &id, "Harbour");
    assert_eq!(again().copied, 0);
    let other = add(&library, "v8.txt");
    let more = again();
    assert_eq!((more.files, more.copied), (2, 1));
    let copy = open(&to).unwrap();
    assert_eq!(name_of(&copy, &id).as_deref(), Some("Harbour"));
    assert!(block_on(copy.library().check(&|_, _| true))
        .unwrap()
        .missing
        .is_empty());
    // Not under the feet of the one who opened it
    assert!(block_on(back_up(library.library(), &to, &|_, _| true)).is_err());
    drop(copy);

    // What was erased for good goes, and another log may take its place
    let (_, file) = library.library().files().unwrap().remove(0);
    let gone = if file.path.contains("spark") {
        &id
    } else {
        &other
    };
    block_on(library.library().delete(std::slice::from_ref(gone))).unwrap();
    block_on(library.library().purge(std::slice::from_ref(gone))).unwrap();
    assert_eq!(again().files, 1);
    assert_eq!(logs(&to).len(), 1);

    // Without its database, what is there is read rather than copied; what changed is copied
    fs::remove_file(to.join(DATABASE)).unwrap();
    assert_eq!(again().copied, 0);
    fs::remove_file(to.join(DATABASE)).unwrap();
    let log = to.join(&logs(&to)[0]);
    let mut bytes = fs::read(&log).unwrap();
    bytes[0] ^= 1;
    fs::write(&log, &bytes).unwrap();
    assert_eq!(again().copied, 1);
    assert!(block_on(open(&to).unwrap().library().check(&|_, _| true))
        .unwrap()
        .damaged
        .is_empty());
}

#[test]
fn a_backup_that_stops_or_misses_a_log_tells_it() {
    let (folder, library) = library();
    let id = add(&library, "v11_spark.txt");
    let to = folder.path().join("Backup");
    block_on(back_up(library.library(), &to, &|_, _| true)).unwrap();
    call(&library, &id, "Harbour");
    add(&library, "v8.txt");
    // Stopped, it is still that of before
    let stopped = block_on(back_up(library.library(), &to, &|done, _| done < 1));
    assert_eq!(stopped, Err(LibraryError::Stopped));
    let copy = open(&to).unwrap();
    assert_eq!((flights(&copy).len(), name_of(&copy, &id)), (1, None));
    drop(copy);

    // The good log of the backup isn't replaced by a damaged one, and one never copied is told
    for (_, file) in library.library().files().unwrap() {
        fs::write(library.root().join(&file.path), "broken").unwrap();
    }
    fs::remove_dir_all(to.join("logs")).unwrap();
    let done = block_on(back_up(library.library(), &to, &|_, _| true)).unwrap();
    assert_eq!((done.files, done.copied, done.left.len()), (2, 0, 2));
    assert!(matches!(done.left[0].1, LibraryError::Damaged(_)));
    assert_eq!(flights(&open(&to).unwrap()).len(), 2);
}

#[test]
fn a_library_is_deleted_and_nothing_else() {
    let (folder, library) = library();
    add(&library, "v11_spark.txt");
    let root = library.root().to_owned();
    // Not while it is open
    let files = tree(&root);
    let refused = delete_library(&root, &opening());
    assert!(matches!(refused, Err(LibraryError::InUse(_))));
    assert_eq!(tree(&root), files);
    drop(library);
    delete_library(&root, &opening()).unwrap();
    assert!(!root.exists());

    // With something of the user's in its folder
    let root = folder.path().join("Shared");
    drop(LocalLibrary::create(&root, "Shared", &opening()).unwrap());
    fs::write(root.join("mine.txt"), "mine").unwrap();
    delete_library(&root, &opening()).unwrap();
    let left: Vec<_> = fs::read_dir(&root).unwrap().flatten().collect();
    assert_eq!(left.len(), 1);
    assert_eq!(fs::read(root.join("mine.txt")).unwrap(), b"mine");
    // Nor a folder that isn't a library
    assert!(delete_library(&root, &opening()).is_err());
    assert!(root.join("mine.txt").exists());
}

#[test]
fn a_library_is_moved_whole_on_its_disk_and_to_another() {
    let (folder, library) = library();
    let id = add(&library, "v11_spark.txt");
    call(&library, &id, "Harbour");
    let first = library.root().to_owned();
    let second = folder.path().join("Moved");
    let third = folder.path().join("Other disk/Flights");
    let go = |from: &Path, to: &Path| block_on(move_library(from, to, &opening(), &|_, _| true));
    assert!(matches!(go(&first, &second), Err(LibraryError::InUse(_))));
    drop(library);

    let files = tree(&first);
    let moved = go(&first, &second).unwrap();
    assert!(!first.exists());
    assert_eq!(name_of(&moved, &id).as_deref(), Some("Harbour"));
    drop(moved);
    assert_eq!(tree(&second), files);

    let opening = opening();
    let other = transfer::move_to_other_disk(&second, &third, &opening, &|_, _| true);
    let moved = block_on(other).unwrap();
    assert!(!second.exists());
    assert_eq!(name_of(&moved, &id).as_deref(), Some("Harbour"));
    assert_whole(&moved);
    drop(moved);
    assert_eq!(tree(&third), files);

    // Never over something else
    fs::create_dir(&second).unwrap();
    fs::write(second.join("mine.txt"), "").unwrap();
    assert!(go(&third, &second).is_err());
    assert_eq!(tree(&third), files);
}

#[test]
fn a_path_never_goes_out_of_the_folder() {
    let (_folder, library) = library();
    let disk = disk(library.root());
    for path in [
        "../out",
        "logs/../../out",
        "/etc/passwd",
        "",
        r"..\out",
        "C:out",
    ] {
        assert!(block_on(disk.write(path, b"")).is_err(), "{path}");
        assert!(block_on(disk.read(path)).is_err(), "{path}");
        assert!(block_on(disk.remove(path)).is_err(), "{path}");
    }
    let path = "logs/2026/Forêt [10-12-00].txt";
    block_on(disk.write(path, b"a")).unwrap();
    block_on(disk.write(path, b"b")).unwrap();
    fs::write(library.root().join("logs/2026/.DS_Store"), "").unwrap();
    let files = block_on(disk.list("logs/")).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].size, 1);
}

/// The program that [`stopped_at_any_time_it_loses_nothing`] kills: it adds, names, deletes and
/// erases flights without end, and tells what is done
#[test]
#[ignore = "run by another test"]
fn writes_until_killed() {
    let root = std::env::var_os("LIBRARY_ROOT").expect("run by another test");
    let library = open(Path::new(&root)).unwrap();
    let backups = Backups::of(library.root());
    let text = String::from_utf8(csv()).unwrap();
    for number in 0..i64::MAX {
        // Another flight each time
        let bytes = format!("{text}\n{}-{number}", std::process::id()).into_bytes();
        let added = library.library().add(NewFlight::new("same.csv", bytes));
        let id = block_on(added).unwrap().row().id.clone();
        println!("+ {id}");
        call(&library, &id, &format!("Name of {id}"));
        println!("= {id}");
        let tags = Edit {
            tags: TagEdit {
                add: vec!["roof".into()],
                remove: Vec::new(),
            },
            ..Edit::default()
        };
        block_on(library.library().edit(std::slice::from_ref(&id), &tags)).unwrap();
        let day = date(2020, 1, 1).saturating_add(jiff::Span::new().days(number));
        let made = |db: &Connection| backups.make(db, day);
        library.library().with_database(made).unwrap();
        if number % 3 == 2 {
            println!("- {id}");
            block_on(library.library().delete(std::slice::from_ref(&id))).unwrap();
            block_on(library.library().purge(&[id])).unwrap();
        }
    }
}

/// A small flight
fn csv() -> Vec<u8> {
    let mut text = String::from(
        "time(millisecond),datetime(utc),latitude,longitude,height_above_takeoff(meters)\n",
    );
    for second in 0..30 {
        let latitude = 45.0 + f64::from(second) * 1e-5;
        text += &format!(
            "{},2026-06-01 10:00:{second:02},{latitude},6.0,10\n",
            second * 1000
        );
    }
    text.into_bytes()
}

#[test]
fn stopped_at_any_time_it_loses_nothing() {
    let (_folder, library) = library();
    let root = library.root().to_owned();
    assert_eq!(flights(&library).len(), 0);
    drop(library);
    let (mut added, mut named, mut erased) = (Vec::new(), Vec::new(), Vec::new());
    // More times on a slow computer, which writes little before it is stopped
    for round in 0..40u64 {
        if round >= 12 && named.len() >= 12 {
            break;
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::writes_until_killed",
                "--ignored",
                "--nocapture",
            ])
            .env("LIBRARY_ROOT", &root)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        // Killed at another moment each time, once it writes
        let mut killer = None;
        let mut child = Some(child);
        for line in output.lines().map_while(Result::ok) {
            // The harness writes on the same line as the first one
            let line = line.rsplit("... ").next().unwrap_or_default();
            match line.split_once(' ') {
                Some(("+", id)) => added.push(id.to_owned()),
                Some(("=", id)) => named.push(id.to_owned()),
                Some(("-", id)) => erased.push(id.to_owned()),
                _ => continue,
            }
            if let Some(mut child) = child.take() {
                killer = Some(std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_micros(40_000 + round % 12 * 31_700));
                    child.kill().unwrap();
                    child.wait().unwrap();
                }));
            }
        }
        killer.expect("it wrote").join().unwrap();

        // Opened again: all that was said to be done is
        let library = open(&root).unwrap();
        let check = check(&library);
        assert_eq!(check.damaged, []);
        // Only that of a flight being erased, which stays in the trash to be erased again
        for file in check.missing {
            assert!(erased.contains(&file.flight), "{file:?}");
            block_on(library.library().purge(&[file.flight])).unwrap();
        }
        // At most the log being added, which importing it again takes
        assert!(
            check.unknown.len() <= round as usize + 1,
            "{:?}",
            check.unknown
        );
        for id in added.iter().filter(|id| !erased.contains(id)) {
            let flight = block_on(library.library().detail(id)).unwrap().row;
            if named.contains(id) {
                assert_eq!(flight.name, Some(format!("Name of {id}")));
            }
        }
        let partial = |file: &String| file.contains("partial");
        assert_eq!(tree(&root).iter().filter(|file| partial(file)).count(), 0);
        for (_, backup) in Backups::of(&root).list().unwrap() {
            check_database(&Connection::open(backup).unwrap()).unwrap();
        }
    }
    let count = named.len();
    assert!(count >= 12, "{count} flights are too few to tell");
}

/// On a small disk of its own, 6 MB: `OTHER_DISK=/Volumes/… cargo test -p dronerefly-library-local
/// -- --ignored other_disk`
#[test]
#[ignore = "needs another disk"]
fn on_another_disk_and_a_full_one() {
    let disk = PathBuf::from(std::env::var_os("OTHER_DISK").expect("OTHER_DISK is set"));
    let (_folder, library) = library();
    let id = add(&library, "v11_spark.txt");
    call(&library, &id, "Harbour");
    let from = library.root().to_owned();
    drop(library);
    let other = tempfile::tempdir_in(disk).unwrap();
    let to = other.path().join("Flights");
    let library = block_on(move_library(&from, &to, &opening(), &|_, _| true)).unwrap();
    assert!(!from.exists());
    assert_eq!(name_of(&library, &id).as_deref(), Some("Harbour"));

    // Until nothing more can be written
    let ballast = other.path().join("ballast");
    let mut file = fs::File::create(&ballast).unwrap();
    while std::io::Write::write_all(&mut file, &[1; 65_536]).is_ok() {}
    drop(file);
    let full = block_on(library.library().add(log("v8.txt"))).err();
    assert_eq!(full, Some(LibraryError::Full));
    drop(library);
    let library = open(&to).unwrap();
    assert_eq!(name_of(&library, &id).as_deref(), Some("Harbour"));
    let check = check(&library);
    assert_eq!((check.missing, check.damaged), (vec![], vec![]));
    assert_eq!((check.files, check.unknown.len()), (1, 0));
    // And it goes on once there is room
    fs::remove_file(&ballast).unwrap();
    call(&library, &id, "Harbour 2");
    add(&library, "v4.txt");
}
