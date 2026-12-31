//! The ways in: the first start, signing in, and the links one is given.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use maud::{html, Html};

use super::libraries::{a, guest, lets_you, make};
use super::shell::{card, choices, hidden, icon, problem, Icon};
use super::{go, local, sign_in_then, wait, Shown, Stop, Visit, HOME};
use crate::accounts::{
    check_password, name, Account, Guest, Link, NewAccount, Refusal, Role, LINK_OVER, MIN_PASSWORD,
};
use crate::caller::set_cookie;
use crate::secret;

/// Shows a form again, with what is wrong
fn again(visit: &Visit, title: &str, body: Html) -> Shown {
    Ok((StatusCode::BAD_REQUEST, show(visit, title, body)).into_response())
}

fn show(visit: &Visit, title: &str, body: Html) -> Response {
    card(&visit.server.now().name, title, body)
}

/// Signs a browser in, and goes to a page
fn welcome(visit: &Visit, account: &Account, to: &str) -> Shown {
    let agent = visit.headers.get(header::USER_AGENT);
    let agent = agent.and_then(|agent| agent.to_str().ok());
    let device = browser(agent.unwrap_or_default());
    let token = visit.server.accounts.sign_in(&account.id, &device)?;
    Ok(with_cookie(
        go(to),
        &set_cookie(Some(&token), visit.origin()),
    ))
}

pub fn with_cookie(mut response: Response, cookie: &str) -> Response {
    if let Ok(cookie) = HeaderValue::from_str(cookie) {
        response.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    response
}

/// "Firefox on Windows"
fn browser(agent: &str) -> String {
    let first = |known: &[(&str, &'static str)]| {
        let found = known.iter().find(|(sign, _)| agent.contains(sign));
        found.map(|(_, name)| *name)
    };
    // Each says it is also those after it
    let browser = first(&[
        ("Firefox", "Firefox"),
        ("Edg", "Edge"),
        ("OPR", "Opera"),
        ("Chrome", "Chrome"),
        ("CriOS", "Chrome"),
        ("FxiOS", "Firefox"),
        ("Safari", "Safari"),
    ]);
    let system = first(&[
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Android", "Android"),
        ("Windows", "Windows"),
        ("Mac OS", "macOS"),
        ("CrOS", "ChromeOS"),
        ("Linux", "Linux"),
    ]);
    let browser = browser.unwrap_or("Browser");
    match system {
        Some(system) => format!("{browser} on {system}"),
        None => browser.to_owned(),
    }
}

/// The name and the password of a new account
fn new_account(visit: &Visit, suggested: &str) -> Html {
    let typed = visit.field("name");
    html! {
        label.field {
            "Your name"
            input name="name" autocomplete="username" required maxlength="64"
                value=(if typed.is_empty() { suggested } else { typed });
            small { "Visible to other members" }
        }
        (new_password("Password"))
    }
}

pub fn new_password(label: &str) -> Html {
    html! {
        label.field {
            (label)
            input name="password" type="password" autocomplete="new-password" required
                minlength=(MIN_PASSWORD) maxlength="256";
            small { (MIN_PASSWORD) " characters minimum" }
        }
    }
}

/// What is told of a form, or the error that stops all
pub fn told<T>(done: Result<T, Refusal>) -> Result<Result<T, String>, Stop> {
    match done {
        Ok(done) => Ok(Ok(done)),
        Err(Refusal::Told(why)) => Ok(Err(why)),
        Err(failed) => Err(failed.into()),
    }
}

/// The hash of the password of a form, once all of it is right
fn hash(visit: &Visit, named: bool) -> Result<String, Refusal> {
    if named {
        name(visit.field("name"))?;
    }
    let password = visit.field("password");
    check_password(password)?;
    let hash = secret::hash_password(password);
    hash.ok_or_else(|| Refusal::Failed("a password can't be hashed".into()))
}

// The first start: an account, a library, then its members

fn step(step: u8) -> Html {
    html! { p.caps { "Step " (step) " of 3" } }
}

fn setup_form(visit: &Visit, why: Option<&str>) -> Html {
    html! {
        (step(1))
        p.weak { "Create the administrator account for this server." }
        (problem(why))
        form method="post" {
            label.field {
                "Setup code"
                input name="code" autocomplete="off" required value=(visit.field("code"));
                small { "Shown in the server log at startup" }
            }
            (new_account(visit, ""))
            button.button.main.wide { "Continue" }
        }
    }
}

const SETUP: &str = "Set up the server";

pub fn setup(visit: &Visit) -> Shown {
    match visit.server.accounts.is_empty()? {
        true => Ok(show(visit, SETUP, setup_form(visit, None))),
        false => Ok(go(HOME)),
    }
}

pub fn set_up(visit: &Visit) -> Shown {
    let server = &visit.server;
    if !server.accounts.is_empty()? {
        return Ok(go(HOME));
    }
    // By their hashes: the time it takes tells nothing of the code
    let code = secret::hash(&visit.field("code").trim().to_lowercase());
    if code != secret::hash(&server.setup_code) {
        let why = "Incorrect setup code.";
        return again(visit, SETUP, setup_form(visit, Some(why)));
    }
    let there = server.library_infos().into_iter();
    let there: Vec<String> = there.map(|library| library.id).collect();
    let done = hash(visit, true).and_then(|password| {
        let new = NewAccount {
            name: visit.field("name"),
            password: &password,
        };
        server.accounts.set_up(&new, &there)
    });
    match told(done)? {
        Ok(account) if there.is_empty() => welcome(visit, &account, "/setup/library"),
        Ok(account) => welcome(visit, &account, HOME),
        Err(why) => again(visit, SETUP, setup_form(visit, Some(&why))),
    }
}

const FIRST: &str = "Create your first library";

fn library_form(visit: &Visit, why: Option<&str>) -> Html {
    let name = match visit.field("name") {
        "" => "Flights",
        name => name,
    };
    html! {
        (step(2))
        p.weak { "Libraries contain flights and can be shared with other people. You can create \
                  more later." }
        (problem(why))
        form method="post" {
            label.field {
                "Name"
                input name="name" autocomplete="off" required maxlength="64" value=(name);
            }
            button.button.main.wide { "Continue" }
        }
    }
}

pub fn first_library(visit: &Visit) -> Shown {
    visit.admin()?;
    // Gone back to, once it is made
    match visit.server.library_infos().is_empty() {
        true => Ok(show(visit, FIRST, library_form(visit, None))),
        false => Ok(go(HOME)),
    }
}

pub fn make_first(visit: &Visit) -> Shown {
    let me = visit.admin()?;
    if !visit.server.library_infos().is_empty() {
        return Ok(go(HOME));
    }
    match told(make(visit, &me))? {
        Ok(id) => Ok(go(&format!("/setup/invite/{id}"))),
        Err(why) => again(visit, FIRST, library_form(visit, Some(&why))),
    }
}

pub fn first_invite(visit: &Visit) -> Shown {
    visit.admin()?;
    let id = visit.part("library");
    let mut libraries = visit.server.library_infos().into_iter();
    let library = libraries.find(|library| library.id == id);
    let library = library.ok_or(Stop::NotThere)?;
    let to = format!("/manage/libraries/{id}");
    let body = html! {
        (step(3))
        p.weak { "Invite someone to " (library.name) ". You'll get a link to share." }
        form method="post" action=(to) {
            (hidden(&[("action", "invite"), ("next", HOME)]))
            (guest())
            (choices(Role::Contributor))
            button.button.main.wide { "Create link" }
            a.button.quiet.wide href=(HOME) { "Skip" }
        }
    };
    Ok(show(visit, "Invite someone", body))
}

// Signing in

fn sign_in_form(visit: &Visit, next: &str, why: Option<&str>) -> Html {
    html! {
        (problem(why))
        form method="post" action="/sign-in" {
            input type="hidden" name="next" value=(next);
            label.field {
                "Name"
                input name="name" autocomplete="username" autocapitalize="none" required
                    value=(visit.field("name"));
            }
            label.field {
                "Password"
                input name="password" type="password" autocomplete="current-password" required;
            }
            button.button.main.wide { "Sign in" }
        }
        p.weak.under { "No account or forgot your password? Contact your server administrator." }
    }
}

pub fn sign_in(visit: &Visit) -> Shown {
    if visit.server.accounts.is_empty()? {
        return Ok(go("/setup"));
    }
    let next = visit.query.get("next").and_then(local);
    if visit.known()?.is_some() {
        return Ok(go(next.unwrap_or(HOME)));
    }
    let form = sign_in_form(visit, next.unwrap_or_default(), None);
    Ok(show(visit, "Sign in", form))
}

pub fn signed_in(visit: &Visit) -> Shown {
    let next = local(visit.field("next"));
    let why = match visit.check(visit.field("name"), visit.field("password")) {
        // Told to the one who has the password only
        Ok(Some(account)) if account.blocked => {
            "This account is blocked. Contact your server administrator.".to_owned()
        }
        Ok(Some(account)) => return welcome(visit, &account, next.unwrap_or(HOME)),
        // Not which of the two
        Ok(None) => "Incorrect name or password.".to_owned(),
        Err(Stop::Busy(seconds)) => wait(seconds),
        Err(stop) => return Err(stop),
    };
    let form = sign_in_form(visit, next.unwrap_or_default(), Some(&why));
    again(visit, "Sign in", form)
}

// Links

/// What a role lets one do, in a few words
pub fn means(role: Role) -> &'static str {
    match role {
        Role::Reader => "Can view all flights.",
        Role::Contributor => "Can add flights and edit their own.",
        Role::Editor => "Can add flights and edit all of them.",
        Role::Owner => "Full access, including managing members.",
    }
}

fn invite_form(visit: &Visit, why: Option<&str>) -> Shown {
    let link = visit.server.accounts.link(visit.part("token"))?;
    let Some(Link::Invite {
        library,
        role,
        by,
        guest,
    }) = link
    else {
        return Err(Stop::Told(LINK_OVER.into()));
    };
    // The others see the name of an account: an email isn't offered as one
    let name = guest.filter(|guest| !guest.contains('@') && name(guest).is_ok());
    let me = visit.known()?.map(|(me, _)| me);
    let had = match &me {
        Some(me) => visit.server.accounts.role(&library, &me.id)?,
        None => None,
    };
    let mut libraries = visit.server.library_infos().into_iter();
    let library = libraries.find(|one| one.id == library);
    let library = library.map_or("a library".to_owned(), |library| library.name);
    let title = format!("Join {library}");
    let body = html! {
        p.weak {
            @match &by {
                Some(name) => { (name) " invited you to share flights." },
                None => "You've been invited to share flights.",
            }
        }
        div.told {
            (icon(Icon::Person))
            span { b { "You'll join as " (a(role)) } span.weak { (lets_you(role)) } }
        }
        (problem(why))
        @match &me {
            // Whoever made the link looks at it: it is to stay good for its guest
            Some(me) if had >= Some(role) => p.weak {
                "You're already a member, as " (me.name) ". Share this link with the person \
                                                           you're inviting."
                @if let Some(next) = visit.query.get("next").and_then(local) {
                    " " a href=(next) { "Continue without joining" }
                }
            },
            Some(me) => form method="post" {
                input type="hidden" name="as" value="me";
                button.button.main.wide { "Join as " (me.name) }
            },
            None => {
                form method="post" {
                    (new_account(visit, name.as_deref().unwrap_or_default()))
                    button.button.main.wide { "Join" }
                }
                p.weak.under { "Already have an account? " a href=(sign_in_then(&visit.address)) { "Sign in" } }
            }
        }
    };
    let page = show(visit, &title, body);
    Ok(match why {
        Some(_) => (StatusCode::BAD_REQUEST, page).into_response(),
        None => page,
    })
}

pub fn invite(visit: &Visit) -> Shown {
    invite_form(visit, None)
}

pub fn accept(visit: &Visit) -> Shown {
    let (accounts, token) = (&visit.server.accounts, visit.part("token"));
    // An app that was given the link goes on with its signing in
    let next = visit.query.get("next").and_then(local);
    let next = next.unwrap_or(HOME);
    if visit.field("as") == "me" {
        let me = visit.me()?;
        accounts.accept(token, Guest::Known(&me.account.id))?;
        return Ok(go(next));
    }
    // Before the work of a password
    if accounts.link(token)?.is_none() {
        return Err(Stop::Told(LINK_OVER.into()));
    }
    let done = hash(visit, true).and_then(|password| {
        let new = NewAccount {
            name: visit.field("name"),
            password: &password,
        };
        accounts.accept(token, Guest::New(&new))
    });
    match told(done)? {
        Ok(account) => welcome(visit, &account, next),
        Err(why) => invite_form(visit, Some(&why)),
    }
}

fn password_form(visit: &Visit, why: Option<&str>) -> Shown {
    let link = visit.server.accounts.link(visit.part("token"))?;
    let Some(Link::Password { account }) = link else {
        return Err(Stop::Told(LINK_OVER.into()));
    };
    let title = format!("New password for {}", account.name);
    let body = html! {
        (problem(why))
        form method="post" {
            input type="hidden" name="name" autocomplete="username" value=(account.name);
            (new_password("New password"))
            button.button.main.wide { "Save" }
        }
        p.weak.under { "You'll be signed out on all your devices." }
    };
    match why {
        Some(_) => again(visit, &title, body),
        None => Ok(show(visit, &title, body)),
    }
}

pub fn password(visit: &Visit) -> Shown {
    password_form(visit, None)
}

pub fn choose(visit: &Visit) -> Shown {
    let (accounts, token) = (&visit.server.accounts, visit.part("token"));
    if accounts.link(token)?.is_none() {
        return Err(Stop::Told(LINK_OVER.into()));
    }
    let done = hash(visit, false).and_then(|hash| accounts.choose_password(token, &hash));
    match told(done)? {
        Ok(account) if account.blocked => Ok(go("/sign-in")),
        Ok(account) => welcome(visit, &account, HOME),
        Err(why) => password_form(visit, Some(&why)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_is_told_by_its_name() {
        let edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like \
                    Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0";
        assert_eq!(browser(edge), "Edge on Windows");
        let phone = "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) AppleWebKit/605.1.15 \
                     (KHTML, like Gecko) Version/19.0 Mobile/15E148 Safari/604.1";
        assert_eq!(browser(phone), "Safari on iPhone");
        assert_eq!(browser("curl/8"), "Browser");
    }
}
