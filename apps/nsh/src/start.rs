//! What shows beside the list while no flight does: the totals of the library, where to begin with
//! an empty one, or why it doesn't open.

use std::rc::Rc;

use dronerefly_library::LibraryError;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::button;
use crate::flights::EXAMPLES;
#[cfg(not(target_arch = "wasm32"))]
use crate::held::is_here;
use crate::held::told;
use crate::icons::{self, icon, logo};
#[cfg(not(target_arch = "wasm32"))]
use crate::look::small;
use crate::look::{self, Clicked, line};
use crate::opening::{self, LogFile};
use crate::overview::overview;
use crate::server_pages;
use crate::shelf::State;

/// How often the folder of a library that isn't there is looked for
#[cfg(not(target_arch = "wasm32"))]
const BACK: std::time::Duration = std::time::Duration::from_secs(2);

/// A library that opens before says nothing of it
const LATE: std::time::Duration = std::time::Duration::from_millis(400);

pub fn start(tabs: &Rc<Tabs>) -> AnyElement {
    let tabs = tabs.clone();
    let (state, stats) = (tabs.shelf.state, tabs.shelf.stats);
    // What shows the flights stays as they change
    let empty = computed(move || stats.with(|stats| stats.total.flights == 0));
    dynamic(move || match state.get() {
        State::Opening => working(&tabs).into_element(),
        State::Closed(error) => closed(&tabs, &error).into_element(),
        State::Open if empty.get() => welcome(&tabs).into_element(),
        State::Open => overview(&tabs).into_element(),
    })
    .into_element()
}

fn middle(title: impl Into<String>, says: impl Into<String>) -> View {
    middle_under(logo().size(px(44.0)), title, says)
}

fn middle_under(mark: Svg, title: impl Into<String>, says: impl Into<String>) -> View {
    view()
        .w(px(460.0))
        .max_w(percentage(0.9))
        .items_center()
        .gap(px(8.0))
        .child(mark.mb(px(8.0)))
        .child(
            text(title.into())
                .text_size(px(19.0))
                .line_height(px(26.0))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(
            text(says.into())
                .text_center()
                .line_height(px(20.0))
                .text_color(look::ink_2()),
        )
}

fn centered(content: View) -> View {
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .child(content)
}

/// An empty library
fn welcome(tabs: &Rc<Tabs>) -> View {
    if let Some(on) = tabs.libraries.shown_on() {
        let host = untracked(|| tabs.libraries.called(&on.server));
        if !tabs.shelf.can.with_untracked(|can| can.add) {
            let says = "Its flights show up here once someone adds some.";
            return centered(middle("No flight here yet", says));
        }
        let pick = tabs.clone();
        let says = format!(
            "Drop its log anywhere in this window. It goes to {host}, for all the members of this \
             library."
        );
        let choose = button("Choose files", true, move || opening::pick(&pick));
        return centered(middle("Add a flight", says).child(view().mt(px(10.0)).child(choose)));
    }
    let says = if cfg!(target_arch = "wasm32") {
        "Drop its log anywhere in this page. It is read here, in your browser, and sent nowhere."
    } else {
        "Drop its log anywhere in this window. It joins your library, on this computer, and you \
         find it again."
    };
    let pick = tabs.clone();
    let samples = EXAMPLES.into_iter().take(3).map(|(title, file)| {
        let tabs = tabs.clone();
        view()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .h(px(38.0))
            .px(px(14.0))
            .border_t_1()
            .border_color(line())
            .hover(|s| s.bg(look::hover()))
            .label(title)
            .on_click(move || opening::open(&tabs, vec![LogFile::Example(title, file)]))
            .child(icon(icons::FLIGHT).size(px(16.0)).text_color(look::ink_3()))
            .child(text(title))
    });
    centered(
        middle("Replay a flight", says)
            .child(
                view()
                    .mt(px(10.0))
                    .child(button("Choose files", true, move || opening::pick(&pick))),
            )
            .child(
                view()
                    .mt(px(26.0))
                    .w(px(320.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(line())
                    .bg(look::PANEL)
                    .overflow_hidden()
                    .child(
                        text("Or try one of these")
                            .px(px(14.0))
                            .py(px(9.0))
                            .text_color(look::ink_2()),
                    )
                    .children(samples.collect::<Vec<_>>()),
            ),
    )
}

/// What is done to the library, which opens after
fn working(tabs: &Rc<Tabs>) -> View {
    if let Some(on) = tabs.libraries.shown_on() {
        let host = untracked(|| tabs.libraries.called(&on.server));
        // Most answer at once
        let late = signal(false);
        let waits = spawn(async move {
            timer(LATE).await;
            late.set(true);
        });
        cleanup(move || waits.cancel());
        let asking = when(late, move || centered(server_pages::asking(&host)));
        return view().flex_1().child(asking);
    }
    #[cfg(not(target_arch = "wasm32"))]
    return upkeep(tabs);
    #[cfg(target_arch = "wasm32")]
    view()
}

#[cfg(not(target_arch = "wasm32"))]
fn upkeep(tabs: &Rc<Tabs>) -> View {
    use crate::upkeep::{Kind, bar, on};

    let current = tabs.libraries.current;
    let tabs = tabs.clone();
    view().flex_1().child(dynamic(move || {
        let path = current.get();
        let on = on(&tabs, &path, &[Kind::Move, Kind::Repair]);
        on().then(|| centered(view().w(px(460.0)).max_w(percentage(0.9)).child(bar(&tabs))))
    }))
}

/// What happens, that nothing is lost, and what to do
fn closed(tabs: &Rc<Tabs>, error: &LibraryError) -> View {
    let told = match tabs.libraries.shown_on() {
        Some(on) => Some(server_pages::closed(tabs, &on, error)),
        None if tabs.libraries.served => Some(server_pages::nothing(tabs, error)),
        None => None,
    };
    if let Some((mark, title, says, buttons)) = told {
        let mark = icon(mark).size(px(44.0)).text_color(look::WARNING);
        let buttons = view()
            .flex_row()
            .gap(px(8.0))
            .mt(px(10.0))
            .children(buttons);
        return centered(middle_under(mark, title, says).child(buttons));
    }
    not_open(tabs, error)
}

#[cfg(target_arch = "wasm32")]
fn not_open(_: &Rc<Tabs>, error: &LibraryError) -> View {
    centered(middle(told(error), "Reload this page to begin again."))
}

/// The library of a folder doesn't open
#[cfg(not(target_arch = "wasm32"))]
fn not_open(tabs: &Rc<Tabs>, error: &LibraryError) -> View {
    use crate::folders::locate;
    use crate::libraries::again;

    let name = tabs.shelf.name.get_untracked();
    let elsewhere = matches!(error, LibraryError::InUse(computer) if !is_here(computer));
    let away = matches!(error, LibraryError::Unavailable(_));
    let damaged = matches!(error, LibraryError::Damaged(_));
    let path = tabs.libraries.current.get_untracked();
    let title = match error {
        LibraryError::Unavailable(_) => format!("{name} can't be found"),
        LibraryError::InUse(_) if !elsewhere => format!("{name} is open in another window"),
        LibraryError::InUse(computer) => format!("{name} is open on {computer}"),
        LibraryError::Newer => format!("{name} was made by a newer version"),
        LibraryError::Damaged(_) => format!("The database of {name} is damaged"),
        _ => format!("{name} doesn't open"),
    };
    let says = match error {
        LibraryError::Unavailable(_) => {
            "Its folder isn't there. If it is on a disk, plug it in and the library opens by \
             itself. If it was moved, tell where it is now."
                .to_owned()
        }
        LibraryError::InUse(_) if !elsewhere => {
            "Another DroneRefly has it open on this computer. Close it, then try again.".to_owned()
        }
        LibraryError::InUse(_) => {
            "One program at a time writes in a library. Close it there first. If it isn't open \
             there any more, open it here."
                .to_owned()
        }
        LibraryError::Newer => {
            "Update DroneRefly to open it. The library isn't changed.".to_owned()
        }
        LibraryError::Damaged(_) => {
            let backups = dronerefly_library_local::backup_days(&path).unwrap_or_default();
            let from = match backups.into_iter().max() {
                Some(day) => format!(
                    "The library can be made again from its backup of {} and the logs added since. \
                     Names, tags and notes written after it are lost.",
                    day.strftime("%-d %B")
                ),
                None => "There is no backup: the library can be made again from its logs, without \
                         the names, tags and notes."
                    .to_owned(),
            };
            format!("The logs are separate files, left as they are. {from}")
        }
        error => told(error),
    };
    let retried = tabs.clone();
    let mut buttons = view().flex_row().gap(px(8.0)).mt(px(10.0));
    if away {
        let of = tabs.clone();
        buttons = buttons.child(button("Locate the folder", true, move || locate(&of)));
    }
    if damaged {
        let of = tabs.clone();
        buttons = buttons.child(button("Repair the library", true, move || {
            crate::upkeep::repair(&of);
        }));
    }
    buttons = buttons.child(button("Try again", !away && !damaged, move || {
        again(&retried, false)
    }));
    if elsewhere {
        let of = tabs.clone();
        buttons = buttons.child(button("Open it here", false, move || again(&of, true)));
    }
    let mut content = middle(title, says).child(buttons);
    if damaged {
        let says = "The damaged database is kept beside: nothing is erased.";
        content = content.child(small(says).mt(px(10.0)));
    }
    if away {
        content = content.child(
            small(path.display().to_string())
                .mt(px(10.0))
                .text_color(look::ink_3()),
        );
        // Until this screen goes
        let of = tabs.clone();
        let waits = spawn(async move {
            loop {
                timer(BACK).await;
                let path = path.clone();
                let back = move || dronerefly_library_local::is_library(&path);
                if nsh_core::element::blocking(back).await.unwrap_or(false) {
                    break;
                }
            }
            again(&of, false);
        });
        cleanup(move || waits.cancel());
    }
    centered(content)
}
