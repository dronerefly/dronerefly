//! What the app is, who made it, and which copy this one is.

use std::rc::Rc;

use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::button;
use crate::icons::logo;
use crate::look::{self, rule, small};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// Written by `build.rs`
const COMMIT: &str = env!("DRONEREFLY_COMMIT");
const TARGET: &str = env!("DRONEREFLY_TARGET");

/// The words of the site's home page
const TAGLINE: &str = "Refly every flight. On your machine.";
const PITCH: &str = "Replay your drone logs in 3D and understand everything they hold, from DJI, \
                     ArduPilot, Betaflight, Parrot and more. Open source, nothing uploaded.";
/// The first asked by the license of the map in the app, with which the local time of a flight is
/// found. The makers are named for the logs the app reads.
const NOTES: [&str; 2] = [
    "Time zones: © OpenStreetMap contributors, under the ODbL.",
    "Not affiliated with DJI or any other drone maker.",
];

/// Opens where the code is, in the browser
pub fn source() {
    drop(open_url(REPOSITORY));
}

pub fn show(tabs: &Rc<Tabs>) {
    tabs.dialogs.show("About DroneRefly", 460.0, content);
}

fn content() -> View {
    let version = match COMMIT {
        "" => VERSION.to_owned(),
        commit => format!("{VERSION} ({commit})"),
    };
    let rows = [
        ("Version", version),
        ("Platform", TARGET.to_owned()),
        ("Author", authors(env!("CARGO_PKG_AUTHORS"))),
        ("License", env!("CARGO_PKG_LICENSE").to_owned()),
    ];
    let rows = rows.into_iter().filter(|(_, value)| !value.is_empty());
    let rows = rows.enumerate().map(|(index, (name, value))| {
        view().when(index > 0, |v| v.child(rule())).child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(30.0))
                .child(text(name).text_color(look::ink_2()))
                .child(text(value).selectable(true)),
        )
    });
    view()
        .px(px(20.0))
        .pb(px(20.0))
        .gap(px(16.0))
        .child(
            view()
                .flex_row()
                .gap(px(16.0))
                .child(logo().size(px(56.0)).flex_none())
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap(px(4.0))
                        .child(
                            text(TAGLINE)
                                .text_size(px(15.0))
                                .line_height(px(20.0))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(text(PITCH).text_color(look::ink_2())),
                ),
        )
        .child(view().children(rows))
        .child(view().gap(px(2.0)).children(NOTES.map(small)))
        .child(
            view()
                .flex_row()
                .justify_end()
                .child(button("View on GitHub", false, source)),
        )
}

/// Their names, without their emails: `Name <email>:Other` as Cargo gives them
fn authors(given: &str) -> String {
    let names = given.split(':').filter_map(|one| one.split('<').next());
    let names = names.map(str::trim).filter(|name| !name.is_empty());
    names.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authors_are_told_without_their_emails() {
        assert_eq!(authors("Ada <a@b.c>:Bo"), "Ada, Bo");
        assert_eq!(authors(""), "");
    }
}
