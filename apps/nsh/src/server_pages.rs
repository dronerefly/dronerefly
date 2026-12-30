//! What is shown about a server: its libraries in the settings, one that doesn't open, the bar of
//! what is seen without a network, and two notes written at the same time.

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::rc::Rc;

use dronerefly_library::{Edit, Fields, LibraryError, Was};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use nsh_base::ButtonElement;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::button;
use crate::held::told;
use crate::icons::{self, icon};
use crate::libraries::{self, Place};
use crate::list::count;
use crate::look::{self, SUNKEN, line, small};
#[cfg(not(target_arch = "wasm32"))]
use crate::preferences::weight;
use crate::preferences::{Page, group, page, row};
use crate::servers::{self, OnServer, Server, open_page};
use crate::shelf::{Change, Clash, State};

/// "today, 14:32", "24 December 2026, 09:10"
fn when_seen(at: Timestamp) -> String {
    let zone = TimeZone::system();
    let now = Timestamp::now().to_zoned_datetime(zone.clone());
    let at = at.to_zoned_datetime(zone);
    let time = at.strftime("%H:%M");
    match at.date() == now.date() {
        true => format!("today, {time}"),
        false => format!("{}, {time}", at.strftime("%-d %B %Y")),
    }
}

/// Under the list, while the server can't be reached: how old what is shown is
pub fn offline(tabs: &Rc<Tabs>) -> View {
    let (away, trying) = (tabs.shelf.away, tabs.shelf.trying);
    let of = tabs.clone();
    view().flex_none().child(when(
        move || away.with(Option::is_some),
        move || {
            let of = of.clone();
            let says = move || {
                let seen = away.get().and_then(|away| away.seen);
                let seen = seen.map_or(String::new(), |at| format!("As of {}. ", when_seen(at)));
                SharedString::from(format!("{seen}You can look, not change."))
            };
            view()
                .test_id("offline")
                .role(AccessibilityRole::Status)
                .px(px(14.0))
                .py(px(10.0))
                .gap(px(8.0))
                .border_t_1()
                .border_color(line())
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            icon(icons::CLOUD_OFF)
                                .size(px(15.0))
                                .text_color(look::WARNING),
                        )
                        .child(text("Offline").flex_1().font_weight(FontWeight::SEMIBOLD))
                        .child(try_again(trying, move || of.shelf.watch())),
                )
                .child(small(says))
        },
    ))
}

fn try_again(trying: Signal<bool>, act: impl Fn() + 'static) -> View {
    let act = Rc::new(act);
    view().child(dynamic(move || {
        let act = act.clone();
        let name = if trying.get() {
            "Trying…"
        } else {
            "Try again"
        };
        button(name, false, move || act()).disabled(move || trying.get())
    }))
}

/// An icon, a title, a few words and what to do
pub type Closed = (&'static str, String, String, Vec<ButtonElement>);

/// A library of a server that doesn't open: its icon, why, and what to do
pub fn closed(tabs: &Rc<Tabs>, on: &OnServer, error: &LibraryError) -> Closed {
    let name = tabs.shelf.name.get_untracked();
    let host = untracked(|| tabs.libraries.called(&on.server));
    let of = tabs.clone();
    let again = move |main| {
        let of = of.clone();
        button("Try again", main, move || libraries::again(&of, false))
    };
    match error {
        LibraryError::SignedOut => {
            let (of, address) = (tabs.clone(), on.server.clone());
            let sign_in = button("Sign in", true, move || servers::sign_in(&of, &address));
            (
                icons::CLOUD,
                format!("You are signed out of {host}"),
                format!("Sign in to open {name} and your other libraries there."),
                vec![sign_in],
            )
        }
        LibraryError::NoAccess => {
            let (of, path) = (tabs.clone(), tabs.libraries.current.get_untracked());
            let forget = button("Remove from the list", true, move || {
                libraries::take_off(&of, std::slice::from_ref(&path));
            });
            (
                icons::LOCK,
                format!("You no longer have access to {name}"),
                format!("Someone who manages it on {host} can let you in again."),
                vec![forget, again(false)],
            )
        }
        LibraryError::Unavailable(_) => (
            icons::CLOUD_OFF,
            format!("Can't reach {host}"),
            match cfg!(target_arch = "wasm32") {
                true => "Check your network. It opens as soon as the server answers.",
                false => {
                    "Check your network. Nothing of this library is kept on this computer yet, it \
                     opens as soon as the server answers."
                }
            }
            .to_owned(),
            vec![again(true)],
        ),
        error => (
            icons::CLOUD_OFF,
            format!("{name} doesn't open"),
            told(error),
            vec![again(true)],
        ),
    }
}

/// The server that gave the page, without a library to open: why, and what to do
pub fn nothing(tabs: &Rc<Tabs>, error: &LibraryError) -> Closed {
    let server = tabs
        .libraries
        .servers
        .with_untracked(|all| all.first().cloned());
    let server = server.unwrap_or_default();
    let host = server.title().to_owned();
    let page =
        |name, main, to: Option<String>| to.map(|to| button(name, main, move || open_page(&to)));
    match error {
        LibraryError::SignedOut => {
            let (of, address) = (tabs.clone(), server.address);
            let sign_in = button("Sign in", true, move || servers::sign_in(&of, &address));
            let says = "Sign in to open your libraries there.".to_owned();
            (
                icons::CLOUD,
                format!("You are signed out of {host}"),
                says,
                vec![sign_in],
            )
        }
        LibraryError::NotFound(_) => {
            let make = page("Make a library", true, server.manage);
            let (title, says) = match make.is_some() {
                true => (
                    format!("{host} has no library yet"),
                    "Make the first one on its pages. It then opens here by itself.".to_owned(),
                ),
                false => (
                    "No library is shared with you yet".to_owned(),
                    format!(
                        "Someone who manages {host} can let you in one. It then opens here by \
                         itself."
                    ),
                ),
            };
            let account = page("Your account", false, server.page);
            let buttons = make.into_iter().chain(account).collect();
            (icons::CLOUD, title, says, buttons)
        }
        error => {
            let of = tabs.clone();
            let says = match error {
                LibraryError::Unavailable(_) => {
                    "Check your network. Your libraries open as soon as the server answers."
                        .to_owned()
                }
                error => told(error),
            };
            let again = button("Try again", true, move || servers::enter(&of));
            (
                icons::CLOUD_OFF,
                format!("Can't reach {host}"),
                says,
                vec![again],
            )
        }
    }
}

/// The settings of a library of a server
pub fn a_library(tabs: &Rc<Tabs>, place: &Place, on: &OnServer, shown: Signal<Page>) -> View {
    let Some(server) = untracked(|| tabs.libraries.server(&on.server)) else {
        return page([]);
    };
    let is_current = tabs.libraries.current.get_untracked() == place.path;
    let state = tabs.shelf.state.get_untracked();
    let mut about = Vec::new();
    let manage = on
        .manage
        .clone()
        .map(|to| button("Manage", false, move || open_page(&to)));
    match state {
        State::Open if is_current => {
            let shelf = tabs.shelf.clone();
            let flights = move || {
                let all = shelf.stats.with(|stats| stats.total.flights as usize);
                SharedString::from(count(all))
            };
            let shelf = tabs.shelf.clone();
            let may = move || {
                let can = shelf.can.get();
                match () {
                    () if shelf.away.get().is_some() => "Offline: you can look, not change.",
                    () if can.edit && can.add => "You can add flights, and change them all.",
                    () if can.add => "You can add flights, and change yours.",
                    () => "You can look at the flights, not change them.",
                }
                .to_owned()
            };
            about.push(row(flights, may));
        }
        State::Closed(error) if is_current => {
            let (_, title, says, buttons) = closed(tabs, on, &error);
            about.push(row(title, move || says.clone()).children(buttons));
        }
        _ => {
            let (of, path) = (tabs.clone(), place.path.clone());
            let open = button("Open it", false, move || libraries::switch(&of, &path));
            let says = || "Another library is shown for now.".to_owned();
            about.push(row(place.name.clone(), says).child(open));
        }
    }
    if let Some(manage) = manage {
        let says = || "On the page of the server, in your browser.".to_owned();
        about.push(row("Its name and its members", says).child(manage));
    }
    // What is kept goes with the page
    #[cfg(not(target_arch = "wasm32"))]
    about.push(kept(&place.path));
    page(
        [group("Library", about)]
            .into_iter()
            .chain(about_server(tabs, &server, shown)),
    )
}

/// The server that gave the page can't be taken off
fn about_server(
    tabs: &Rc<Tabs>,
    server: &Server,
    shown: Signal<Page>,
) -> impl Iterator<Item = View> + use<> {
    let removal = (!tabs.libraries.served).then(|| removal(tabs, server, shown));
    [a_server(tabs, server)].into_iter().chain(removal)
}

/// What is kept of a library on this computer
#[cfg(not(target_arch = "wasm32"))]
fn kept(path: &Path) -> View {
    let (size, path) = (signal(None::<u64>), path.to_owned());
    let weigh = {
        let path = path.clone();
        move || {
            let path = path.clone();
            drop(spawn(async move {
                size.set(Some(servers::size(path).await));
            }));
        }
    };
    weigh();
    let says = move || match size.get() {
        None => String::new(),
        Some(0) => "Nothing for now. Flights are kept again as you open them.".to_owned(),
        Some(size) => format!("{}, to open it faster and without a network.", weight(size)),
    };
    let clear = button("Clear", false, move || {
        let (path, weigh) = (path.clone(), weigh.clone());
        drop(spawn(async move {
            let _ = servers::clear(path).await;
            weigh();
        }));
    });
    row("Kept on this computer", says)
        .child(clear.disabled(move || size.get().is_none_or(|size| size == 0)))
}

/// Who is signed in to a server, and their page there
fn a_server(tabs: &Rc<Tabs>, server: &Server) -> View {
    let state = tabs.shelf.state;
    let (tabs, server) = (tabs.clone(), server.clone());
    group(
        "Server",
        [view().child(dynamic(move || {
            // By the user, or by the server
            let now = tabs.libraries.server(&server.address);
            let is_shown = untracked(|| tabs.libraries.shown_on())
                .is_some_and(|on| on.server == server.address);
            let is_closed = matches!(state.get(), State::Closed(LibraryError::SignedOut));
            let out = now.is_some_and(|now| now.is_out) || is_shown && is_closed;
            let (of, address) = (tabs.clone(), server.address.clone());
            let title = tabs.libraries.called(&address);
            if out {
                let host = server.host.clone();
                let says = move || format!("{host}, you are signed out.");
                let sign_in = button("Sign in", true, move || servers::sign_in(&of, &address));
                return row(title, says).child(sign_in);
            }
            let (account, host) = (server.account.clone(), server.host.clone());
            let says = move || match &account {
                Some(name) => format!("{host}, signed in as {name}."),
                None => host.clone(),
            };
            let page = server.page.clone();
            let page = page.map(|to| button("Your account", false, move || open_page(&to)));
            let out = button("Sign out", false, move || {
                servers::sign_out(&of, &address, false);
            });
            row(title, says).children(page).child(out)
        }))],
    )
}

/// A server that offers no library yet
pub fn empty(tabs: &Rc<Tabs>, address: &str, shown: Signal<Page>) -> View {
    let Some(server) = untracked(|| tabs.libraries.server(address)) else {
        return page([]);
    };
    let host = untracked(|| tabs.libraries.called(address));
    let says = move || {
        format!("Someone who manages {host} can let you in one. It then shows up here by itself.")
    };
    let none = row("No library is shared with you yet", says);
    let manage = server.manage.clone();
    let none =
        none.children(manage.map(|to| button("Make one there", false, move || open_page(&to))));
    page(
        [group("Libraries", [none])]
            .into_iter()
            .chain(about_server(tabs, &server, shown)),
    )
}

fn removal(tabs: &Rc<Tabs>, server: &Server, shown: Signal<Page>) -> View {
    let sure = signal(false);
    let (tabs, server) = (tabs.clone(), server.clone());
    group(
        "Remove",
        [view().child(dynamic(move || {
            if !sure.get() {
                let says = || "Its libraries leave the list. They stay on the server.".to_owned();
                return row("Remove the server", says)
                    .child(button("Remove", false, move || sure.set(true)));
            }
            let (of, address) = (tabs.clone(), server.address.clone());
            let says = || {
                "You are signed out and its libraries leave the list. They stay on the server."
                    .to_owned()
            };
            let yes = button("Remove", true, move || {
                servers::sign_out(&of, &address, true);
                shown.set(Page::Library(of.libraries.current.get_untracked()));
            });
            row("Remove this server?", says)
                .child(button("Cancel", false, move || sure.set(false)))
                .child(yes)
        }))],
    )
}

/// Asks which note stays, once two were written at the same time
pub fn settle_clashes(tabs: &Rc<Tabs>) {
    let (clash, tabs) = (tabs.shelf.clash, tabs.clone());
    effect(move || {
        if let Some(asked) = clash.get() {
            clash.set(None);
            untracked(|| ask(&tabs, asked));
        }
    });
}

fn ask(tabs: &Rc<Tabs>, clash: Clash) {
    let (tabs, dialogs) = (tabs.clone(), tabs.dialogs);
    dialogs.show(
        "Someone changed this note while you wrote",
        480.0,
        move || {
            let written = |by: &'static str, note: &str| {
                view().gap(px(4.0)).child(small(by)).child(
                    view()
                        .p(px(10.0))
                        .rounded(px(look::RADIUS))
                        .bg(SUNKEN)
                        .child(text(match note.trim() {
                            "" => "No note".to_owned(),
                            note => note.to_owned(),
                        })),
                )
            };
            let (theirs, mine) = (clash.theirs.trim(), clash.mine.trim());
            let both = match (theirs, mine) {
                ("", one) | (one, "") => one.to_owned(),
                (theirs, mine) => format!("{theirs}\n\n{mine}"),
            };
            let keep = |name: &'static str, main: bool, note: Option<String>| {
                let (tabs, clash) = (tabs.clone(), clash.clone());
                button(name, main, move || {
                    dialogs.close();
                    let settled = tabs.shelf.settled;
                    let Some(note) = note.clone() else {
                        return settled.update(|times| *times += 1);
                    };
                    let edit = Edit {
                        set: Fields {
                            notes: Some(note),
                            ..Fields::default()
                        },
                        was: Some(Was {
                            notes: clash.theirs.clone(),
                        }),
                        ..Edit::default()
                    };
                    let of = tabs.clone();
                    let entries = [clash.entry.clone()];
                    let done = move |changed: Result<(), String>| match changed {
                        Ok(()) => settled.update(|times| *times += 1),
                        Err(why) => of.opening.fail(why),
                    };
                    tabs.shelf.change(&entries, Change::Edit(edit), done);
                })
            };
            view()
                .px(px(20.0))
                .pb(px(18.0))
                .gap(px(12.0))
                .child(text(clash.entry.title.to_string()).font_weight(FontWeight::MEDIUM))
                .child(written("Theirs", theirs))
                .child(written("Yours", mine))
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap(px(8.0))
                        .child(keep("Keep theirs", false, None))
                        .child(keep("Keep mine", false, Some(mine.to_owned())))
                        .child(keep("Keep both", true, Some(both))),
                )
        },
    );
}

/// A server is asked for its library, which nothing is kept of
pub fn asking(host: &str) -> View {
    view()
        .items_center()
        .gap(px(12.0))
        .child(icon(icons::CLOUD).size(px(28.0)).text_color(look::ink_3()))
        .child(text(format!("Asking {host}…")).text_color(look::ink_2()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_seen_today_has_only_its_time() {
        assert!(when_seen(Timestamp::now()).starts_with("today, "));
        let before = when_seen("2025-12-24T12:00:00Z".parse().unwrap());
        assert!(before.starts_with("24 December 2025, "), "{before}");
    }
}
