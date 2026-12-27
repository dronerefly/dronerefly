//! The pages and the signing in, as a browser and an app go through them.

mod common;

use std::cell::RefCell;

use common::{new, start, Running, PASSWORD};
use dronerefly_library::series::log;
use dronerefly_library::{EquipmentKind, Library, LibraryError};
use dronerefly_library_remote::Remote;
use dronerefly_server::accounts::Role;
use dronerefly_server::{Settings, BASE};
use pollster::block_on;

/// A browser, that keeps the cookie it is given
struct Browser {
    agent: ureq::Agent,
    address: String,
    cookie: RefCell<Option<String>>,
}

#[derive(Debug)]
struct Page {
    status: u16,
    /// Where it leads
    to: Option<String>,
    text: String,
    cookie: Option<String>,
    policy: String,
}

impl Page {
    /// The path of the link it shows
    fn link(&self) -> &str {
        let (_, link) = self.text.split_once("readonly value=\"").expect("no link");
        let link = &link[..link.find('"').unwrap()];
        &link[link.find("://").unwrap() + 3..]
            [link.split("://").nth(1).unwrap().find('/').unwrap()..]
    }
}

impl Browser {
    fn new(running: &Running) -> Browser {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .build();
        Browser {
            agent: agent.new_agent(),
            address: running.address.clone(),
            cookie: RefCell::default(),
        }
    }

    /// One where someone of the tests is signed in
    fn of(running: &Running, name: &str) -> Browser {
        let browser = Browser::new(running);
        let cookie = format!("dronerefly_session={}", running.token(name));
        browser.cookie.replace(Some(cookie));
        browser
    }

    fn page(&self, answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Page {
        let mut answer = answer.unwrap();
        let header = |name: &str| {
            let value = answer.headers().get(name)?.to_str().ok()?;
            Some(value.to_owned())
        };
        let (to, cookie) = (header("Location"), header("Set-Cookie"));
        let policy = header("Content-Security-Policy").unwrap_or_default();
        if let Some(cookie) = &cookie {
            let cookie = cookie.split(';').next().map(str::to_owned);
            self.cookie.replace(cookie);
        }
        Page {
            status: answer.status().as_u16(),
            to,
            cookie,
            policy,
            text: answer.body_mut().read_to_string().unwrap(),
        }
    }

    fn get(&self, path: &str) -> Page {
        let mut asked = self.agent.get(format!("{}{path}", self.address));
        if let Some(cookie) = &*self.cookie.borrow() {
            asked = asked.header("Cookie", cookie);
        }
        self.page(asked.call())
    }

    fn send_from(&self, origin: Option<&str>, path: &str, form: &[(&str, &str)]) -> Page {
        let mut asked = self.agent.post(format!("{}{path}", self.address));
        if let Some(cookie) = &*self.cookie.borrow() {
            asked = asked.header("Cookie", cookie);
        }
        if let Some(origin) = origin {
            asked = asked.header("Origin", origin);
        }
        self.page(asked.send_form(form.iter().copied()))
    }

    fn send(&self, path: &str, form: &[(&str, &str)]) -> Page {
        self.send_from(Some(&self.address), path, form)
    }
}

fn library_of(running: &Running, name: &str) -> String {
    let libraries = running.server.accounts.libraries_of(running.id(name));
    libraries.unwrap().remove(0).0
}

#[test]
fn a_server_goes_from_nothing_to_two_people_in_a_library() {
    let running = new(Settings::default());
    let anna = Browser::new(&running);
    assert_eq!(anna.get("/sign-in").to.as_deref(), Some("/setup"));
    let code = running.server.setup_code().unwrap().unwrap().to_owned();
    let form = |code, password| {
        [
            ("code", code),
            ("name", "Anna"),
            ("password", password),
            ("library", "Vols du club"),
        ]
    };
    // Nothing is made by a form that is refused
    for wrong in [form("aaaaa-aaaaa", PASSWORD), form(&code, "short")] {
        assert_eq!(anna.send("/setup", &wrong).status, 400);
    }
    assert!(running.server.accounts.is_empty().unwrap());
    assert!(!running.folder().join("libraries/vols-du-club").exists());

    let done = anna.send("/setup", &form(&code, PASSWORD));
    assert_eq!((done.status, done.to.as_deref()), (303, Some("/admin")));
    let cookie = done.cookie.unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax"));
    assert!(running.folder().join("libraries/vols-du-club").exists());
    // Once
    let eve = Browser::new(&running);
    eve.send("/setup", &form(&code, PASSWORD));
    assert_eq!(running.server.accounts.all().unwrap().len(), 1);
    assert_eq!(running.server.setup_code().unwrap(), None);

    // Anna invites Ben
    assert!(anna.get("/admin").text.contains("Vols du club"));
    let id = running.server.accounts.all().unwrap()[0].id.clone();
    let library = running
        .server
        .accounts
        .libraries_of(&id)
        .unwrap()
        .remove(0)
        .0;
    let page = format!("/admin/library/{library}");
    let invited = anna.send(&page, &[("action", "invite"), ("role", "contributor")]);
    let link = invited.link().to_owned();
    // Looked at by the one who made it, it stays good
    assert!(!anna.get(&link).text.contains("Join as"));
    let ben = Browser::new(&running);
    let shown = ben.get(&link).text;
    assert!(shown.contains("Join Vols du club") && shown.contains("contributor"));
    // A name that is taken leaves the link as it was
    let taken = ben.send(&link, &[("name", "anna"), ("password", PASSWORD)]);
    assert!(taken.status == 400 && taken.text.contains("taken"));
    let joined = ben.send(&link, &[("name", "Ben"), ("password", "another good one")]);
    assert_eq!(joined.to.as_deref(), Some("/account"));
    assert!(ben.get("/account").text.contains("Contributor"));
    assert_eq!(eve.get(&link).status, 400);
    assert!(anna.get(&page).text.contains("Ben"));

    // Then signs out, and in again
    let cookie = ben.cookie.borrow().clone();
    ben.send("/sign-out", &[]);
    assert_eq!(
        ben.get("/account").to.as_deref(),
        Some("/sign-in?next=%2Faccount")
    );
    ben.cookie.replace(cookie);
    assert_eq!(ben.get("/account").status, 303);
    let form = |password| {
        [
            ("name", "ben"),
            ("password", password),
            ("next", "//evil.com"),
        ]
    };
    assert_eq!(ben.send("/sign-in", &form(PASSWORD)).status, 400);
    let back = ben.send("/sign-in", &form("another good one"));
    assert_eq!(back.to.as_deref(), Some("/account"));
}

/// A test that fails meanwhile ends too
fn for_a_while() -> impl Fn() -> bool {
    let start = std::time::Instant::now();
    move || start.elapsed().as_secs() < 20
}

/// Goes through the pages an app opened, and answers
fn answer(browser: &Browser, page: &str, answer: &str) -> String {
    let path = page.strip_prefix(&browser.address).unwrap();
    let mut path = path.to_owned();
    let asked = browser.get(&path);
    if let Some(sign_in) = asked.to {
        assert!(sign_in.starts_with("/sign-in?next="));
        let next = dronerefly_library::wire::Asked::of(sign_in.split_once('?').unwrap().1);
        let next = next.get("next").unwrap().to_owned();
        let form = [("name", "anna"), ("password", PASSWORD), ("next", &next)];
        path = browser.send("/sign-in", &form).to.unwrap();
    }
    let asked = browser.get(&path);
    assert!(
        asked.text.contains("DroneRefly on Anna&#39;s &lt;Mac&gt;")
            || asked.text.contains("DroneRefly on Anna's &lt;Mac&gt;"),
        "{}",
        asked.text
    );
    // Browsers hold what follows a form to its policy
    assert!(asked
        .policy
        .contains("form-action 'self' http://127.0.0.1:"));
    browser.send(&path, &[("answer", answer)]).to.unwrap()
}

#[test]
fn an_app_signs_in_through_the_browser() {
    let running = start(&[("anna", [Some(Role::Owner), None])], Settings::default());
    let device = "DroneRefly on Anna's <Mac>";
    let app = running.remote(None);

    let signing_in = block_on(app.sign_in(device, None)).unwrap();
    let page = signing_in.page().to_owned();
    let browser = Browser::new(&running);
    let remote = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| block_on(signing_in.wait(for_a_while())));
        let back = answer(&browser, &page, "yes");
        assert!(back.starts_with("http://127.0.0.1:"));
        // What else this computer may send there changes nothing
        let other = back.split_once('?').unwrap().0;
        for odd in [
            format!("{other}favicon.ico"),
            format!("{other}?code=a&state=b"),
        ] {
            assert_eq!(browser.page(browser.agent.get(odd).call()).status, 404);
        }
        let shown = browser.page(browser.agent.get(&back).call());
        assert!(shown.text.contains("is signed in"), "{shown:?}");
        waiting.join().unwrap().unwrap()
    });
    let offered = block_on(remote.libraries()).unwrap();
    assert_eq!(offered.account.as_deref(), Some("anna"));
    let manage = offered.libraries[0].manage.clone().unwrap();
    assert_eq!(
        manage,
        format!(
            "{}/admin/library/{}",
            running.address, offered.libraries[0].info.id
        )
    );
    assert!(browser.get("/account").text.contains("DroneRefly on Anna"));

    // It signs out alone
    block_on(remote.sign_out()).unwrap();
    let after = block_on(remote.libraries()).map(|_| ());
    assert_eq!(after, Err(LibraryError::SignedOut));
    assert_eq!(browser.get("/account").status, 200);

    // Or isn't let in
    let signing_in = block_on(app.sign_in(device, None)).unwrap();
    let page = signing_in.page().to_owned();
    let refused = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| block_on(signing_in.wait(for_a_while())));
        let back = answer(&browser, &page, "no");
        assert!(back.contains("error=access_denied"));
        browser.page(browser.agent.get(&back).call());
        waiting.join().unwrap().map(|_| ())
    });
    assert_eq!(refused, Err(LibraryError::Stopped));
    let given_up = block_on(app.sign_in(device, None)).unwrap();
    let given_up = block_on(given_up.wait(|| false)).map(|_| ());
    assert_eq!(given_up, Err(LibraryError::Stopped));
}

#[test]
fn an_invitation_given_to_the_app_ends_signed_in() {
    let running = start(&[("anna", [Some(Role::Owner), None])], Settings::default());
    let library = running.library("anna");
    let accounts = &running.server.accounts;
    let link = accounts.invite(running.id("anna"), library.id(), Role::Reader);
    let link = format!("{}/invite/{}", running.address, link.unwrap());
    let (app, invitation) = Remote::find(&link).unwrap();
    let signing_in =
        block_on(app.sign_in("DroneRefly on Anna's <Mac>", invitation.as_deref())).unwrap();
    let browser = Browser::new(&running);
    let path = signing_in.page().strip_prefix(&running.address).unwrap();
    let joined = browser.send(path, &[("name", "ben"), ("password", PASSWORD)]);
    let next = joined.to.unwrap();
    assert!(next.starts_with("/oauth/authorize?"), "{next}");
    let page = format!("{}{next}", running.address);
    let remote = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| block_on(signing_in.wait(for_a_while())));
        let back = answer(&browser, &page, "yes");
        browser.page(browser.agent.get(&back).call());
        waiting.join().unwrap().unwrap()
    });
    let offered = block_on(remote.libraries()).unwrap();
    assert_eq!(offered.account.as_deref(), Some("ben"));
    let account = format!("{}/account", running.address);
    assert_eq!(offered.account_page, Some(account));
}

#[test]
fn a_code_is_for_the_one_who_asked_and_once() {
    let running = start(&[("anna", [Some(Role::Owner), None])], Settings::default());
    let browser = Browser::of(&running, "anna");
    // The example of RFC 7636
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let page = |redirect: &str, method: &str| {
        format!(
            "/oauth/authorize?response_type=code&client_id=dronerefly&redirect_uri={redirect}\
             &code_challenge={challenge}&code_challenge_method={method}&state=s"
        )
    };
    let here = "http://127.0.0.1:4000/";
    for wrong in [page("https://evil.com/", "S256"), page(here, "plain")] {
        let shown = browser.get(&wrong);
        assert_eq!((shown.status, shown.to), (400, None));
        assert_eq!(browser.send(&wrong, &[("answer", "yes")]).to, None);
    }
    let code = || {
        let to = browser.send(&page(here, "S256"), &[("answer", "yes")]).to;
        let to = to.unwrap();
        let asked = dronerefly_library::wire::Asked::of(to.split_once('?').unwrap().1);
        asked.get("code").unwrap().to_owned()
    };
    let ask = |code: &str, verifier: &str, redirect: &str| {
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect),
        ];
        browser.send_from(None, "/oauth/token", &form).status
    };
    let first = code();
    assert_eq!(ask(&first, verifier, here), 200);
    assert_eq!(ask(&first, verifier, here), 400);
    let second = code();
    assert_eq!(ask(&second, challenge, here), 400);
    // Lost by the first who tries it
    assert_eq!(ask(&second, verifier, here), 400);
    assert_eq!(ask(&code(), verifier, "http://127.0.0.1:4001/"), 400);
    assert_eq!(ask("nonsense", verifier, here), 400);
    // Blocked between the two
    let late = code();
    let root = running.id("anna");
    running.server.accounts.set_blocked(root, true).unwrap();
    assert_eq!(ask(&late, verifier, here), 400);
}

/// Where a form goes, its fields, and who may send it
type Form = (String, Vec<(&'static str, String)>, &'static [&'static str]);

/// The forms, each with what it would change for the worst, and who may send it
fn forms(running: &Running) -> Vec<Form> {
    let one = format!("/admin/library/{}", library_of(running, "owner"));
    let id = |name: &str| running.id(name).to_owned();
    let text = |text: &str| text.to_owned();
    let library = |action: &str, more: Vec<(&'static str, String)>| {
        let fields = [vec![("action", text(action))], more].concat();
        (one.clone(), fields, &["root", "owner"][..])
    };
    let account = |action: &str| {
        let fields = vec![("account", id("target")), ("action", text(action))];
        (text("/admin/account"), fields, &["root"][..])
    };
    vec![
        library("rename", vec![("name", text("Renamed"))]),
        library("invite", vec![("role", text("reader"))]),
        library("cancel", vec![("key", text("none"))]),
        library(
            "role",
            vec![("account", id("target")), ("role", text("owner"))],
        ),
        library("leave", vec![("account", id("target"))]),
        (
            one.clone(),
            vec![
                ("action", text("add")),
                ("account", id("target")),
                ("role", text("editor")),
            ],
            &["root"],
        ),
        (
            text("/admin/create"),
            vec![("name", text("New"))],
            &["root"],
        ),
        account("password"),
        account("block"),
        account("unblock"),
        account("admin"),
        account("member"),
        account("remove"),
    ]
}

#[test]
fn a_form_is_sent_by_those_who_may_from_our_pages() {
    let one = |role| [Some(role), None];
    let people = [
        ("owner", one(Role::Owner)),
        ("editor", one(Role::Editor)),
        ("contributor", one(Role::Contributor)),
        ("reader", one(Role::Reader)),
        // Of another library, which gives nothing in this one
        ("neighbour", [None, Some(Role::Owner)]),
        ("target", one(Role::Reader)),
    ];
    let running = start(&people, Settings::default());
    let names = [
        "root",
        "owner",
        "editor",
        "contributor",
        "reader",
        "neighbour",
    ];
    let state = || {
        let accounts = &running.server.accounts;
        let library = library_of(&running, "owner");
        (
            accounts.all().unwrap(),
            accounts.members(&library).unwrap(),
            accounts.invitations(&library).unwrap().len(),
        )
    };
    for (path, form, who) in forms(&running) {
        let form: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
        for name in names.iter().filter(|name| !who.contains(name)) {
            let before = state();
            let answer = Browser::of(&running, name).send(&path, &form);
            assert_eq!(answer.status, 404, "{name} {path} {form:?}");
            assert_eq!(state(), before);
        }
        let before = state();
        let stranger = Browser::new(&running).send(&path, &form);
        assert!(stranger.to.unwrap().starts_with("/sign-in"));
        // From another site, with the cookie of someone who may
        let root = Browser::of(&running, "root");
        for origin in [None, Some("https://evil.com"), Some("null")] {
            assert_eq!(root.send_from(origin, &path, &form).status, 400);
        }
        assert_eq!(state(), before);
        for name in who {
            if form.contains(&("action", "leave")) {
                let (id, target) = (library_of(&running, "owner"), running.id("target"));
                let accounts = &running.server.accounts;
                accounts.set_role(&id, target, Some(Role::Reader)).unwrap();
            }
            let answer = Browser::of(&running, name).send(&path, &form);
            assert!(
                matches!(answer.status, 200 | 303),
                "{name} {path} {form:?} {answer:?}"
            );
        }
    }
    // Pages too
    let page = format!("/admin/library/{}", library_of(&running, "owner"));
    for name in names {
        let shown = Browser::of(&running, name).get(&page);
        let may = ["root", "owner"].contains(&name);
        assert_eq!(shown.status, if may { 200 } else { 404 }, "{name}");
        // The accounts of the server are for administrators
        let all = Browser::of(&running, name).get("/admin").text;
        assert_eq!(
            all.contains("neighbour") && name != "neighbour",
            name == "root",
            "{name}"
        );
    }
}

#[test]
fn each_role_does_what_its_table_says_on_every_call() {
    let one = |role| [Some(role), None];
    let people = [
        ("owner", one(Role::Owner)),
        ("editor", one(Role::Editor)),
        ("contributor", one(Role::Contributor)),
        ("reader", one(Role::Reader)),
    ];
    let running = start(&people, Settings::default());
    let owner = running.library("owner");
    let theirs = block_on(owner.add(log("v11_spark.txt"))).unwrap();
    let theirs = [theirs.row().id.clone()];
    let logs = ["v8_mavicpro.txt", "v4.txt", "v8.txt"];
    for ((name, _), file) in people[1..].iter().zip(logs) {
        let library = running.library(name);
        let role = Role::of(name).unwrap();
        let add = block_on(library.add(log(file)));
        assert_eq!(add.is_ok(), role >= Role::Contributor, "{name}");
        let edit = dronerefly_library::Edit::default();
        let kind = EquipmentKind::Battery;
        let mut calls = vec![
            (block_on(library.edit(&theirs, &edit)), Role::Editor),
            (block_on(library.delete(&theirs)), Role::Editor),
            (block_on(library.restore(&theirs)), Role::Editor),
            (block_on(library.purge(&theirs)), Role::Owner),
            (
                block_on(library.name_equipment(kind, "1", Some("A"))),
                Role::Editor,
            ),
        ];
        if let Ok(added) = add {
            let own = [added.row().id.clone()];
            calls.extend([
                (block_on(library.edit(&own, &edit)), Role::Contributor),
                (block_on(library.delete(&own)), Role::Contributor),
                (block_on(library.purge(&own)), Role::Owner),
                (block_on(library.restore(&own)), Role::Contributor),
            ]);
        }
        for (index, (done, least)) in calls.into_iter().enumerate() {
            let expected = match role >= least {
                true => Ok(()),
                false => Err(LibraryError::Forbidden),
            };
            assert_eq!(done, expected, "{name}, call {index}");
        }
        // All read, and only an owner manages the members
        assert!(block_on(library.detail(&theirs[0])).is_ok());
        assert!(block_on(library.equipment()).is_ok());
        let offered = block_on(running.remote(Some(running.token(name))).libraries()).unwrap();
        assert_eq!(offered.libraries[0].manage, None);
    }
    block_on(owner.delete(&theirs)).unwrap();
    block_on(owner.purge(&theirs)).unwrap();
}

#[test]
fn a_change_of_role_counts_at_once() {
    let people = [
        ("anna", [Some(Role::Owner), None]),
        ("ben", [Some(Role::Editor), None]),
    ];
    let running = start(&people, Settings::default());
    let ben = running.library("ben");
    let id = library_of(&running, "ben");
    let accounts = &running.server.accounts;
    block_on(ben.add(log("v4.txt"))).unwrap();
    accounts
        .set_role(&id, running.id("ben"), Some(Role::Reader))
        .unwrap();
    let added = block_on(ben.add(log("v8.txt"))).map(|_| ());
    assert_eq!(added, Err(LibraryError::Forbidden));
    accounts.set_role(&id, running.id("ben"), None).unwrap();
    assert_eq!(block_on(ben.tags()), Err(LibraryError::NoAccess));
    assert_eq!(block_on(ben.info()), Err(LibraryError::NoAccess));
    accounts.set_blocked(running.id("ben"), true).unwrap();
    assert_eq!(block_on(ben.tags()), Err(LibraryError::SignedOut));
}

#[test]
fn the_web_app_of_the_server_uses_its_cookie() {
    let running = start(&[("anna", [Some(Role::Owner), None])], Settings::default());
    let browser = Browser::of(&running, "anna");
    let library = format!("{BASE}/libraries/{}", library_of(&running, "anna"));
    assert_eq!(browser.get(&format!("{library}/flights")).status, 200);
    // A page of another address may send a request, never with an effect
    let change = |origin: Option<&str>| {
        let mut asked = browser
            .agent
            .put(format!("{}{library}/equipment/battery/1", running.address));
        asked = asked.header("Cookie", browser.cookie.borrow().as_deref().unwrap());
        if let Some(origin) = origin {
            asked = asked.header("Origin", origin);
        }
        browser.page(asked.send("{\"name\":\"A\"}")).status
    };
    assert_eq!(change(None), 401);
    assert_eq!(change(Some("https://evil.com")), 401);
    assert_eq!(change(Some(&running.address)), 204);
}

#[test]
fn a_password_is_changed_and_guessed_slowly() {
    let running = start(&[("anna", [Some(Role::Owner), None])], Settings::default());
    let browser = Browser::of(&running, "anna");
    let change = |current, password| {
        let form = [("current", current), ("password", password)];
        browser.send("/account/password", &form).status
    };
    assert_eq!(change("wrong", "a much better one"), 400);
    assert_eq!(change(PASSWORD, "short"), 400);
    let app = running
        .server
        .accounts
        .sign_in(running.id("anna"), "App")
        .unwrap();
    assert_eq!(change(PASSWORD, "a much better one"), 303);
    // This browser stays signed in, the others don't
    assert_eq!(browser.get("/account").status, 200);
    assert!(block_on(running.remote(Some(&app)).libraries()).is_err());

    // A link of the command line, while the server runs
    let accounts = dronerefly_server::accounts(running.folder()).unwrap();
    let token = accounts.reset_password(None, running.id("anna")).unwrap();
    let link = format!("/password/{token}");
    let guest = Browser::new(&running);
    assert_eq!(guest.send(&link, &[("password", "short")]).status, 400);
    assert_eq!(
        guest
            .send(&link, &[("password", "the third password")])
            .status,
        303
    );
    assert_eq!(guest.get("/account").status, 200);
    assert_eq!(guest.get(&link).status, 400);
    assert_eq!(browser.get("/account").status, 303);

    let try_one = |name: &str, password: &str| {
        let form = [("name", name), ("password", password)];
        Browser::new(&running).send("/sign-in", &form)
    };
    // The same words whether the name is there or not
    for name in ["anna", "nobody"] {
        for _ in 0..5 {
            assert!(try_one(name, "guess").text.contains("go together"));
        }
        assert!(try_one(name, "the third password")
            .text
            .contains("Too many attempts"));
    }
}

#[test]
fn what_people_write_is_shown_as_text() {
    let name = "<script>alert(1)</script>";
    let running = start(&[(name, [Some(Role::Owner), None])], Settings::default());
    let browser = Browser::of(&running, name);
    let page = format!("/admin/library/{}", library_of(&running, name));
    browser.send(&page, &[("action", "rename"), ("name", "\"><img src=x>")]);
    for path in ["/account", "/admin", &page] {
        let shown = browser.get(path);
        assert_eq!(shown.status, 200);
        assert!(
            !shown.text.contains("<script") && !shown.text.contains("<img"),
            "{path}"
        );
        assert!(shown.policy.contains("default-src 'none'"));
    }
    let shown = browser.send("/sign-in", &[("name", "\"><img src=x>"), ("password", "a")]);
    assert!(!shown.text.contains("<img"));
}
