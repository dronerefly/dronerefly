//! The ways in: the first start, signing in, and the links one is given.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use maud::{html, Html};

use super::{go, local, problem, show, sign_in_then, wait, Shown, Stop, Visit};
use crate::accounts::{
    check_password, name, Account, Guest, Link, NewAccount, Refusal, Role, LINK_OVER, MIN_PASSWORD,
};
use crate::caller::set_cookie;
use crate::secret;

/// Shows a form again, with what is wrong
fn again(title: &str, body: Html) -> Shown {
    Ok((StatusCode::BAD_REQUEST, show(title, None, body)).into_response())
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
fn new_account(visit: &Visit) -> Html {
    html! {
        label {
            span { "Your name, as others will see it" }
            input name="name" autocomplete="username" required maxlength="64"
                value=(visit.field("name"));
        }
        (new_password("Password"))
    }
}

pub fn new_password(label: &str) -> Html {
    html! {
        label {
            span { (label) }
            input name="password" type="password" autocomplete="new-password" required
                minlength=(MIN_PASSWORD) maxlength="256";
            span.weak { (MIN_PASSWORD) " characters at least" }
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

// The first start

fn setup_form(visit: &Visit, why: Option<&str>) -> Html {
    let first = visit.server.library_names().is_empty();
    html! {
        p { "This server is new. Make the account that will manage it." }
        (problem(why))
        form method="post" {
            label {
                span { "Code" }
                input name="code" autocomplete="off" required value=(visit.field("code"));
                span.weak { "Written in the log of the server when it started" }
            }
            (new_account(visit))
            @if first {
                label {
                    span { "Name of the first library" }
                    input name="library" required maxlength="64"
                        value=(match visit.field("library") { "" => "Flights", name => name });
                }
            }
            button.main { "Start" }
        }
    }
}

const SETUP: &str = "Set up the server";

pub fn setup(visit: &Visit) -> Shown {
    match visit.server.accounts.is_empty()? {
        true => Ok(show(SETUP, None, setup_form(visit, None))),
        false => Ok(go("/account")),
    }
}

pub fn set_up(visit: &Visit) -> Shown {
    let server = &visit.server;
    if !server.accounts.is_empty()? {
        return Ok(go("/account"));
    }
    // By their hashes: the time it takes tells nothing of the code
    let code = secret::hash(&visit.field("code").trim().to_lowercase());
    if code != secret::hash(&server.setup_code) {
        let why = "This isn't the code of the log.";
        return again(SETUP, setup_form(visit, Some(why)));
    }
    let there = server.library_names();
    let done = hash(visit, true).and_then(|password| {
        // First, as a refusal of its name must leave no account
        let libraries = match there.is_empty() {
            true => vec![server.create_library(visit.field("library"))?],
            false => there.into_iter().map(|(id, _)| id).collect(),
        };
        let new = NewAccount {
            name: visit.field("name"),
            password: &password,
        };
        server.accounts.set_up(&new, &libraries)
    });
    match told(done)? {
        Ok(account) => welcome(visit, &account, "/admin"),
        Err(why) => again(SETUP, setup_form(visit, Some(&why))),
    }
}

// Signing in

fn sign_in_form(visit: &Visit, next: &str, why: Option<&str>) -> Html {
    html! {
        (problem(why))
        form method="post" action="/sign-in" {
            input type="hidden" name="next" value=(next);
            label {
                span { "Name" }
                input name="name" autocomplete="username" autocapitalize="none" required
                    value=(visit.field("name"));
            }
            label {
                span { "Password" }
                input name="password" type="password" autocomplete="current-password" required;
            }
            button.main { "Sign in" }
        }
        p.weak { "No account, or no password any more? Ask whoever manages this server for a link." }
    }
}

pub fn sign_in(visit: &Visit) -> Shown {
    if visit.server.accounts.is_empty()? {
        return Ok(go("/setup"));
    }
    let next = visit.query.get("next").and_then(local);
    if visit.known()?.is_some() {
        return Ok(go(next.unwrap_or("/account")));
    }
    let title = format!("Sign in to {}", visit.server.settings.name);
    Ok(show(
        &title,
        None,
        sign_in_form(visit, next.unwrap_or_default(), None),
    ))
}

pub fn signed_in(visit: &Visit) -> Shown {
    let next = local(visit.field("next"));
    let why = match visit.check(visit.field("name"), visit.field("password")) {
        // Told to the one who has the password only
        Ok(Some(account)) if account.blocked => {
            "This account is blocked. Ask whoever manages this server.".to_owned()
        }
        Ok(Some(account)) => return welcome(visit, &account, next.unwrap_or("/account")),
        // Not which of the two
        Ok(None) => "This name and this password don't go together.".to_owned(),
        Err(Stop::Busy(seconds)) => wait(seconds),
        Err(stop) => return Err(stop),
    };
    let title = format!("Sign in to {}", visit.server.settings.name);
    again(
        &title,
        sign_in_form(visit, next.unwrap_or_default(), Some(&why)),
    )
}

// Links

/// What a role lets one do, in a few words
pub fn means(role: Role) -> &'static str {
    match role {
        Role::Reader => "sees all the flights",
        Role::Contributor => "adds flights, and changes their own",
        Role::Editor => "adds flights, and changes all of them",
        Role::Owner => "does everything, and manages the members",
    }
}

fn invite_form(visit: &Visit, why: Option<&str>) -> Shown {
    let link = visit.server.accounts.link(visit.part("token"))?;
    let Some(Link::Invite { library, role }) = link else {
        return Err(Stop::Told(LINK_OVER.into()));
    };
    let me = visit.known()?.map(|(me, _)| me);
    let had = match &me {
        Some(me) => visit.server.accounts.role(&library, &me.id)?,
        None => None,
    };
    let names = visit.server.library_names();
    let library = names.into_iter().find(|(id, _)| *id == library);
    let library = library.map_or("a library".to_owned(), |(_, name)| name);
    let title = format!("Join {library}");
    let body = html! {
        p { "You are invited as " (role.name()) ": someone who " (means(role)) "." }
        (problem(why))
        @match &me {
            // Whoever made the link looks at it: it is to stay good for its guest
            Some(me) if had >= Some(role) => p {
                "You are a member already, as " (me.name) ". Give this link to the one it is for."
                @if let Some(next) = visit.query.get("next").and_then(local) {
                    " " a href=(next) { "Go on without it" }
                }
            },
            Some(me) => form method="post" {
                input type="hidden" name="as" value="me";
                button.main { "Join as " (me.name) }
            },
            None => {
                form method="post" {
                    (new_account(visit))
                    button.main { "Join" }
                }
                p { a href=(sign_in_then(&visit.address)) { "I have an account here already" } }
            }
        }
    };
    let page = show(&title, me.as_ref(), body);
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
    let next = next.unwrap_or("/account");
    if visit.field("as") == "me" {
        let (me, _) = visit.me()?;
        accounts.accept(token, Guest::Known(&me.id))?;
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
    let title = format!("A new password for {}", account.name);
    let body = html! {
        (problem(why))
        form method="post" {
            input type="hidden" name="name" autocomplete="username" value=(account.name);
            (new_password("New password"))
            button.main { "Save" }
        }
        p.weak { "All your devices will have to sign in again." }
    };
    match why {
        Some(_) => again(&title, body),
        None => Ok(show(&title, None, body)),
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
        Ok(account) => welcome(visit, &account, "/account"),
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
