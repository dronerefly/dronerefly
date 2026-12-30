//! The keys of the app, and the menus of its window's system: what they do is in both.

use std::rc::Rc;

#[cfg(not(target_arch = "wasm32"))]
use nsh_core::desktop::MenuRole;
#[cfg(not(target_arch = "wasm32"))]
use nsh_core::element::desktop::{MenuItem, set_application_menu};
use nsh_core::prelude::*;

#[cfg(not(target_arch = "wasm32"))]
use crate::about;
use crate::app::Tabs;
#[cfg(not(target_arch = "wasm32"))]
use crate::export;
use crate::look::{self, line, rule, small};
#[cfg(not(target_arch = "wasm32"))]
use crate::opening;
#[cfg(not(target_arch = "wasm32"))]
use crate::overview;
#[cfg(not(target_arch = "wasm32"))]
use crate::palette;
#[cfg(not(target_arch = "wasm32"))]
use crate::player::{Player, SPEEDS};
#[cfg(not(target_arch = "wasm32"))]
use crate::preferences::{self, Page};
#[cfg(not(target_arch = "wasm32"))]
use crate::selection::Chosen;
#[cfg(not(target_arch = "wasm32"))]
use crate::settings::settings;

/// Whether the keys are those of a Mac
pub fn mac() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return cfg!(target_os = "macos");
    // The browser may run on any system
    #[cfg(target_arch = "wasm32")]
    return web_sys::window()
        .and_then(|window| window.navigator().platform().ok())
        .is_some_and(|platform| platform.starts_with("Mac"));
}

/// The main key of the system with another one, as it is written
fn with_main(key: &str) -> String {
    match mac() {
        true => format!("⌘{key}"),
        false => format!("Ctrl+{key}"),
    }
}

fn all() -> [(&'static str, Vec<(&'static str, String)>); 3] {
    let key = |key: &str| key.to_owned();
    [
        (
            "Flights",
            vec![
                ("Go to a flight or an action", with_main("K")),
                ("Add flights", with_main("O")),
                ("Export", with_main("E")),
                ("Open the selected flight", key("Enter")),
                ("Select all", with_main("A")),
                ("Show or hide the list", with_main("B")),
                ("Settings", with_main(",")),
                ("Keyboard shortcuts", with_main("/")),
            ],
        ),
        (
            "Playback",
            vec![
                ("Play or pause", key("Space")),
                ("10 s back", key("←")),
                ("10 s on", key("→")),
                ("Previous event", key("Shift ←")),
                ("Next event", key("Shift →")),
                ("Small or large timeline", key("T")),
            ],
        ),
        (
            "Views",
            vec![
                ("Overview", key("0")),
                ("Views of the flight", key("1 to 9")),
                ("Leave an enlarged panel", key("Esc")),
                ("Close the tab", key("W")),
            ],
        ),
    ]
}

/// The keys, in a dialog
pub fn show(tabs: &Rc<Tabs>) {
    tabs.dialogs.show("Keyboard shortcuts", 660.0, || {
        let [flights, playback, views] = all().map(|(name, keys)| {
            let rows = keys.into_iter().enumerate().map(|(index, (name, key))| {
                view().when(index > 0, |v| v.child(rule())).child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .h(px(30.0))
                        .child(text(name))
                        .child(small(key).font_weight(FontWeight::MEDIUM)),
                )
            });
            view()
                .gap(px(6.0))
                .child(small(name).font_weight(FontWeight::MEDIUM))
                .child(
                    view()
                        .px(px(12.0))
                        .border_1()
                        .border_color(line())
                        .rounded(px(look::RADIUS))
                        .children(rows),
                )
        });
        let column = || view().flex_1().min_w(px(0.0)).gap(px(14.0));
        view()
            .flex_row()
            .px(px(20.0))
            .pb(px(20.0))
            .gap(px(20.0))
            .child(column().child(flights))
            .child(column().child(playback).child(views))
    });
}

/// The menu bar, on the systems that have one: it follows the flight shown. The keys without the
/// main key of the system are left out of it: it would take them from what is typed.
#[cfg(not(target_arch = "wasm32"))]
pub fn menus(tabs: &Rc<Tabs>, chosen: Chosen) {
    let tabs = tabs.clone();
    effect(move || {
        let menus = vec![
            MenuItem::submenu("DroneRefly", ours(&tabs)),
            MenuItem::submenu("File", file(&tabs, chosen)),
            MenuItem::submenu(
                "Edit",
                [
                    MenuItem::role(MenuRole::Undo),
                    MenuItem::role(MenuRole::Redo),
                    MenuItem::separator(),
                    MenuItem::role(MenuRole::Cut),
                    MenuItem::role(MenuRole::Copy),
                    MenuItem::role(MenuRole::Paste),
                    MenuItem::role(MenuRole::SelectAll),
                ],
            ),
            MenuItem::submenu("View", views(&tabs, chosen)),
            MenuItem::submenu("Playback", playback(&tabs)),
            MenuItem::submenu(
                "Window",
                [
                    MenuItem::role(MenuRole::Minimize),
                    MenuItem::role(MenuRole::Zoom),
                    MenuItem::separator(),
                    MenuItem::role(MenuRole::Close),
                ],
            ),
            MenuItem::submenu(
                "Help",
                [
                    act(&tabs, "Keyboard Shortcuts", show).shortcut("mod+/"),
                    MenuItem::new("DroneRefly on GitHub").on_select(about::source),
                ],
            ),
        ];
        set_application_menu(menus);
    });
}

/// Something to do, but not to what is under a dialog
#[cfg(not(target_arch = "wasm32"))]
fn act(tabs: &Rc<Tabs>, name: impl Into<String>, act: impl Fn(&Rc<Tabs>) + 'static) -> MenuItem {
    let of = tabs.clone();
    MenuItem::new(name)
        .disabled(tabs.dialogs.shows())
        .on_select(move || act(&of))
}

#[cfg(not(target_arch = "wasm32"))]
fn ours(tabs: &Rc<Tabs>) -> Vec<MenuItem> {
    vec![
        act(tabs, "About DroneRefly", about::show),
        MenuItem::separator(),
        act(tabs, "Settings…", |tabs| {
            preferences::open(tabs, Page::General);
        })
        .shortcut("mod+,"),
        MenuItem::separator(),
        MenuItem::role(MenuRole::Hide),
        MenuItem::role(MenuRole::HideOthers),
        MenuItem::role(MenuRole::ShowAll),
        MenuItem::separator(),
        MenuItem::role(MenuRole::Quit),
    ]
}

#[cfg(not(target_arch = "wasm32"))]
fn file(tabs: &Rc<Tabs>, chosen: Chosen) -> Vec<MenuItem> {
    let is_open = tabs.shown.get().is_some();
    let none = !is_open && chosen.with(Vec::is_empty);
    let busy = tabs.dialogs.shows();
    vec![
        act(tabs, "Add Flights…", opening::pick).shortcut("mod+o"),
        act(tabs, "Export…", move |tabs| {
            export::ask(tabs, tabs.at_hand(chosen));
        })
        .shortcut("mod+e")
        .disabled(none || busy),
        MenuItem::separator(),
        act(tabs, "Close Tab", Tabs::close_shown).disabled(!is_open || busy),
    ]
}

#[cfg(not(target_arch = "wasm32"))]
fn views(tabs: &Rc<Tabs>, chosen: Chosen) -> Vec<MenuItem> {
    let shown = tabs.shown_now();
    let mut items = vec![act(tabs, "Overview", |tabs| tabs.show(None)).checked(shown.is_none())];
    if let Some(flight) = shown {
        let names = flight.names().into_iter().enumerate();
        items.extend(names.map(|(index, (name, on))| {
            let flight = flight.clone();
            act(tabs, name, move |_| flight.show(index)).checked(on)
        }));
    }
    let (timeline, on_map) = (settings().timeline, settings().overview.get().map);
    let is_map = |map: bool| tabs.shown.get().is_none() && on_map == map;
    items.extend([
        MenuItem::separator(),
        act(tabs, "Totals of the Flights", |tabs| {
            overview::show(tabs, false)
        })
        .checked(is_map(false)),
        act(tabs, "Map of the Flights", |tabs| {
            overview::show(tabs, true)
        })
        .checked(is_map(true)),
        MenuItem::separator(),
        act(tabs, "Go to…", move |tabs| palette::turn(tabs, chosen)).shortcut("mod+k"),
        act(tabs, "Flight List", |tabs| tabs.turn_list())
            .shortcut("mod+b")
            .checked(tabs.list.get() && !tabs.is_enlarged()),
        act(tabs, "Small Timeline", move |_| {
            timeline.update(|timeline| timeline.short = !timeline.short);
        })
        .checked(timeline.with(|timeline| timeline.short)),
        MenuItem::separator(),
        MenuItem::role(MenuRole::ToggleFullScreen),
    ]);
    items
}

#[cfg(not(target_arch = "wasm32"))]
fn playback(tabs: &Rc<Tabs>) -> Vec<MenuItem> {
    use dronerefly_session::Direction;

    let player = tabs.shown_now().map(|flight| flight.player.clone());
    let none = player.is_none() || tabs.dialogs.shows();
    let does = |name: &str, act: fn(&Rc<Player>)| {
        let player = player.clone();
        MenuItem::new(name).disabled(none).on_select(move || {
            if let Some(player) = &player {
                act(player);
            }
        })
    };
    let plays = player.as_ref().is_some_and(|player| player.playing.get());
    let now = player.as_ref().map(|player| player.speed.get());
    let speeds = SPEEDS.map(|speed| {
        let player = player.clone();
        MenuItem::new(crate::timebar::speed_text(speed))
            .disabled(none)
            .checked(now == Some(speed))
            .on_select(move || {
                if let Some(player) = &player {
                    player.set_speed(speed);
                }
            })
    });
    vec![
        does(if plays { "Pause" } else { "Play" }, Player::toggle),
        MenuItem::separator(),
        does("10 s Back", |player| player.skip(-10.0)),
        does("10 s On", |player| player.skip(10.0)),
        does("Previous Event", |player| player.step(Direction::Previous)),
        does("Next Event", |player| player.step(Direction::Next)),
        MenuItem::separator(),
        MenuItem::submenu("Speed", speeds),
    ]
}
