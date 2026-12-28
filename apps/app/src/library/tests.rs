use std::path::Path;
use std::time::{Duration, Instant};

use dronerefly_flight_views::{Palettes, Theme, Units};
use dronerefly_library::Readers;
use dronerefly_library_local::{MemoryFolder, StoredLibrary};
use tempfile::TempDir;

use super::on_disk::{is_library, For, FIRST};
use super::places::Place;
use super::*;

pub fn fixture(name: &str) -> PathBuf {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    fixtures.join(name)
}

pub fn ctx() -> egui::Context {
    let ctx = egui::Context::default();
    dronerefly_flight_views::internal::theme::apply(&ctx, &Palettes::default(), Theme::Dark);
    ctx
}

/// Waits for what was asked, and what that asked in turn
pub fn settle(libraries: &mut Libraries) {
    let started = Instant::now();
    loop {
        libraries.logic();
        let asks = libraries.shelf().is_some_and(|shelf| shelf.changed);
        if !libraries.is_busy() && !asks {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "still busy");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The texts drawn
pub fn texts(ctx: &egui::Context, draw: impl FnMut(&mut egui::Ui)) -> Vec<String> {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1000.0));
    let input = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, draw);
    output.textures_delta.clear();
    let mut texts = Vec::new();
    for shape in &output.shapes {
        collect(&shape.shape, &mut texts);
    }
    texts
}

/// Draws a frame, and gives the texts in it
pub fn draw(
    ctx: &egui::Context,
    libraries: &mut Libraries,
    events: Vec<egui::Event>,
) -> Vec<String> {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1000.0));
    let input = egui::RawInput {
        screen_rect: Some(screen),
        events,
        ..Default::default()
    };
    let look = Look {
        units: Units::Metric,
        hide_serials: false,
    };
    let mut actions = Vec::new();
    let mut output = ctx.run_ui(input, |ui| {
        ui.horizontal(|ui| libraries.bar(ui));
        actions = super::ui(libraries, look, ui);
        actions.extend(libraries.over(ui.ctx()));
    });
    output.textures_delta.clear();
    for action in actions {
        libraries.act(action);
    }
    let mut texts = Vec::new();
    for shape in &output.shapes {
        collect(&shape.shape, &mut texts);
    }
    texts
}

fn collect(shape: &egui::Shape, texts: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(text) => texts.push(text.galley.text().to_owned()),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, texts)),
        _ => {}
    }
}

fn key(key: egui::Key) -> Vec<egui::Event> {
    vec![egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]
}

/// A library in a new folder, with these logs
fn with(ctx: &egui::Context, logs: &[&str]) -> (TempDir, Libraries) {
    let folder = tempfile::tempdir().unwrap();
    let mut libraries = Libraries::only(ctx, folder.path().join("Flights"));
    settle(&mut libraries);
    libraries.import(logs.iter().map(|name| fixture(name)));
    settle(&mut libraries);
    (folder, libraries)
}

#[test]
fn the_size_follows_what_is_added() {
    let ctx = ctx();
    let (_folder, mut libraries) = with(&ctx, &["v11_spark.txt"]);
    let measure = |libraries: &mut Libraries| {
        assert!(!libraries.settings.measured);
        libraries.act(FolderAction::Measure);
        settle(libraries);
        assert!(libraries.settings.measured);
        libraries.settings.size.unwrap()
    };
    let before = measure(&mut libraries);
    let log = fixture("v8_mavicpro.txt");
    let more = std::fs::metadata(&log).unwrap().len();
    libraries.import(vec![log]);
    settle(&mut libraries);
    assert!(measure(&mut libraries) >= before + more);
}

pub fn ids(libraries: &Libraries) -> Vec<String> {
    let rows = &libraries.shelf().unwrap().rows;
    rows.iter().map(|row| row.flight.id.clone()).collect()
}

#[test]
fn a_limited_library_shows_only_what_it_can() {
    let ctx = ctx();
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let folder = MemoryFolder::default();
    let stored = StoredLibrary::create(db, folder, "Club", Readers::default()).unwrap();
    for name in ["v8_mavicpro.txt", "v11_spark.txt"] {
        let source = pollster::block_on(files::read(fixture(name))).unwrap();
        let flight = dronerefly_library::NewFlight::new(source.name, source.bytes);
        let id = pollster::block_on(stored.add(flight))
            .unwrap()
            .row()
            .id
            .clone();
        let mut edit = Edit::default();
        edit.tags.add = vec!["survey".into()];
        pollster::block_on(stored.edit(&[id], &edit)).unwrap();
    }
    let shown = |has: Vec<String>, can: Vec<String>| {
        let place = Place {
            name: "Club".into(),
            ..Place::default()
        };
        let kept = Kept {
            places: vec![place],
            // Only where the library has totals
            view: LibraryView::Overview,
            ..Kept::default()
        };
        let mut libraries = Libraries::closed(&ctx, kept);
        let library = limited::Limited {
            of: Arc::new(stored.clone()),
            has: has.into(),
            can: can.into(),
        };
        let handle = Handle::new(library);
        libraries.state = State::Open(Box::new(Shelf::new(0, handle)));
        libraries.refresh();
        settle(&mut libraries);
        let first = ids(&libraries)[0].clone();
        libraries.shelf_mut().unwrap().choose(&first);
        settle(&mut libraries);
        draw(&ctx, &mut libraries, Vec::new());
        let texts = draw(&ctx, &mut libraries, Vec::new());
        // The key that deletes does nothing without the right to
        draw(&ctx, &mut libraries, key(egui::Key::Delete));
        settle(&mut libraries);
        (texts, ids(&libraries).len(), libraries.confirm.is_some())
    };
    let words = |all: &[&str]| {
        all.iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>()
    };
    let optional = [
        "Import",
        "Trash",
        "Tags",
        "Notes",
        "Color",
        "Aircraft",
        "Batteries",
    ];
    let has = |texts: &[String], word: &str| texts.iter().any(|text| text == word);

    let every = words(&[
        "search",
        "names",
        "tags",
        "notes",
        "colors",
        "dates",
        "equipment",
        "trash",
    ]);
    let all = words(&["add", "edit", "delete", "purge"]);
    let (texts, left, asked) = shown(every, all.clone());
    for word in optional {
        assert!(has(&texts, word), "{word} in {texts:?}");
    }
    // To the trash, without a question
    assert_eq!((left, asked), (1, false));

    let (texts, left, asked) = shown(Vec::new(), Vec::new());
    for word in optional.iter().filter(|word| **word != "Aircraft") {
        assert!(!has(&texts, word), "{word} in {texts:?}");
    }
    assert!(!texts.iter().any(|text| text.starts_with("Search")));
    assert!(has(&texts, "Open the flight") && has(&texts, "All flights"));
    // Every library finds the flights of a time
    assert!(has(&texts, "FILTERS") && has(&texts, "Any date"));
    assert_eq!((left, asked), (1, false));

    // Without a trash, a deletion is for good: it is confirmed first
    let (_, left, asked) = shown(Vec::new(), all);
    assert_eq!((left, asked), (1, true));
}

#[test]
fn the_overview_is_of_the_flights_that_fit() {
    let ctx = ctx();
    let logs = ["v8_mavicpro.txt", "v11_spark.txt", "v8_phantom3.txt"];
    let (_folder, mut libraries) = with(&ctx, &logs);
    // Not asked until it is on the screen
    assert!(libraries.shelf().unwrap().stats.is_none());
    libraries.show(LibraryView::Overview);
    settle(&mut libraries);
    draw(&ctx, &mut libraries, Vec::new());
    let texts = draw(&ctx, &mut libraries, Vec::new());
    let shows = |texts: &[String], text: &str| texts.iter().any(|shown| shown.contains(text));
    for text in ["Air time", "Mavic Pro", "Spark", "Longest", "Feb"] {
        assert!(shows(&texts, text), "{text}: {texts:?}");
    }
    let stats = libraries.shelf().unwrap().stats.as_ref().unwrap();
    assert_eq!((stats.total.flights, stats.total.without_time), (3, 0));
    let mean = (stats.total.time / 3.0 / 60.0).round();
    assert!(shows(&texts, &format!("avg {mean} min")));
    assert!(!shows(&texts, "No flight chosen"));
    // The keys of the list do nothing on what isn't seen
    let first = ids(&libraries)[0].clone();
    libraries.shelf_mut().unwrap().choose(&first);
    draw(&ctx, &mut libraries, key(egui::Key::Delete));
    settle(&mut libraries);
    assert_eq!(ids(&libraries).len(), 3);

    // A record opens, though the list doesn't have it
    let shelf = libraries.shelf_mut().unwrap();
    let records = &shelf.stats.as_ref().unwrap().records;
    let longest = records.longest.as_ref().unwrap().id.clone();
    shelf.found(
        Found {
            rows: Vec::new(),
            total: Some(0),
            next: None,
        },
        false,
    );
    libraries.asked.clear();
    libraries.act(Action::Open(longest.clone()));
    assert!(matches!(&libraries.asked[..], [Asked::Open(_, row)] if row.id == longest));

    let shelf = libraries.shelf_mut().unwrap();
    shelf.period = shelf::Period::Month(2018, 2);
    shelf.filter();
    settle(&mut libraries);
    let stats = libraries.shelf().unwrap().stats.as_ref().unwrap();
    assert_eq!(stats.total.flights, 1);
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(shows(&texts, "February 2018") && shows(&texts, "1 of 3 flights"));
    assert!(!shows(&texts, "avg"));

    // The trash is always a list
    let shelf = libraries.shelf_mut().unwrap();
    shelf.clear_filters();
    shelf.query.trash = true;
    settle(&mut libraries);
    assert!(shows(
        &draw(&ctx, &mut libraries, Vec::new()),
        "The trash is empty"
    ));
}

#[test]
fn an_edge_is_dragged_and_put_back_by_a_double_click() {
    let ctx = ctx();
    let (_folder, mut libraries) = with(&ctx, &["v8_mavicpro.txt"]);
    draw(&ctx, &mut libraries, Vec::new());
    let before = libraries.kept.widths;
    // As wide as the window of `draw`
    let room = 1400.0;
    let (left, _) = before.library(room);
    let edge = egui::pos2(left, 600.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let to = edge + egui::vec2(60.0, 0.0);
    libraries.asked.clear();
    let moves = [
        vec![egui::Event::PointerMoved(edge)],
        vec![button(edge, true)],
        vec![egui::Event::PointerMoved(to)],
        vec![button(to, false)],
        Vec::new(),
    ];
    for events in moves {
        draw(&ctx, &mut libraries, events);
    }
    assert_eq!(libraries.kept.widths.library(room).0, left + 60.0);
    let saved = |asked: &Asked| matches!(asked, Asked::Save);
    assert!(libraries.asked.iter().any(saved));

    // The clicks of the drag are too old to count
    std::thread::sleep(Duration::from_millis(400));
    for pressed in [true, false, true, false] {
        draw(&ctx, &mut libraries, vec![button(to, pressed)]);
    }
    assert_eq!(libraries.kept.widths, before);
}

#[test]
fn a_date_typed_is_kept_when_its_log_tells_none() {
    let ctx = ctx();
    let (_folder, mut libraries) = with(&ctx, &["v8_mavicpro.txt"]);
    let shelf = libraries.shelf_mut().unwrap();
    let id = shelf.rows[0].flight.id.clone();
    shelf.choose(&id);
    draw(&ctx, &mut libraries, Vec::new());
    let shown = |texts: Vec<String>, word: &str| texts.iter().any(|text| text == word);
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(!shown(texts, "Set the date"));

    // As a log without its date
    let shelf = libraries.shelf_mut().unwrap();
    shelf.rows[0].flight.start = None;
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(shown(texts, "Set the date"));

    // Something that isn't a date is told, and kept to be put right
    let dating = |text: &str| {
        let mut dating = shelf::Dating::new(&id, String::new());
        dating.text = text.into();
        dating
    };
    libraries.shelf_mut().unwrap().dating = Some(dating("yesterday"));
    draw(&ctx, &mut libraries, Vec::new());
    draw(&ctx, &mut libraries, Vec::new());
    draw(&ctx, &mut libraries, key(egui::Key::Enter));
    draw(&ctx, &mut libraries, Vec::new());
    let dating_now = &libraries.shelf().unwrap().dating;
    assert!(dating_now.as_ref().is_some_and(|dating| dating.wrong));

    // A click on a day of the calendar writes it, and the field is still there
    libraries.shelf_mut().unwrap().dating = Some(dating("2024-04-02 16:03"));
    for _ in 0..3 {
        draw(&ctx, &mut libraries, Vec::new());
    }
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(shown(texts, "April 2024"));
    let typed = |libraries: &Libraries| {
        let dating = libraries.shelf().unwrap().dating.as_ref();
        dating.map(|dating| dating.text.clone())
    };
    let place = libraries.shelf().unwrap().dating.as_ref().unwrap();
    let place = place.calendar.place.unwrap();
    // Monday the 1st is the first of the days, under the month and the names
    let monday = place.left_top() + egui::vec2(3.0 + 15.0, 3.0 + 30.0 + 20.0 + 13.0);
    let to = monday + egui::vec2(5.0 * 30.0, 26.0);
    let click = |libraries: &mut Libraries, pos: egui::Pos2| {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(&ctx, libraries, vec![egui::Event::PointerMoved(pos)]);
        draw(&ctx, libraries, vec![button(true)]);
        draw(&ctx, libraries, vec![button(false)]);
        draw(&ctx, libraries, Vec::new());
    };
    click(&mut libraries, to);
    assert_eq!(typed(&libraries).as_deref(), Some("2024-04-13 16:03"));
    // The hours, the first of them, then the last of the minutes
    let foot = place.bottom() - 3.0 - 17.0;
    click(&mut libraries, egui::pos2(place.left() + 3.0 + 66.0, foot));
    click(&mut libraries, place.left_top() + egui::vec2(20.0, 45.0));
    assert_eq!(typed(&libraries).as_deref(), Some("2024-04-13 00:03"));
    click(
        &mut libraries,
        egui::pos2(place.right() - 25.0, foot - 40.0),
    );
    assert_eq!(typed(&libraries).as_deref(), Some("2024-04-13 00:55"));
    // Done keeps it
    click(&mut libraries, egui::pos2(place.right() - 30.0, foot));
    draw(&ctx, &mut libraries, Vec::new());
    assert_eq!(typed(&libraries), None);

    libraries.shelf_mut().unwrap().dating = Some(dating("2024-04-02"));
    for _ in 0..3 {
        draw(&ctx, &mut libraries, Vec::new());
    }
    draw(&ctx, &mut libraries, key(egui::Key::Escape));
    draw(&ctx, &mut libraries, Vec::new());
    assert_eq!(typed(&libraries), None);

    assert!(dating("yesterday").change().is_err());
    assert_eq!(dating("").change(), Ok(None));
    let edit = dating("2024-04-13 16:03").change().unwrap().unwrap();
    assert!(edit.set.start.unwrap().starts_with("2024-04-13T16:03:00"));
}

#[test]
fn a_battery_is_named_and_shows_its_flights() {
    let ctx = ctx();
    let (_folder, mut libraries) = with(&ctx, &["v8_mavicpro.txt", "v11_spark.txt"]);
    let serial = "093AE5F032041B";
    let battery = dronerefly_library::EquipmentKind::Battery;
    draw(&ctx, &mut libraries, Vec::new());
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(texts.iter().any(|text| text == serial), "{texts:?}");

    libraries.act(Action::Name(battery, serial.into(), "Pack A".into()));
    settle(&mut libraries);
    let shelf = libraries.shelf_mut().unwrap();
    shelf.query.batteries.push(serial.into());
    shelf.filter();
    settle(&mut libraries);
    assert_eq!(ids(&libraries).len(), 1);
    let texts = draw(&ctx, &mut libraries, Vec::new());
    // At the left, over the list and in the panel or not
    let named = texts.iter().filter(|text| *text == "Pack A").count();
    assert!(named >= 2, "{texts:?}");
    assert!(texts.iter().any(|text| text == "Clear"));
    let shelf = libraries.shelf_mut().unwrap();
    shelf.untick();
    settle(&mut libraries);
    assert_eq!(ids(&libraries).len(), 2);
}

#[test]
fn logs_are_added_once_and_come_back_from_the_trash() {
    let ctx = ctx();
    let logs = ["v8_mavicpro.txt", "v14_mini4pro.txt", "README.md"];
    let (_folder, mut libraries) = with(&ctx, &logs);
    let report = libraries.report.take().unwrap();
    assert_eq!((report.added, report.waiting.len()), (1, 1));
    assert_eq!(report.refused[0].0, "README.md");

    libraries.import(vec![fixture("v8_mavicpro.txt")]);
    settle(&mut libraries);
    assert_eq!(libraries.report.take().unwrap().already_there, 1);
    // The one flight of an import is chosen
    let chosen = libraries.shelf().unwrap().chosen_ids();
    assert_eq!(chosen.len(), 1);

    libraries.asked.clear();
    libraries.act(Action::Delete(chosen.clone()));
    settle(&mut libraries);
    assert_eq!(ids(&libraries).len(), 1);
    assert_eq!(libraries.shelf().unwrap().facts.trash, 1);
    let undo = libraries.asked.iter().find_map(|asked| match asked {
        Asked::Trashed(ids) => Some(ids.clone()),
        _ => None,
    });
    libraries.act(Action::Restore(undo.unwrap()));
    settle(&mut libraries);
    assert_eq!(ids(&libraries).len(), 2);
}

#[test]
fn a_name_being_typed_is_kept_when_the_app_ends() {
    let ctx = ctx();
    let (folder, mut libraries) = with(&ctx, &["v8_mavicpro.txt"]);
    settle(&mut libraries);
    libraries.shelf_mut().unwrap().draft.name = "Harbour".into();
    libraries.end();
    drop(libraries);
    let mut libraries = Libraries::only(&ctx, folder.path().join("Flights"));
    settle(&mut libraries);
    assert_eq!(libraries.shelf().unwrap().rows[0].title(), "Harbour");
}

#[test]
fn a_library_moves_and_is_found_where_it_went() {
    let ctx = ctx();
    let (folder, mut libraries) = with(&ctx, &["v8_mavicpro.txt"]);
    let elsewhere = folder.path().join("Disk");
    std::fs::create_dir(&elsewhere).unwrap();
    libraries.folder(For::Move, elsewhere.clone());
    // Where it goes is kept before it leaves
    assert!(libraries.kept.places[0].moving_to.is_some());
    assert!(libraries
        .asked
        .iter()
        .any(|asked| matches!(asked, Asked::Save)));
    settle(&mut libraries);
    let moved = elsewhere.join(FIRST);
    assert_eq!(libraries.kept.places[0].path, moved);
    assert_eq!(libraries.kept.places[0].moving_to, None);
    assert_eq!(ids(&libraries).len(), 1);
    libraries.end();
    drop(libraries);

    // The app stopped once it had moved, before that was kept
    let mut libraries = Libraries::only(&ctx, moved.clone());
    settle(&mut libraries);
    libraries.kept.places[0].path = folder.path().join("Flights");
    libraries.kept.places[0].moving_to = Some(moved.clone());
    libraries.act(Action::Retry);
    settle(&mut libraries);
    assert_eq!(libraries.kept.places[0].path, moved);
    assert!(libraries.shelf().is_some());
}

#[test]
fn libraries_are_made_switched_and_taken_off_the_list() {
    let ctx = ctx();
    let (folder, mut libraries) = with(&ctx, &["v8_mavicpro.txt"]);
    libraries.create("Club: 2026", Some(folder.path().to_owned()));
    settle(&mut libraries);
    assert_eq!(libraries.name(), "Club: 2026");
    let made = libraries.kept.places[1].path.clone();
    assert!(made.ends_with("Club- 2026"));
    assert!(ids(&libraries).is_empty());

    libraries.act(Action::Switch(0));
    settle(&mut libraries);
    assert_eq!(ids(&libraries).len(), 1);
    libraries.act(FolderAction::Unlink(1));
    assert_eq!(libraries.kept.places.len(), 2);
    let confirm = libraries.confirm.take().unwrap();
    libraries.confirmed(confirm.yes);
    settle(&mut libraries);
    assert_eq!(libraries.kept.places.len(), 1);
    assert!(is_library(&made));

    // Its folder again
    libraries.folder(For::Opening, made);
    settle(&mut libraries);
    assert_eq!(
        (libraries.kept.current, libraries.name()),
        (1, "Club: 2026")
    );
    // Not one: nothing changes but a message
    libraries.folder(For::Opening, folder.path().to_owned());
    assert_eq!(libraries.kept.places.len(), 2);
}

#[test]
fn a_library_is_deleted_once_confirmed() {
    let ctx = ctx();
    let (folder, mut libraries) = with(&ctx, &["v8_mavicpro.txt"]);
    let first = libraries.kept.places[0].path.clone();
    libraries.create("Club", Some(folder.path().to_owned()));
    settle(&mut libraries);
    let club = libraries.kept.places[1].path.clone();
    libraries.act(Action::Switch(0));
    settle(&mut libraries);
    libraries.act(FolderAction::DeleteLibrary);
    let confirm = libraries.confirm.take().unwrap();
    assert!(confirm.text.starts_with("Its flight, with its log"));
    settle(&mut libraries);
    assert!(is_library(&first));

    // Another one is open since: nothing is deleted
    libraries.act(Action::Switch(1));
    settle(&mut libraries);
    libraries.confirmed(confirm.yes.clone());
    settle(&mut libraries);
    assert!(is_library(&first) && is_library(&club));

    libraries.act(Action::Switch(0));
    settle(&mut libraries);
    libraries.confirmed(confirm.yes);
    settle(&mut libraries);
    assert!(!first.exists() && is_library(&club));
    assert_eq!(libraries.kept.places.len(), 1);
    assert_eq!(libraries.name(), "Club");
    assert!(libraries.shelf().is_some());
}

#[test]
fn the_only_library_leaves_its_place_to_a_new_one() {
    let ctx = ctx();
    let (folder, mut libraries) = with(&ctx, &["v8_mavicpro.txt"]);
    let first = libraries.kept.places[0].path.clone();
    let go = |libraries: &mut Libraries, action| {
        libraries.act(action);
        let confirm = libraries.confirm.take().unwrap();
        assert!(confirm.text.contains("A new empty library"));
        libraries.confirmed(confirm.yes);
        settle(libraries);
        assert_eq!(libraries.kept.places.len(), 1);
        assert_eq!(libraries.name(), FIRST);
        assert!(ids(libraries).is_empty());
        libraries.kept.places[0].path.clone()
    };
    let second = go(&mut libraries, FolderAction::Unlink(0));
    assert_eq!(second, folder.path().join(FIRST));
    assert!(is_library(&first));
    // Beside the one that is still there, then in the place of the one that isn't any more
    let third = go(&mut libraries, FolderAction::Unlink(0));
    assert_eq!(third, folder.path().join(format!("{FIRST} 2")));
    assert_eq!(go(&mut libraries, FolderAction::DeleteLibrary), third);
    assert!(is_library(&second));
}

#[test]
fn a_log_that_is_opened_is_added_once() {
    let ctx = ctx();
    let folder = tempfile::tempdir().unwrap();
    let mut libraries = Libraries::only(&ctx, folder.path().join("Club"));
    assert_eq!(libraries.takes(), Takes::Soon);
    // Files given before it is open wait for it
    libraries.import(vec![fixture("v11_spark.txt")]);
    settle(&mut libraries);
    assert_eq!(ids(&libraries).len(), 1);

    let log = pollster::block_on(files::read(fixture("v8_mavicpro.txt"))).unwrap();
    for (load, told) in [(1, 1), (2, 0)] {
        libraries.asked.clear();
        libraries.add(load, log.clone());
        settle(&mut libraries);
        assert_eq!(ids(&libraries).len(), 2);
        let toasts = (libraries.asked.iter()).filter(|asked| matches!(asked, Asked::Toast(..)));
        assert_eq!(toasts.count(), told);
        let added = libraries.asked.iter().find_map(|asked| match asked {
            Asked::Added(id, serial, _, row) => Some((*id, *serial, row.id.clone())),
            _ => None,
        });
        let (id, serial, flight) = added.unwrap();
        assert_eq!((id, serial), (load, libraries.serial()));
        assert_eq!(libraries.shelf().unwrap().chosen_ids(), [flight]);
    }

    libraries.asked.clear();
    let other = Source {
        name: "notes.txt".into(),
        bytes: b"not a log".to_vec(),
    };
    libraries.add(3, other);
    settle(&mut libraries);
    let refused = |asked: &Asked| matches!(asked, Asked::Refused(3, Failed::UnknownFormat(_)));
    assert!(libraries.asked.iter().any(refused));
    assert_eq!(ids(&libraries).len(), 2);
}

#[test]
fn a_damaged_library_is_repaired() {
    let ctx = ctx();
    let (folder, mut libraries) = with(&ctx, &["v8_mavicpro.txt", "v11_spark.txt"]);
    libraries.end();
    drop(libraries);
    let path = folder.path().join("Flights");
    #[expect(clippy::disallowed_methods, reason = "damages the file of a test")]
    std::fs::write(path.join("library.db"), [7; 9000]).unwrap();
    let mut libraries = Libraries::only(&ctx, path);
    settle(&mut libraries);
    let damaged = |state: &State| matches!(state, State::Closed(LibraryError::Damaged(_), _));
    assert!(damaged(&libraries.state));
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(texts.iter().any(|text| text == "Repair the library"));
    libraries.act(FolderAction::Repair);
    settle(&mut libraries);
    assert_eq!(ids(&libraries).len(), 2);
}

/// `cargo test --release -p dronerefly-app ten_thousand -- --ignored --nocapture`
#[test]
#[ignore = "a measure, in release"]
fn ten_thousand_flights_scroll() {
    let ctx = ctx();
    let logs = [
        "v8_mavicpro.txt",
        "v11_spark.txt",
        "v8.txt",
        "v11_mavic2enterprise.txt",
    ];
    let (folder, mut libraries) = with(&ctx, &logs);
    libraries.end();
    drop(libraries);
    let path = folder.path().join("Flights");
    let db = rusqlite::Connection::open(path.join("library.db")).unwrap();
    db.execute_batch(
        "CREATE TEMP TABLE n AS WITH RECURSIVE n(i) AS
             (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2499) SELECT i FROM n;
         INSERT INTO flights (key, id, added_at, name)
             SELECT f.key + 4 * i, f.id || i, f.added_at + i, 'Flight ' || i FROM flights f, n;
         INSERT INTO readings SELECT r.flight + 4 * i, importer, state, error,
             start - 36000000 * i, utc_offset, duration, air_time, distance, max_distance,
             max_height, max_speed, photos, videos, warnings, latitude, longitude, place,
             model, serial, 'flight ' || i || char(10) || text, NULL FROM readings r, n;
         INSERT INTO tracks SELECT flight + 4 * i, points FROM tracks, n;
         INSERT INTO tags SELECT key, 'tag ' || (key % 50) FROM flights;",
    )
    .unwrap();
    drop(db);
    let time = |what: &str, started: Instant| println!("{what}: {:?}", started.elapsed());
    let started = Instant::now();
    let mut libraries = Libraries::only(&ctx, path);
    settle(&mut libraries);
    time("opened", started);
    assert_eq!(libraries.shelf().unwrap().total, 10_000);
    draw(&ctx, &mut libraries, Vec::new());

    // Down the whole list, a screen or more a frame
    let mut slowest = Duration::ZERO;
    let mut missing = 0;
    let down = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -3000.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    let over = egui::Event::PointerMoved(egui::pos2(600.0, 500.0));
    let started = Instant::now();
    for _ in 0..240 {
        let frame = Instant::now();
        libraries.logic();
        let texts = draw(&ctx, &mut libraries, vec![over.clone(), down.clone()]);
        slowest = slowest.max(frame.elapsed());
        missing += usize::from(!texts.iter().any(|text| text.starts_with("Flight ")));
        std::thread::sleep(Duration::from_millis(16).saturating_sub(frame.elapsed()));
    }
    time("scrolled", started);
    println!("slowest frame: {slowest:?}, frames without flights: {missing}");
    println!("flights there: {}", libraries.shelf().unwrap().rows.len());
    assert!(slowest < Duration::from_millis(16));

    for text in ["flight 24", "nowhere", ""] {
        let started = Instant::now();
        let shelf = libraries.shelf_mut().unwrap();
        shelf.query.text = text.into();
        shelf.filter();
        settle(&mut libraries);
        time(&format!("searched {text:?}"), started);
    }
}

#[test]
fn the_player_has_the_flights_of_the_library_and_a_way_back() {
    let ctx = ctx();
    let (_folder, mut libraries) = with(&ctx, &["v8_mavicpro.txt", "v11_spark.txt"]);
    let shelf = libraries.shelf_mut().unwrap();
    let open = shelf.rows[0].flight.id.clone();
    let serial = shelf.rows[0].flight.aircraft.serial.clone().unwrap();
    shelf.query.aircraft = vec![serial];
    shelf.filter();
    settle(&mut libraries);

    let look = Look {
        units: Units::Metric,
        hide_serials: false,
    };
    let frame = |libraries: &mut Libraries, events| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(300.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(input, |ui| {
            actions = folded(libraries, look, Some(&open), ui);
        });
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect(&shape.shape, &mut texts);
        }
        for action in actions {
            libraries.act(action);
        }
        texts
    };
    let click = |libraries: &mut Libraries, at: egui::Pos2| {
        frame(libraries, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let click = egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(libraries, vec![click]);
        }
    };
    // Those filtered, and by what
    let texts = frame(&mut libraries, Vec::new());
    let has = |text: &str| texts.iter().any(|t| t == text);
    assert!(has("My flights") && has("Spark"), "{texts:?}");

    libraries.asked.clear();
    click(&mut libraries, egui::pos2(60.0, 24.0));
    assert!(matches!(libraries.asked[..], [Asked::ShowLibrary]));
    libraries.shown = false;
    libraries.back_from(Some(&open));
    assert!(libraries.shown);
    let shelf = libraries.shelf().unwrap();
    assert_eq!(shelf.chosen_ids(), std::slice::from_ref(&open));
    assert_eq!(shelf.query.aircraft.len(), 1);
}

#[test]
fn the_map_shows_the_flights_that_fit_and_a_click_chooses_one() {
    let ctx = ctx();
    let logs = ["v8_mavicpro.txt", "v11_spark.txt", "v8_phantom3.txt"];
    let (_folder, mut libraries) = with(&ctx, &logs);
    libraries.show(LibraryView::Map);
    // Asked, then fitted to the flights, then asked for what is in view
    for _ in 0..4 {
        settle(&mut libraries);
        draw(&ctx, &mut libraries, Vec::new());
    }
    let texts = draw(&ctx, &mut libraries, Vec::new());
    let shows = |texts: &[String], text: &str| texts.iter().any(|shown| shown.contains(text));
    assert!(shows(&texts, "No flight chosen"), "{texts:?}");
    assert!(libraries
        .shelf()
        .unwrap()
        .views()
        .contains(&LibraryView::Map));

    // The flight of a place, though the list doesn't have it
    let flight = libraries.shelf().unwrap().rows[0].flight.clone();
    let shelf = libraries.shelf_mut().unwrap();
    let none = || Found {
        rows: Vec::new(),
        total: Some(0),
        next: None,
    };
    shelf.found(none(), false);
    let [lat, lon] = flight.takeoff.unwrap();
    let bounds = Bounds {
        south: lat,
        west: lon,
        north: lat,
        east: lon,
    };
    libraries.act(Action::Here(bounds, Some(flight.id.clone())));
    settle(&mut libraries);
    let shelf = libraries.shelf_mut().unwrap();
    assert_eq!(shelf.chosen_ids(), std::slice::from_ref(&flight.id));
    // It stays chosen while the list is asked again, and opens
    shelf.found(none(), false);
    assert_eq!(shelf.chosen_ids(), std::slice::from_ref(&flight.id));
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(shows(&texts, "Open the flight"), "{texts:?}");
    libraries.asked.clear();
    draw(&ctx, &mut libraries, key(egui::Key::Enter));
    let opens = |asked: &Asked| matches!(asked, Asked::Open(_, row) if row.id == flight.id);
    assert!(libraries.asked.iter().any(opens));

    // All those of a wider place are listed
    libraries.act(Action::Here(Bounds::WORLD, None));
    let shelf = libraries.shelf_mut().unwrap();
    shelf.chosen.clear();
    settle(&mut libraries);
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(shows(&texts, "3 flights here"), "{texts:?}");

    // Other filters leave the place, and the trash is a list
    let shelf = libraries.shelf_mut().unwrap();
    shelf.query.text = "nowhere".into();
    shelf.filter();
    settle(&mut libraries);
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(shows(&texts, "No flight found"), "{texts:?}");
    assert!(!shows(&texts, "flights here"), "{texts:?}");
    let shelf = libraries.shelf_mut().unwrap();
    shelf.query.trash = true;
    assert_eq!(shelf.view(LibraryView::Map), LibraryView::List);
}

#[test]
fn the_ways_to_add_a_library_are_in_a_menu_of_the_menu() {
    fn find(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(there) if there.galley.text() == text => {
                Some(there.visual_bounding_rect().center())
            }
            egui::Shape::Vec(all) => all.iter().find_map(|shape| find(shape, text)),
            _ => None,
        }
    }
    let ctx = ctx();
    let (_folder, mut libraries) = with(&ctx, &[]);
    let mut frame = |at: egui::Pos2, pressed: Option<bool>| {
        let mut events = vec![egui::Event::PointerMoved(at)];
        events.extend(pressed.map(|pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }));
        let size = egui::vec2(1400.0, 1000.0);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let look = Look {
            units: Units::Metric,
            hide_serials: false,
        };
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(input, |ui| actions = super::ui(&mut libraries, look, ui));
        output.textures_delta.clear();
        (output.shapes, actions)
    };
    let mut at = egui::Pos2::ZERO;
    let mut last = Vec::new();
    for label in ["My flights", "Add a library", "Connect to a server…"] {
        // Drawn some frames after what opens it
        let place = (0..20).find_map(|_| {
            let (shapes, _) = frame(at, None);
            shapes.iter().find_map(|shape| find(&shape.shape, label))
        });
        at = place.unwrap_or_else(|| panic!("no {label}"));
        for pressed in [None, None, Some(true), Some(false)] {
            last = frame(at, pressed).1;
        }
    }
    assert!(
        matches!(last[..], [Action::Server(ServerAction::Connect(None))]),
        "{last:?}"
    );
}

#[test]
fn an_empty_library_has_its_filters_and_its_trash() {
    let ctx = ctx();
    let (_folder, mut libraries) = with(&ctx, &[]);
    let texts = draw(&ctx, &mut libraries, Vec::new());
    for text in ["All flights", "Trash", "Import", "Choose logs"] {
        assert!(texts.iter().any(|one| one == text), "no {text}: {texts:?}");
    }
    libraries.shelf_mut().unwrap().query.trash = true;
    let texts = draw(&ctx, &mut libraries, Vec::new());
    assert!(texts.iter().all(|one| one != "Choose logs"), "{texts:?}");
}

#[test]
fn flights_become_files() {
    use super::export::{all, file, What};
    use dronerefly_flight_log::Format;
    use pollster::block_on;

    let ctx = ctx();
    let logs = ["v8_mavicpro.txt", "v11_spark.txt"];
    let (folder, libraries) = with(&ctx, &logs);
    let shelf = libraries.shelf().unwrap();
    let rows: Vec<_> = shelf.rows.iter().map(|row| row.flight.clone()).collect();
    let (handle, kept) = (shelf.handle.clone(), libraries.exports);
    for row in &rows {
        // The log as it was imported
        let (name, bytes) = block_on(file(&handle, row, What::Log, kept)).unwrap();
        assert!(logs.contains(&&*name), "{name}");
        let given = block_on(crate::platform::files::read(fixture(&name))).unwrap();
        assert!(bytes == given.bytes);
        for format in Format::ALL {
            let made = block_on(file(&handle, row, What::Format(format), kept));
            let (made, bytes) = made.unwrap();
            assert_eq!(made, format.file_name(&name));
            assert!(!bytes.is_empty());
        }
    }

    // Twice in one folder: the first files stay
    let to = folder.path().join("exports");
    std::fs::create_dir(&to).unwrap();
    for _ in 0..2 {
        let progress = super::Progress::new(&ctx);
        let what = What::Format(Format::Gpx);
        let made = all(
            handle.clone(),
            rows.clone(),
            what,
            kept,
            to.clone(),
            progress,
        );
        let made = block_on(made);
        assert_eq!((made.done, made.failed.len(), made.stopped), (2, 0, false));
    }
    let mut names: Vec<_> = std::fs::read_dir(&to)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    let expected = [
        "v11_spark 2.gpx",
        "v11_spark.gpx",
        "v8_mavicpro 2.gpx",
        "v8_mavicpro.gpx",
    ];
    assert_eq!(names, expected);

    // A folder that is gone is told, and a stop is one
    let gone = folder.path().join("gone");
    let progress = super::Progress::new(&ctx);
    let made = block_on(all(
        handle.clone(),
        rows.clone(),
        What::Log,
        kept,
        gone,
        progress,
    ));
    assert_eq!((made.done, made.failed.len()), (0, 2));
    assert!(!made.told().1);
    let progress = super::Progress::new(&ctx);
    progress.stop();
    let made = block_on(all(handle, rows, What::Log, kept, to, progress));
    assert!(made.stopped && made.done == 0);
}

#[test]
fn a_name_is_safe_for_a_file() {
    use crate::platform::files::safe_name;

    assert_eq!(safe_name("../../a:b.txt", "flight"), "-..-a-b.txt");
    assert_eq!(safe_name("..", "flight"), "flight");
    assert_eq!(safe_name(" v8.txt", "flight"), "v8.txt");
}

#[test]
fn the_library_in_memory_keeps_what_is_opened_until_the_end() {
    let ctx = ctx();
    let mut libraries = Libraries::in_memory(&ctx, Kept::default());
    settle(&mut libraries);
    assert!(libraries.is_new());
    libraries.import(["v8_mavicpro.txt", "v11_spark.txt"].map(fixture));
    settle(&mut libraries);
    assert!(!libraries.is_new());
    assert_eq!(ids(&libraries).len(), 2);
    let shown = draw(&ctx, &mut libraries, Vec::new());
    for said in ["This session", "Cleared on close"] {
        assert!(shown.iter().any(|text| text == said), "{said}: {shown:?}");
    }
    // Its flights have the time of where they were
    let rows = &libraries.shelf().unwrap().rows;
    assert!(rows.iter().all(|row| row.flight.utc_offset.is_some()));

    // Opened again, it is the same
    libraries.act(Action::Switch(0));
    settle(&mut libraries);
    assert_eq!(ids(&libraries).len(), 2);

    // Without a trash nor anything to lose, a flight goes at once
    let first = ids(&libraries).remove(0);
    libraries.act(Action::Delete(vec![first.clone()]));
    assert!(libraries.confirm.is_none());
    settle(&mut libraries);
    assert_eq!(ids(&libraries).len(), 1);
    assert!(!ids(&libraries).contains(&first));

    // Another launch only finds how it was shown
    let kept = Kept {
        view: LibraryView::Map,
        ..libraries.kept.clone()
    };
    let mut again = Libraries::in_memory(&ctx, kept);
    settle(&mut again);
    assert!(again.is_new() && again.kept.view == LibraryView::Map);
    assert_eq!(again.kept.places.len(), 1);
}

#[test]
fn the_flights_show_in_memory_as_they_come() {
    let ctx = ctx();
    let mut libraries = Libraries::in_memory(&ctx, Kept::default());
    settle(&mut libraries);
    // One that is slow to come
    use pollster::block_on;
    let progress = Progress::new(&ctx);
    libraries.work = Some(Work {
        what: "Adding".into(),
        progress: progress.clone(),
        listed: 0,
    });
    assert!(!libraries.is_new());
    let handle = libraries.shelf().unwrap().handle.clone();
    let given = vec![fixture("v11_spark.txt").into()];
    block_on(work::import(handle, "This session".into(), given, progress));
    settle(&mut libraries);
    assert!(libraries.work.is_some());
    assert_eq!(ids(&libraries).len(), 1);
}

#[test]
fn a_second_flight_in_memory_opens_the_column() {
    let ctx = ctx();
    let open = |files: &[&str]| {
        let mut libraries = Libraries::in_memory(&ctx, Kept::default());
        for file in files {
            libraries.import([fixture(file)]);
            settle(&mut libraries);
        }
        libraries
    };
    let mut one = open(&["v11_spark.txt"]);
    assert!(!one.has_column());
    // What the user chooses stays
    one.act(Action::ToggleColumn);
    one.act(Action::ToggleColumn);
    one.import([fixture("v8_mavicpro.txt")]);
    settle(&mut one);
    assert!(!one.has_column());
    assert!(open(&["v11_spark.txt", "v8_mavicpro.txt"]).has_column());
}

#[test]
#[expect(clippy::disallowed_methods, reason = "makes the files of a test")]
fn a_full_session_tells_how_many_files_it_left() {
    let ctx = ctx();
    let mut libraries = Libraries::in_memory(&ctx, Kept::default());
    let folder = tempfile::tempdir().unwrap();
    let log = std::fs::read(fixture("v11_spark.txt")).unwrap();
    // Not the same files, for as many logs
    let files = (0..23).map(|n| {
        let path = folder.path().join(format!("{n:02}.txt"));
        std::fs::write(&path, [&log[..], &[n]].concat()).unwrap();
        path
    });
    libraries.import(files.collect::<Vec<_>>());
    settle(&mut libraries);
    let report = libraries.report.as_ref().unwrap();
    assert_eq!((report.flights.len(), report.left), (20, 3));
    assert!(report.full);
    // One by hand is told the same
    libraries.add(
        7,
        pollster::block_on(files::read(fixture("v8_mavicpro.txt"))).unwrap(),
    );
    settle(&mut libraries);
    let full = |asked: &Asked| matches!(asked, Asked::Refused(7, Failed::Other(why)) if why.starts_with("This session is full"));
    assert!(libraries.asked.iter().any(full));
}

#[test]
fn the_first_flight_that_can_plays_once() {
    let ctx = ctx();
    let mut libraries = Libraries::in_memory(&ctx, Kept::default());
    let missing = PathBuf::from("missing.txt");
    let files = [
        missing,
        fixture("v11_spark.txt"),
        fixture("v8_mavicpro.txt"),
    ];
    libraries.import_and_play(files.map(Given::from).into());
    settle(&mut libraries);
    let (_, row) = libraries.first_to_play().unwrap();
    assert_eq!(row.files[0].name.as_deref(), Some("v11_spark.txt"));
    assert!(libraries.first_to_play().is_none());
    // Another import only adds
    libraries.import([fixture("v11_spark.txt")]);
    settle(&mut libraries);
    assert!(libraries.first_to_play().is_none());
}

#[test]
fn the_list_stays_where_it_is_when_it_folds() {
    let ctx = ctx();
    let logs = ["v8_mavicpro.txt", "v11_spark.txt", "v8_phantom3.txt"];
    let (_folder, mut libraries) = with(&ctx, &logs);
    let look = Look {
        units: Units::Metric,
        hide_serials: false,
    };
    // Too low for them all
    let frame = |libraries: &mut Libraries, fold: bool, events| {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 200.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            match fold {
                true => folded(libraries, look, None, ui),
                false => super::ui(libraries, look, ui),
            };
        });
        output.textures_delta.clear();
    };
    frame(&mut libraries, false, Vec::new());
    let wheel = vec![
        egui::Event::PointerMoved(egui::pos2(600.0, 150.0)),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -50.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        },
    ];
    frame(&mut libraries, false, wheel);
    for _ in 0..30 {
        frame(&mut libraries, false, Vec::new());
    }
    let (_, scrolled) = libraries.shelf().unwrap().scroll;
    assert!(scrolled > 10.0, "{scrolled}");
    for fold in [true, true, false, false] {
        frame(&mut libraries, fold, Vec::new());
        assert_eq!(libraries.shelf().unwrap().scroll.1, scrolled);
    }
}

#[test]
fn the_title_bar_goes_back_to_the_library() {
    let ctx = ctx();
    let (_folder, libraries) = with(&ctx, &["v11_spark.txt"]);
    let pane = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
    let frame = |events| {
        let input = egui::RawInput {
            screen_rect: Some(pane),
            events,
            ..Default::default()
        };
        let mut asked = None;
        let mut output = ctx.run_ui(input, |ui| asked = title_button(&libraries, 1.0, ui));
        output.textures_delta.clear();
        asked
    };
    let at = egui::pos2(30.0, 12.0);
    let click = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(vec![egui::Event::PointerMoved(at)]);
    frame(vec![click(true)]);
    assert!(matches!(
        frame(vec![click(false)]),
        Some(Action::ShowLibrary)
    ));
}
