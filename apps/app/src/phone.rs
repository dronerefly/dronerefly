//! The app on a phone, in a browser: the flights, then one of them, a panel at a time. It reads
//! them: what is written, set or exported is on a computer.

use std::rc::Rc;

use dronerefly_flight_display::{Length, Speed};
use nsh_core::platform::Os;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::flight::{self, Say};
use crate::gallery::gallery;
use crate::icons::{self, icon_of, logo};
use crate::info::written;
use crate::libraries;
use crate::list::list;
use crate::look::{self, CONTENT, WARNING, small};
use crate::menu::{Row, drops, menu_under};
use crate::opening;
use crate::settings::settings;
use crate::shelf::State;
use crate::start::start;

/// Narrower or lower than this, in points, a window is the screen of a phone
const NARROW: f32 = 600.0;
const LOW: f32 = 450.0;
/// What a finger presses
const TOUCH: f32 = 44.0;
/// The bar over the list
const HEAD: f32 = 52.0;

/// Followed: a phone may be turned, and the window of a browser made smaller
pub fn is_phone() -> bool {
    let size = window();
    os() == Os::Web && (size.width.0 < NARROW || size.height.0 < LOW)
}

/// A phone on its side
pub fn is_lying() -> bool {
    let size = window();
    is_phone() && size.width > size.height
}

/// The flights, or the one opened
pub fn content(tabs: &Rc<Tabs>, say: &Say) -> View {
    let (shown, open) = (tabs.shown, tabs.open);
    let (of, say) = (tabs.clone(), say.clone());
    let flights = each(
        move || open.get(),
        |opened| opened.entry.id,
        move |opened, _| {
            let opened = opened.get_untracked();
            let id = opened.entry.id;
            let tabs = of.clone();
            let back = move || tabs.show(None);
            flight::on_phone(&opened, of.dialogs, written(&of, id), say.clone(), back)
                .style_when(move || shown.get() != Some(id), |s| s.hidden())
        },
    );
    view()
        .flex_1()
        .min_h(px(0.0))
        .bg(CONTENT)
        .text_size(px(15.0))
        .line_height(px(20.0))
        // Clear of what the phone puts over the page
        .inset_padding(safe_area)
        .child(home(tabs).style_when(move || shown.get().is_some(), |s| s.hidden()))
        .child(flights)
}

fn home(tabs: &Rc<Tabs>) -> View {
    let (state, stats) = (tabs.shelf.state, tabs.shelf.stats);
    let has_some =
        move || state.get() == State::Open && stats.with(|stats| stats.total.flights > 0);
    let (of, first, listed) = (tabs.clone(), tabs.clone(), tabs.clone());
    let is_empty = computed(move || of.is_empty());
    let tabs = tabs.clone();
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(library(&tabs))
        .child(when(is_empty, move || gallery(&first)))
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .style_when(move || is_empty.get(), |s| s.hidden())
                .child(when(has_some, move || list(&listed)).otherwise(move || start(&tabs))),
        )
}

/// The library whose flights are listed: it drops the others, if there are some
fn library(tabs: &Rc<Tabs>) -> View {
    let (name, places) = (tabs.shelf.name, tabs.libraries.places);
    let of = tabs.clone();
    let is_empty = computed(move || of.is_empty());
    let trouble = {
        let tabs = tabs.clone();
        computed(move || libraries::trouble(&tabs))
    };
    let named = move || {
        // There is no flight to name them
        text(move || match is_empty.get() {
            true => "DroneRefly".into(),
            false => SharedString::from(name.get()),
        })
        .flex_shrink_1()
        .text_size(px(17.0))
        .font_weight(FontWeight::SEMIBOLD)
        .number_of_lines(1u32)
    };
    let of = tabs.clone();
    let names = when(
        move || places.with(|places| places.len() > 1),
        move || {
            let of = of.clone();
            let button = view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .h(px(TOUCH))
                .px(px(6.0))
                .child(named())
                .child(drops().flex_none());
            menu_under(button, "Library", false, move || libraries::shown_rows(&of))
        },
    )
    .otherwise(move || view().px(px(6.0)).child(named()));
    view()
        .flex_row()
        .items_center()
        .flex_none()
        .gap(px(2.0))
        .h(px(HEAD))
        .pl(px(12.0))
        .pr(px(6.0))
        .child(logo().size(px(26.0)).flex_none())
        .child(view().flex_shrink_1().min_w(px(0.0)).child(names))
        .child(
            small(move || SharedString::from(trouble.get().unwrap_or_default()))
                .text_color(WARNING),
        )
        .child(view().flex_1())
        .child(menu(tabs))
}

/// All there is to do or to set on a phone
fn menu(tabs: &Rc<Tabs>) -> View {
    let button = view()
        .size(px(TOUCH))
        .items_center()
        .justify_center()
        .child(
            icon_of(|| icons::DOTS)
                .size(px(18.0))
                .text_color(look::ink_2()),
        );
    let tabs = tabs.clone();
    menu_under(button, "Menu", false, move || rows(&tabs))
}

fn rows(tabs: &Rc<Tabs>) -> Vec<Row> {
    let mut rows = Vec::new();
    if tabs.shelf.can.with(|can| can.add) {
        let of = tabs.clone();
        rows.push(Row::act(icons::LOG, "Add flights", "", move || {
            opening::pick(&of);
        }));
        #[cfg(target_arch = "wasm32")]
        if !tabs.libraries.served {
            let of = tabs.clone();
            rows.push(Row::act(icons::GLOBE, "Open from URL", "", move || {
                crate::links::ask(&of);
            }));
        }
        rows.push(Row::Line);
    }
    let units = settings().units;
    let now = units.get();
    rows.push(Row::Heading("Units".into()));
    for (name, length, speed) in [
        ("Meters, m/s", Length::Meters, Speed::MetersPerSecond),
        ("Meters, km/h", Length::Meters, Speed::KilometersPerHour),
        ("Feet, mph", Length::Feet, Speed::MilesPerHour),
    ] {
        let on = now.length == length && now.speed == speed;
        rows.push(Row::choice(name, on, move || {
            units.update(|units| {
                units.length = length;
                units.speed = speed;
            });
        }));
    }
    if tabs.libraries.served {
        let account = libraries::account_rows(tabs);
        if !account.is_empty() {
            rows.push(Row::Line);
            rows.extend(account);
        }
    }
    rows
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use nsh_core::platform::Idiom;
    use nsh_engine::{EngineConfig, Root};
    use nsh_testing::{Headless, TouchAction, TouchPointer};

    use crate::app::App;
    use crate::app::tests::{WAIT, fixture};

    fn start() -> Headless {
        let mut config = EngineConfig::new(Root::of::<App>());
        config.viewport = nsh_core::prelude::size(super::px(390.0), super::px(844.0));
        config.environment.os = super::Os::Web;
        config.environment.idiom = Idiom::Phone;
        Headless::start(config).unwrap()
    }

    fn with_logs(names: &[&str]) -> Headless {
        let mut app = start();
        app.wait_for("Explore a flight").unwrap();
        let logs = names.iter().map(|name| fixture(name)).collect();
        app.on_open_dialog(logs).unwrap();
        app.press("label:Menu").unwrap();
        app.press("label:Add flights").unwrap();
        app
    }

    fn at(x: f32, y: f32) -> nsh_core::Point<super::Points> {
        super::point(super::px(x), super::px(y))
    }

    /// Two fingers on what a selector names, which go from two places to two others
    fn two(app: &mut Headless, target: &str, from: [f32; 2], to: [f32; 2]) {
        let finger = |id: u32| {
            let (from, to) = (from[id as usize], to[id as usize]);
            let down = TouchAction::Down {
                target: target.to_owned(),
                position: Some(at(from, 30.0)),
            };
            let moves = (1..=4).map(|step| TouchAction::Move {
                position: at(from + (to - from) * step as f32 / 4.0, 30.0),
            });
            let up = TouchAction::Up;
            TouchPointer::new(id, [down].into_iter().chain(moves).chain([up]).collect())
        };
        app.touch(&[finger(0), finger(1)]).unwrap();
    }

    #[test]
    fn a_phone_shows_the_flights_then_one_of_them_a_panel_at_a_time() {
        let mut app = with_logs(&["v8_mavicpro.txt", "v11_spark.txt"]);
        app.wait_for("id:list >> label:v11_spark").unwrap();
        // What it doesn't do
        for name in ["Settings", "Overview", "Hide sidebar", "Trash"] {
            let there = app.screen().count(&format!("label:{name}"));
            assert_eq!(there, Ok(0), "{name}");
        }
        app.press("id:list >> label:v11_spark").unwrap();
        app.wait_for("id:map").unwrap();
        app.wait_for("id:name >> text:v11_spark").unwrap();
        assert_eq!(app.screen().count("id:lanes"), Ok(0));
        app.press("label:Flight states").unwrap();
        app.wait_for("id:lanes").unwrap();
        // The same panel in the next flight, and in the view once back in it
        app.press("label:Back to flights").unwrap();
        app.press("id:list >> label:v8_mavicpro").unwrap();
        app.wait_for("8:18").unwrap();
        app.wait_for("id:lanes").unwrap();
        // Which takes the place of the first
        assert_eq!(app.screen().count("label:View"), Ok(1));
        app.press("label:View").unwrap();
        app.press("label:Path").unwrap();
        app.wait_for_gone("id:lanes", WAIT).unwrap();
        app.press("label:View").unwrap();
        app.press("label:Flight").unwrap();
        app.wait_for("id:lanes").unwrap();
        app.press("label:Back to flights").unwrap();
        app.wait_for("id:list >> label:v11_spark").unwrap();
    }

    #[test]
    fn menus_come_up_from_the_bottom_of_a_phone() {
        let mut app = with_logs(&["v8_mavicpro.txt", "v11_spark.txt"]);
        app.wait_for("id:list >> label:v11_spark").unwrap();
        let bottom = |app: &Headless, of: &str| {
            let at = app.screen().layout(of).unwrap().unwrap().bounds;
            at.origin.y.0 + at.size.height.0
        };
        app.press("label:Sort").unwrap();
        app.wait_for("label:Flight time").unwrap();
        assert!(bottom(&app, "label:Height") > 780.0);
        app.press("label:Flight time").unwrap();
        app.wait_for_gone("label:Date added", WAIT).unwrap();
        app.press("label:Filter").unwrap();
        app.wait_for("label:Without date").unwrap();
        app.press("label:Profesor").unwrap();
        app.press("label:Show flights").unwrap();
        app.wait_for_gone("label:Without date", WAIT).unwrap();
        app.wait_for_gone("id:list >> label:v8_mavicpro", WAIT)
            .unwrap();
    }

    #[test]
    fn a_phone_on_its_side_gives_the_map_the_whole_screen() {
        let mut app = start();
        app.wait_for("Explore a flight").unwrap();
        app.press("label:Front Range foothills").unwrap();
        app.wait_for("id:map").unwrap();
        let size = |w: f32, h: f32| nsh_core::prelude::size(super::px(w), super::px(h));
        app.set_viewport(size(844.0, 390.0)).unwrap();
        app.wait_for("label:Display").unwrap();
        let map = |app: &Headless| {
            app.screen()
                .layout("id:map >> id:map")
                .unwrap()
                .unwrap()
                .bounds
                .size
        };
        assert_eq!(map(&app), size(844.0, 390.0));
        // Without the row of the name, the way back is still there
        assert_eq!(app.screen().count("id:name"), Ok(0));
        assert_eq!(app.screen().count("label:Back to flights"), Ok(1));
        // Turned back, it is between what goes with it
        app.set_viewport(size(390.0, 844.0)).unwrap();
        app.wait_for("id:map").unwrap();
        assert!(map(&app).height.0 <= 844.0 - 88.0 - 48.0);
        app.set_viewport(size(844.0, 390.0)).unwrap();
        app.press("label:Display").unwrap();
        app.wait_for("label:Camera").unwrap();
        // Lower than the panel, which scrolls under its name
        let top = |app: &Headless| {
            let name = app.screen().layout("role:dialog >> text:Display");
            name.unwrap().unwrap().bounds.origin.y.0
        };
        assert!((0.0..100.0).contains(&top(&app)), "{}", top(&app));
        app.press_key("escape").unwrap();
        app.wait_for_gone("label:Camera", WAIT).unwrap();
    }

    #[test]
    fn two_fingers_on_the_time_leave_the_playhead_where_it_was() {
        let mut app = start();
        app.wait_for("Explore a flight").unwrap();
        app.press("label:Front Range foothills").unwrap();
        app.wait_for("label:Flight states").unwrap();
        app.press("label:Flight states").unwrap();
        app.wait_for("id:lanes").unwrap();
        two(&mut app, "id:lanes", [150.0, 250.0], [110.0, 340.0]);
        app.wait_for("0:00").unwrap();
    }
}
