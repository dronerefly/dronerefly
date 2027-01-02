//! What the pages are made of: the frame with its menu, the card of those who aren't in yet, and the
//! pieces they share.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use axum::http::header;
use axum::response::{IntoResponse, Response};
use jiff::{SignedDuration, Timestamp};
use maud::{html, Html, DOCTYPE};

use super::entry::means;
use super::{Me, Visit};
use crate::accounts::Role;

/// What the page after a form tells of it, by session
#[derive(Default)]
pub struct Notes(Mutex<HashMap<String, Note>>);

pub struct Note {
    pub done: bool,
    pub text: String,
}

impl Notes {
    pub fn leave(&self, session: &str, note: Note) {
        let mut notes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        notes.insert(session.to_owned(), note);
    }

    fn take(&self, session: &str) -> Option<Note> {
        let mut notes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        notes.remove(session)
    }
}

#[derive(Clone, Copy)]
pub enum Icon {
    Library,
    People,
    Server,
    Person,
    Device,
    Right,
    Left,
    Check,
    Warning,
    Plus,
    Copy,
    Out,
    Flights,
}

pub fn icon(icon: Icon) -> Html {
    let path = match icon {
        Icon::Library => "M2 4.5h12v9H2zM4 2.5h8M5 7.5h6M5 10.5h4",
        Icon::People => {
            "M6 7.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5ZM1.5 13.5c0-2.5 2-4 4.5-4s4.5 1.5 4.5 4\
             M11 7.5a2 2 0 1 0-1-3.8M12 9.7c1.5.4 2.5 1.7 2.5 3.8"
        }
        Icon::Server => "M2.5 2.5h11V7h-11zM2.5 9h11v4.5h-11zM5 4.75h.01M5 11.25h.01",
        Icon::Person => {
            "M8 7.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5ZM3 13.5c0-2.5 2-4 5-4s5 1.5 5 4"
        }
        Icon::Device => "M2.5 3h11v7.5h-11zM6 13.5h4M8 10.5v3",
        Icon::Right => "m6 4 4 4-4 4",
        Icon::Left => "m10 4-4 4 4 4",
        Icon::Check => "m3 8.5 3.2 3L13 5",
        Icon::Warning => "M8 2.5 14 13H2zM8 6.5v3M8 11.2h.01",
        Icon::Plus => "M8 3v10M3 8h10",
        Icon::Copy => "M5.5 5.5h8v8h-8zM2.5 10.5v-8h8",
        Icon::Flights => "M4.5 3v10l8-5z",
        Icon::Out => "M6 2.5H2.5v11H6M7 8h6.5M11 5l3 3-3 3",
    };
    html! {
        svg.icon viewBox="0 0 16 16" aria-hidden="true" { path d=(path) {} }
    }
}

fn brand(name: &str) -> Html {
    html! {
        svg.logo viewBox="0 0 100 100" aria-hidden="true" {
            path d="M24.87 38.95A13 13 0 1 1 38.95 24.87M61.05 24.87A13 13 0 1 1 75.13 38.95\
                    M38.95 75.13A13 13 0 1 1 24.87 61.05M75.13 61.05A13 13 0 1 1 61.05 75.13" {}
            path.body fill-rule="evenodd"
                d="M28.88 28.88Q50 43.66 71.12 28.88Q56.34 50 71.12 71.12Q50 56.34 28.88 71.12\
                   Q43.66 50 28.88 28.88Z M43 41.5L59.5 50L43 58.5Z" {}
        }
        span { (name) }
    }
}

/// The parts of the menu
#[derive(Clone, Copy, PartialEq)]
pub enum At {
    Libraries,
    People,
    Server,
    Account,
}

/// The top of a page
pub struct Head<'a> {
    pub at: At,
    pub title: &'a str,
    /// The page it is under: its address and its name
    pub under: Option<(&'a str, &'a str)>,
    pub about: Html,
    pub actions: Html,
}

/// A page of someone signed in
pub fn frame(visit: &Visit, me: &Me, head: Head, body: Html) -> Response {
    let lacks_key = me.account.admin && visit.server.lacks_key().is_some();
    let link = |at: At, to: &str, shape: Icon, label: &str| {
        html! {
            li {
                a href=(to) aria-current=[(at == head.at).then_some("page")] {
                    (icon(shape)) (label)
                    @if at == At::Server && lacks_key {
                        span.dot title="DJI key not set" { span.unseen { "DJI key not set" } }
                    }
                }
            }
        }
    };
    let page = html! {
        body {
            header.top {
                a.brand href="/manage" { (brand(&visit.server.now().name)) }
                @if visit.server.app.is_some() {
                    a.button.to-app href="/" { (icon(Icon::Flights)) "Open app" }
                }
            }
            div.frame {
                nav.menu aria-label="Menu" {
                    @if me.manages {
                        ul { (link(At::Libraries, "/manage/libraries", Icon::Library, "Libraries")) }
                    }
                    @if me.account.admin {
                        p.caps { "Administration" }
                        ul {
                            (link(At::People, "/manage/people", Icon::People, "People"))
                            (link(At::Server, "/manage/server", Icon::Server, "Server"))
                        }
                    }
                    p.caps { "Account" }
                    ul { (link(At::Account, "/manage/account", Icon::Person, "My account")) }
                }
                main {
                    @if let Some((to, name)) = head.under {
                        a.back href=(to) { (icon(Icon::Left)) (name) }
                    }
                    div.head {
                        div { h1 { (head.title) } div.about { (head.about) } }
                        div.does { (head.actions) }
                    }
                    @if let Some(note) = visit.server.notes.take(&me.key) {
                        p.note.bad[!note.done] role=(if note.done { "status" } else { "alert" }) {
                            (icon(if note.done { Icon::Check } else { Icon::Warning }))
                            (note.text)
                        }
                    }
                    (body)
                }
            }
        }
    };
    send(head.title, page, "")
}

/// A page by itself: signing in, an invitation, an error
pub fn card(server: &str, title: &str, body: Html) -> Response {
    card_to(server, title, body, "")
}

/// One whose form may lead to another address
pub fn card_to(server: &str, title: &str, body: Html, address: &str) -> Response {
    let page = html! {
        body.alone {
            div.brand { (brand(server)) }
            main.panel.card { h1 { (title) } (body) }
        }
    };
    send(title, page, address)
}

fn send(title: &str, body: Html, address: &str) -> Response {
    let page = html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover";
                meta name="color-scheme" content="light dark";
                title { (title) }
                link rel="icon" href="/pages/icon.svg";
                link rel="stylesheet" href="/pages/pages.css";
                script src="/pages/pages.js" {}
            }
            (body)
        }
    };
    // Nothing of another address, no script in the page, and in no frame of another page
    let policy = format!(
        "default-src 'none'; style-src 'self'; script-src 'self'; font-src 'self'; \
         img-src 'self' data:; form-action 'self' {address}; frame-ancestors 'none'; \
         base-uri 'none'"
    );
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8".to_owned()),
        (header::CONTENT_SECURITY_POLICY, policy),
        // The addresses of links hold their token
        (header::REFERRER_POLICY, "same-origin".to_owned()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        (header::CACHE_CONTROL, "no-store".to_owned()),
    ];
    (headers, page.into_string()).into_response()
}

// Pieces

/// What went wrong with a form, over it
pub fn problem(why: Option<&str>) -> Html {
    html! {
        @if let Some(why) = why {
            p.note.bad role="alert" { (icon(Icon::Warning)) (why) }
        }
    }
}

pub fn hidden(fields: &[(&str, &str)]) -> Html {
    html! {
        @for (name, value) in fields {
            input type="hidden" name=(name) value=(value);
        }
    }
}

/// The first letters of a name, before it
pub fn face(name: &str) -> Html {
    let letters: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(2)
        .collect();
    html! { span.face aria-hidden="true" { (letters.to_uppercase()) } }
}

/// A window over the page, opened by [`opens`]
pub fn dialog(id: &str, title: &str, body: Html) -> Html {
    html! {
        div.dialog popover id=(id) role="dialog" aria-labelledby={ (id) "-title" } {
            h2 id={ (id) "-title" } { (title) }
            (body)
        }
    }
}

/// The buttons at the end of a window
pub fn ends(id: &str, action: Html) -> Html {
    html! {
        div.ends {
            button.button.quiet type="button" popovertarget=(id) popovertargetaction="hide" {
                "Cancel"
            }
            (action)
        }
    }
}

/// Asks again before what takes something away
pub fn sure(id: &str, title: &str, why: &str, action: &str, fields: &[(&str, &str)]) -> Html {
    let body = html! {
        p.weak { (why) }
        form method="post" {
            (hidden(fields))
            (ends(id, html! { button.button.danger { (action) } }))
        }
    };
    dialog(id, title, body)
}

/// The roles to choose from, each with what it does
pub fn choices(chosen: Role) -> Html {
    html! {
        fieldset {
            legend.unseen { "Role" }
            @for role in Role::ALL {
                label.choice {
                    input type="radio" name="role" value=(role.name()) checked[role == chosen];
                    span { b { (role.title()) } span.weak { (means(role)) } }
                }
            }
        }
    }
}

/// A role that changes as soon as another is chosen, unless a window `asks` first
pub fn role_form(
    label: &str,
    had: Option<Role>,
    none: bool,
    asks: Option<&str>,
    fields: Html,
) -> Html {
    let form = asks.map(|asks| format!("{asks}-form"));
    html! {
        form.at-once id=[form] method="post" autocomplete="off" data-asks=[asks] {
            (fields)
            select name="role" aria-label=(label) {
                @if none {
                    option value="" data-about="Can't see this library." selected[had.is_none()] { "No access" }
                }
                @for role in Role::ALL {
                    option value=(role.name()) data-about=(means(role)) selected[had == Some(role)] {
                        (role.title())
                    }
                }
            }
            button.button.save { "Save" }
        }
    }
}

// Words

pub fn day(at: Timestamp) -> String {
    at.strftime("%b %-d, %Y").to_string()
}

/// When a device was used, which is kept to the hour
pub fn ago(at: Timestamp) -> String {
    since(Timestamp::now().duration_since(at))
}

fn since(time: SignedDuration) -> String {
    match time.as_hours() {
        ..2 => "Just now".to_owned(),
        hours @ 2..24 => format!("{hours} hours ago"),
        24..48 => "1 day ago".to_owned(),
        hours => format!("{} days ago", hours / 24),
    }
}

/// "1 flight", "1,284 flights"
pub fn count(count: u64, one: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{} {one}{plural}", number(count))
}

pub fn number(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_counts_are_told_in_words() {
        let hours = |hours| since(SignedDuration::from_hours(hours));
        assert_eq!(hours(0), "Just now");
        assert_eq!(hours(23), "23 hours ago");
        assert_eq!(hours(30), "1 day ago");
        assert_eq!(hours(49), "2 days ago");
        assert_eq!(count(1, "flight"), "1 flight");
        assert_eq!(count(0, "flight"), "0 flights");
        assert_eq!(count(1_234_567, "flight"), "1,234,567 flights");
        assert_eq!(number(100), "100");
    }
}
