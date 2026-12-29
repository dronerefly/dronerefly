//! What shows beside the list while no flight does: the totals of the library, where to begin with
//! an empty one, or why it doesn't open.

use std::rc::Rc;

use dronerefly_library::LibraryError;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::flights::EXAMPLES;
use crate::held::{is_here, told};
use crate::icons::{self, icon, logo};
use crate::look::{self, line};
use crate::menu::button;
use crate::opening;
use crate::overview::overview;
use crate::shelf::State;

pub fn start(tabs: &Rc<Tabs>) -> AnyElement {
    let tabs = tabs.clone();
    let (state, stats) = (tabs.shelf.state, tabs.shelf.stats);
    dynamic(move || match state.get() {
        State::Opening => view().into_element(),
        State::Closed(error) => closed(&tabs, &error).into_element(),
        State::Open => stats.with(|stats| match stats.total.flights {
            0 => welcome(&tabs).into_element(),
            _ => overview(&tabs, stats).into_element(),
        }),
    })
    .into_element()
}

fn middle(title: impl Into<String>, says: impl Into<String>) -> View {
    view()
        .w(px(460.0))
        .max_w(percentage(0.9))
        .items_center()
        .gap(px(8.0))
        .child(logo().size(px(44.0)).mb(px(8.0)))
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
            .on_press(move || tabs.try_example(title, file))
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

/// What happens, that nothing is lost, and what to do
fn closed(tabs: &Rc<Tabs>, error: &LibraryError) -> View {
    let elsewhere = matches!(error, LibraryError::InUse(computer) if !is_here(computer));
    let says = match error {
        LibraryError::InUse(_) if !elsewhere => {
            "Another DroneRefly has it open on this computer. Close it, then try again."
        }
        LibraryError::InUse(_) => {
            "One program at a time writes in a library. Close it there first. If it isn't open \
             there any more, open it here."
        }
        LibraryError::Newer => "Your flights are safe: this version only can't read them.",
        _ => "Your logs are left as they are.",
    };
    let (again, take) = (tabs.shelf.clone(), tabs.shelf.clone());
    let mut buttons = view().flex_row().gap(px(8.0)).mt(px(10.0));
    buttons = buttons.child(button("Try again", true, move || again.open(false)));
    if elsewhere {
        buttons = buttons.child(button("Open it here", false, move || take.open(true)));
    }
    centered(middle(told(error), says).child(buttons))
}
