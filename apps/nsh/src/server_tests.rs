//! The app and a server of its own, on this computer.

use std::path::Path;

use dronerefly_library::Edit;
use dronerefly_library::wire::Asked;
use dronerefly_server::Settings;
use dronerefly_server::accounts::Role;
use nsh_testing::Headless;
use pollster::block_on;

use crate::app::tests::{WAIT, add, listed, open_row, start};

// Of another edition, which is written otherwise
#[rustfmt::skip]
#[path = "../../server/tests/common/mod.rs"]
mod common;
use common::{PASSWORD, Running};

const PHANTOM: &str = "Humacao, PR";

fn club(people: &[(&str, [Option<Role>; 2])]) -> Running {
    let name = Some("Flying club".to_owned());
    common::start(
        people,
        Settings {
            name,
            ..Settings::default()
        },
    )
}

/// What the browser is told to go to next
fn next(answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Option<String> {
    let answer = answer.unwrap();
    let to = answer.headers().get("Location")?;
    Some(to.to_str().unwrap().to_owned())
}

/// In the browser, someone signs in on the page the app opened, and answers
fn answers(running: &Running, page: &str, name: &str, answer: &str) {
    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .new_agent();
    let sign_in = next(agent.get(page).call()).unwrap();
    let asked = Asked::of(sign_in.split_once('?').unwrap().1);
    let form = [
        ("name", name),
        ("password", PASSWORD),
        ("next", asked.get("next").unwrap()),
    ];
    let sent = agent
        .post(format!("{}/sign-in", running.address))
        .header("Origin", &running.address)
        .send_form(form)
        .unwrap();
    let cookie = sent.headers().get("Set-Cookie").unwrap().to_str().unwrap();
    let cookie = cookie.split(';').next().unwrap().to_owned();
    let path = sent.headers().get("Location").unwrap().to_str().unwrap();
    let back = next(
        agent
            .post(format!("{}{path}", running.address))
            .header("Origin", &running.address)
            .header("Cookie", cookie)
            .send_form([("answer", answer)]),
    );
    agent.get(back.unwrap()).call().unwrap();
}

fn asks(app: &mut Headless, running: &Running) {
    app.press("label:Library").unwrap();
    app.press("label:Connect to a server").unwrap();
    app.wait_for("role:dialog[Connect to a server]").unwrap();
    app.type_text("id:server", &running.address).unwrap();
    app.press("role:dialog >> label:Connect").unwrap();
}

/// Goes through the browser, whose page the app opens
fn signs_in(app: &mut Headless, running: &Running, name: &str) {
    app.wait_for("text:Waiting for the browser…").unwrap();
    let page = app.screen().opened_urls().last().unwrap().clone();
    answers(running, &page, name, "yes");
}

/// The app of someone, signed in
fn app(data: &Path, running: &Running, name: &str) -> Headless {
    let mut app = start(Some(data));
    app.wait_for("Replay a flight").unwrap();
    asks(&mut app, running);
    signs_in(&mut app, running, name);
    app.wait_for("label:Library >> text:one").unwrap();
    app
}

#[test]
fn two_people_see_what_the_other_changes() {
    let running = club(&[
        ("anna", [Some(Role::Owner), None]),
        ("ben", [Some(Role::Owner), None]),
    ]);
    let data = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let mut anna = app(data[0].path(), &running, "anna");
    let mut ben = app(data[1].path(), &running, "ben");
    anna.wait_for("text:Add a flight").unwrap();
    add(&mut anna, &["v8_phantom3.txt"]);
    anna.wait_for("Flight states").unwrap();
    // The server is asked at times
    listed(&mut ben, &[PHANTOM]);
    // It is read from the server
    open_row(&mut ben, PHANTOM);
    ben.wait_for("Flight states").unwrap();
    ben.wait_for("text:Added by").unwrap();
    ben.wait_for("text:anna").unwrap();
    // Closed and opened, it is signed in and shows its flights
    drop(anna);
    let mut anna = start(Some(data[0].path()));
    anna.wait_for("label:Library >> text:one").unwrap();
    listed(&mut anna, &[PHANTOM]);
}

#[test]
fn without_its_server_a_library_is_looked_at_not_changed() {
    let mut running = club(&[("anna", [Some(Role::Owner), None])]);
    let data = tempfile::tempdir().unwrap();
    let mut anna = app(data.path(), &running, "anna");
    add(&mut anna, &["v8_phantom3.txt"]);
    listed(&mut anna, &[PHANTOM]);
    anna.wait_for("Flight states").unwrap();
    anna.right_click(&format!("id:list >> label:{PHANTOM}"))
        .unwrap();
    anna.wait_for("label:Rename").unwrap();
    anna.press_key("escape").unwrap();

    running.stop();
    anna.wait_for("id:offline").unwrap();
    anna.wait_for("text:Offline").unwrap();
    anna.right_click(&format!("id:list >> label:{PHANTOM}"))
        .unwrap();
    anna.wait_for("label:Export").unwrap();
    assert_eq!(anna.screen().count("label:Rename"), Ok(0));
    assert_eq!(anna.screen().count("label:Move to the trash"), Ok(0));
    anna.press_key("escape").unwrap();
    drop(anna);

    // It opens all the same, from what was kept
    let mut anna = start(Some(data.path()));
    listed(&mut anna, &[PHANTOM]);
    anna.wait_for("id:offline").unwrap();
    anna.type_text("id:search", "nowhere").unwrap();
    anna.wait_for("text:Searching needs the server").unwrap();
}

#[test]
fn a_reader_adds_to_another_library() {
    let running = club(&[("eve", [Some(Role::Reader), None])]);
    let data = tempfile::tempdir().unwrap();
    let mut eve = app(data.path(), &running, "eve");
    eve.wait_for("text:No flight here yet").unwrap();
    eve.wait_for("text:You can look, not change").unwrap();
    assert_eq!(eve.screen().count("label:Add flights"), Ok(0));
    let log = crate::app::tests::fixture("v8_phantom3.txt");
    eve.on_open_dialog(vec![log]).unwrap();
    eve.press_key("mod+o").unwrap();
    eve.wait_for("role:dialog[Add this log to which library?]")
        .unwrap();
    eve.press("role:dialog >> label:My flights").unwrap();
    eve.wait_for("label:Library >> text:My flights").unwrap();
    listed(&mut eve, &[PHANTOM]);
}

#[test]
fn signing_out_closes_its_libraries_until_the_next_time() {
    let running = club(&[("anna", [Some(Role::Owner), Some(Role::Reader)])]);
    let data = tempfile::tempdir().unwrap();
    let mut anna = app(data.path(), &running, "anna");
    add(&mut anna, &["v8_phantom3.txt"]);
    anna.wait_for("Flight states").unwrap();
    // Both libraries are in the list, under their server
    anna.press("label:Library").unwrap();
    anna.wait_for("label:two").unwrap();
    anna.wait_for("text:Flying club").unwrap();
    anna.press("label:Settings").unwrap();
    anna.press("role:dialog >> label:Libraries").unwrap();
    anna.wait_for("role:dialog >> label:two").unwrap();
    anna.wait_for("text:Signed in as anna").unwrap();
    anna.press("role:dialog >> label:Sign out").unwrap();
    anna.wait_for("role:dialog >> text:Signed out").unwrap();
    anna.press("label:Close the settings").unwrap();
    anna.wait_for("label:Sign in").unwrap();
    anna.wait_for_gone(&format!("id:tab >> text:{PHANTOM}"), WAIT)
        .unwrap();

    // Again, from the library itself: its page opens at once
    anna.press("label:Sign in").unwrap();
    signs_in(&mut anna, &running, "anna");
    listed(&mut anna, &[PHANTOM]);

    // Then the server goes, and the app is back to its own flights
    anna.press_key("mod+,").unwrap();
    anna.press("role:dialog >> label:Libraries").unwrap();
    anna.press("role:dialog >> label:Remove").unwrap();
    anna.wait_for("text:Remove this server?").unwrap();
    anna.press("role:dialog >> label:Remove").unwrap();
    anna.press("label:Close the settings").unwrap();
    anna.wait_for("label:Library >> text:My flights").unwrap();
    anna.press("label:Library").unwrap();
    anna.wait_for("label:Connect to a server").unwrap();
    assert_eq!(anna.screen().count("label:two"), Ok(0));
}

#[test]
fn an_access_that_ends_closes_the_library() {
    let running = club(&[("ben", [Some(Role::Reader), None])]);
    let data = tempfile::tempdir().unwrap();
    let mut ben = app(data.path(), &running, "ben");
    ben.wait_for("text:No flight here yet").unwrap();
    let library = running.library("ben").id().to_owned();
    let accounts = &running.server.accounts;
    accounts
        .set_role(&library, running.id("ben"), None)
        .unwrap();
    ben.wait_for("text:You no longer have access to one")
        .unwrap();
    ben.press("label:Remove from the list").unwrap();
    ben.wait_for("label:Library >> text:My flights").unwrap();
}

#[test]
fn two_notes_written_at_once_are_both_kept() {
    let running = club(&[("anna", [Some(Role::Owner), None])]);
    let data = tempfile::tempdir().unwrap();
    let mut anna = app(data.path(), &running, "anna");
    add(&mut anna, &["v8_phantom3.txt"]);
    anna.wait_for("Flight states").unwrap();
    listed(&mut anna, &[PHANTOM]);
    anna.right_click(&format!("id:list >> label:{PHANTOM}"))
        .unwrap();
    anna.press("label:Note").unwrap();
    anna.wait_for("id:info").unwrap();
    anna.type_text("id:note", "Prop 3 to change").unwrap();
    // Before what is typed is kept
    let library = running.library("anna");
    let rows = {
        use dronerefly_library::{Library, Page, Query};
        block_on(library.flights(&Query::default(), &Page::default())).unwrap()
    };
    let ids = [rows.flights[0].id.clone()];
    let mut theirs = Edit::default();
    theirs.set.notes = Some("Gusts from the north".to_owned());
    {
        use dronerefly_library::Library;
        block_on(library.edit(&ids, &theirs)).unwrap();
    }
    anna.wait_for("text:Someone changed this note while you wrote")
        .unwrap();
    anna.wait_for("text:Gusts from the north").unwrap();
    anna.press("label:Keep both").unwrap();
    let kept = || {
        use dronerefly_library::Library;
        block_on(library.detail(&ids[0])).unwrap().row.notes
    };
    let start = std::time::Instant::now();
    while start.elapsed() < WAIT
        && kept().as_deref() != Some("Gusts from the north\n\nProp 3 to change")
    {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        kept().as_deref(),
        Some("Gusts from the north\n\nProp 3 to change")
    );
}

#[test]
fn a_wrong_address_and_a_refusal_are_told() {
    let running = club(&[("anna", [Some(Role::Owner), None])]);
    let data = tempfile::tempdir().unwrap();
    let mut app = start(Some(data.path()));
    app.wait_for("Replay a flight").unwrap();
    app.press("label:Library").unwrap();
    app.press("label:Connect to a server").unwrap();
    app.type_text("id:server", "localhost:9").unwrap();
    app.press("role:dialog >> label:Connect").unwrap();
    app.wait_for("text:No DroneRefly server answers there. Check the address, or your network.")
        .unwrap();
    app.press("role:dialog >> label:Cancel").unwrap();
    asks(&mut app, &running);
    app.wait_for("text:Waiting for the browser…").unwrap();
    let page = app.screen().opened_urls().last().unwrap().clone();
    answers(&running, &page, "anna", "no");
    app.wait_for("text:It wasn't signed in.").unwrap();
}
