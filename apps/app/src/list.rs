//! The list of the flights, by month, which a search narrows.

use std::cell::Cell;
use std::rc::Rc;

use dronerefly_flight_display::format::clock;
use dronerefly_library::{FlightState, Sort};
use dronerefly_model::Quantity;
use nsh_core::element::{ImageSrc, after_render, input, list as virtual_list};
use nsh_core::keymap::Modifiers;
use nsh_core::prelude::*;

use crate::acts::Asked;
use crate::app::{BAR, Tabs, library_rows};
use crate::controls::button;
use crate::filter;
use crate::flights::{Entry, MARK, distance, measure, waiting};
use crate::icons::{self, icon, markup};
use crate::info::{color_of, dot};
use crate::look::{
    self, ACCENT, ACCENT_INK, CONTENT, Clicked, ERROR, SUNKEN, WARNING, hint, icon_button, line,
    mono, small,
};
use crate::menu::{Row, drops, menu_at_side, menu_under};
use crate::opening;
use crate::phone::is_phone;
use crate::selection::{Chosen, chosen};
use crate::settings::units;
use crate::shelf::{Shelf, State};
use crate::slide::width;

/// The track of a flight, as large as asked
pub fn mark(entry: &Entry, width: f32) -> View {
    let (path, state) = (entry.mark(), entry.row.state);
    marked(move || path.clone(), move || Some(state), width)
}

/// The track, or in its place why there is none
fn marked(
    path: impl Fn() -> Option<String> + 'static,
    state: impl Fn() -> Option<FlightState> + 'static,
    width: f32,
) -> View {
    let [w, h] = MARK;
    let scale = width / w;
    // As wide on the screen however small it is, and hardly wider when large
    let line = (1.3 * scale.max(1.0)).min(2.2) / scale;
    let path = computed(path);
    let drawing = svg(move || {
        let (path, view_box) = (path.get().unwrap_or_default(), format!("0 0 {w} {h}"));
        ImageSrc::svg_markup(&markup(&view_box, &path, line))
    });
    let sign = computed(move || match state()? {
        // Only another key opens it
        FlightState::Waiting if waiting().1 => Some((icons::KEY, ERROR)),
        FlightState::Waiting => Some((icons::KEY, WARNING)),
        FlightState::Failed => Some((icons::WARNING, WARNING)),
        // Flown without a position
        FlightState::Ready if path.with(Option::is_none) => Some((icons::AIRCRAFT, look::ink_2())),
        FlightState::Ready => None,
    });
    let sign = dynamic(move || {
        let (path, ink) = sign.get()?;
        let size = px((h * scale).min(18.0));
        Some(icon(path).size(size).text_color(ink))
    });
    view()
        .w(px(w * scale))
        .h(px(h * scale))
        .flex_none()
        .child(drawing.size_full().text_color(ACCENT_INK))
        .child(
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .child(sign),
        )
}

/// `1 h 21`, `48 min`
pub fn time_flown(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round() as i64;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, minutes) => format!("{hours} h {minutes:02}"),
    }
}

/// `1 flight`, `4 flights`
pub fn count(flights: usize) -> String {
    format!("{flights} flight{}", if flights == 1 { "" } else { "s" })
}

/// How high they are, in points
const MONTH: f32 = 34.0;
const ROW: f32 = 52.0;
/// The same under a finger
const TALL: f32 = 62.0;

fn row_height() -> f32 {
    match untracked(is_phone) {
        true => TALL,
        false => ROW,
    }
}

/// A line of the list: a month over its flights, or one of them
#[derive(Clone, PartialEq)]
enum Line {
    Month {
        name: String,
        flights: usize,
        time: f64,
    },
    Flight(Rc<Entry>),
}

/// The flights under their months, in the order they come, those without a date first
fn lines(flights: &[Rc<Entry>]) -> Vec<Line> {
    let mut lines = Vec::with_capacity(flights.len());
    let mut flights = flights.to_vec();
    flights.sort_by_key(|entry| entry.row.start.is_some());
    let month = |entry: &Rc<Entry>| entry.start("%B %Y").unwrap_or("No date".to_owned());
    for flights in flights.chunk_by(|a, b| month(a) == month(b)) {
        lines.push(Line::Month {
            name: month(&flights[0]),
            flights: flights.len(),
            time: flights.iter().filter_map(|entry| entry.air_time()).sum(),
        });
        lines.extend(flights.iter().cloned().map(Line::Flight));
    }
    lines
}

/// Pulled so narrow that only the names are left
fn is_narrow() -> bool {
    width() < 210.0
}

/// The library whose flights are listed, which drops its menu
fn head(tabs: &Rc<Tabs>) -> View {
    let (name, of, listed) = (tabs.shelf.name, tabs.clone(), tabs.list);
    let trouble = {
        let of = tabs.clone();
        computed(move || crate::libraries::trouble(&of))
    };
    let place = {
        let libraries = tabs.libraries;
        move || match (libraries.is_on_server(), trouble.get().is_some()) {
            (false, _) => icons::HERE,
            (true, false) => icons::CLOUD,
            (true, true) => icons::CLOUD_OFF,
        }
    };
    let button = view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .h(px(30.0))
        .px(px(8.0))
        .child(
            icons::icon_of(place)
                .size(px(16.0))
                .flex_none()
                .text_color(look::ink_2())
                .style_when(move || trouble.get().is_some(), |s| s.text_color(WARNING)),
        )
        .child(
            text(move || SharedString::from(name.get()))
                .flex_shrink_1()
                .font_weight(FontWeight::SEMIBOLD)
                .number_of_lines(1u32),
        )
        .child(drops().flex_none());
    view()
        .flex_row()
        .items_center()
        .flex_none()
        .gap(px(6.0))
        .h(px(BAR))
        .px(px(6.0))
        .child(
            menu_under(button, "Library", false, move || library_rows(&of))
                .flex_shrink_1()
                .min_w(px(0.0)),
        )
        .child(
            small(move || SharedString::from(trouble.get().unwrap_or_default()))
                .flex_shrink_1()
                .text_color(WARNING)
                .style_when(is_narrow, |s| s.hidden()),
        )
        .child(view().flex_1())
        .child(icon_button(icons::SIDE, "Hide sidebar", move || {
            listed.set(false);
        }))
}

/// The search, and the filters beside it
fn search(shelf: &Rc<Shelf>) -> View {
    let (typed, asked, cleared) = (shelf.search, shelf.clone(), shelf.clone());
    let field = view()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w(px(0.0))
        .h(px(if untracked(is_phone) { 40.0 } else { 30.0 }))
        .pl(px(9.0))
        .pr(px(3.0))
        .gap(px(8.0))
        .rounded(px(look::RADIUS))
        .bg(SUNKEN)
        .child(icon(icons::SEARCH).size(px(14.0)).text_color(look::ink_3()))
        .child(
            input()
                .value(move || typed.get())
                .on_change(move |text: &str| asked.find(text))
                .placeholder("Search flights")
                .placeholder_color(move || color(look::ink_3()))
                .test_id("search")
                .flex_1()
                .font_family(look::FONT)
                .text_size(px(if untracked(is_phone) { 16.0 } else { 13.0 }))
                .text_color(look::INK),
        )
        .child(
            icon_button(icons::CLOSE, "Clear search", move || cleared.find(""))
                .size(px(24.0))
                .style_when(move || typed.with(String::is_empty), |s| s.hidden()),
        );
    view()
        .flex_row()
        .items_center()
        .flex_none()
        .gap(px(4.0))
        .pl(px(10.0))
        .pr(px(8.0))
        .pt(px(4.0))
        .child(field)
        .child(filter::button(shelf))
}

/// How many flights are listed, and in what order
fn counted(tabs: &Rc<Tabs>) -> View {
    let shelf = &tabs.shelf;
    let (found, stats) = (shelf.found, shelf.stats);
    let number = move || {
        let listed = found.with(|found| found.len());
        match stats.with(|stats| stats.total.flights as usize) {
            all if listed < all => format!("{listed} of {}", count(all)),
            _ => count(listed),
        }
    };
    let by = view()
        .flex_row()
        .items_center()
        .flex_none()
        .gap(px(6.0))
        .child(small("Sort by").style_when(|| width() < 250.0, |s| s.hidden()))
        .child(filter::sorts(shelf));
    under_search()
        .when(untracked(is_phone), |v| v.h(px(49.0)))
        .justify_between()
        .gap(px(8.0))
        .pl(px(14.0))
        .pr(px(10.0))
        .child(
            small(move || SharedString::from(number()))
                .flex_shrink_1()
                .number_of_lines(1u32),
        )
        .child(by)
}

fn under_search() -> View {
    view()
        .flex_row()
        .items_center()
        // With its line, for what is in it to fall on whole pixels
        .h(px(37.0))
        .flex_none()
        .px(px(6.0))
        .border_b_1()
        .border_color(line())
}

/// In place of the search, over the flights of the trash
fn trash_head(shelf: &Rc<Shelf>) -> View {
    let (found, shelf) = (shelf.found, shelf.clone());
    under_search()
        .gap(px(4.0))
        .child(icon_button(icons::LEFT, "Back to flights", move || {
            shelf.show_trash(false);
        }))
        .child(
            text(move || format!("Trash, {}", count(found.with(|found| found.len()))))
                .font_weight(FontWeight::SEMIBOLD)
                .number_of_lines(1u32),
        )
}

/// Under the flights, always there: how to add some, and those taken off
fn foot(tabs: &Rc<Tabs>) -> View {
    let shelf = tabs.shelf.clone();
    let (trash, trashed, has_trash) = (shelf.trash, shelf.trashed, shelf.has_trash);
    let (can, state) = (shelf.can, shelf.state);
    let is_away = {
        let away = shelf.away;
        move || away.with(Option::is_some)
    };
    let only_read = move || state.get() == State::Open && !can.with(|can| can.add) && !is_away();
    // One on this computer takes flights from the start: they wait until it is open
    let is_local = {
        let libraries = tabs.libraries;
        move || !libraries.is_on_server()
    };
    let takes = move || can.with(|can| can.add) || state.get() == State::Opening && is_local();
    // Not while a library opens: it would come and go
    let has_none = move || {
        let is_over = is_away() || matches!(state.get(), State::Closed(_));
        is_over && !can.with(|can| can.add) && (!has_trash.get() || trashed.get() == 0)
    };
    let thrown = move || has_trash.get() && trashed.get() > 0 && !trash.get();
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .flex_none()
        .h(px(40.0))
        .px(px(6.0))
        .gap(px(4.0))
        .border_t_1()
        .border_color(line())
        .style_when(has_none, |s| s.hidden())
        .child(when(takes, {
            let tabs = tabs.clone();
            move || adds(&tabs)
        }))
        .child(when(only_read, || small("Read-only").px(px(8.0))))
        .child(when(thrown, move || {
            let shelf = shelf.clone();
            view()
                .flex_row()
                .items_center()
                .flex_none()
                .h(px(28.0))
                .px(px(8.0))
                .gap(px(6.0))
                .rounded(px(look::RADIUS))
                .hover(|s| s.bg(look::hover()))
                .label(format!("Trash, {}", trashed.get()))
                .tooltip(hint("Trash"))
                .on_click(move || shelf.show_trash(true))
                .child(icon(icons::TRASH).size(px(15.0)).text_color(look::ink_2()))
                .child(mono(move || trashed.get().to_string()).text_color(look::ink_2()))
        }))
}

/// Adds flights: files, or all the logs of a folder where the app reads folders
fn adds(tabs: &Rc<Tabs>) -> View {
    let button = view()
        .flex_row()
        .items_center()
        .h(px(28.0))
        .px(px(8.0))
        .gap(px(8.0))
        .rounded(px(look::RADIUS))
        .child(icon(icons::PLUS).size(px(16.0)).text_color(ACCENT_INK))
        .child(
            text("Add flights")
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1u32),
        );
    let tabs = tabs.clone();
    #[cfg(target_arch = "wasm32")]
    let button = match tabs.libraries.served {
        true => button
            .hover(|s| s.bg(look::hover()))
            .label("Add flights")
            .on_click(move || opening::pick(&tabs)),
        false => menu_at_side(button, "Add flights", false, Placement::Top, move || {
            let (files, link) = (tabs.clone(), tabs.clone());
            vec![
                Row::act(icons::LOG, "Add files", "", move || {
                    opening::pick(&files);
                }),
                Row::act(icons::GLOBE, "Open from URL", "", move || {
                    crate::links::ask(&link);
                }),
            ]
        }),
    };
    #[cfg(not(target_arch = "wasm32"))]
    let button = menu_at_side(button, "Add flights", false, Placement::Top, move || {
        let (files, folder) = (tabs.clone(), tabs.clone());
        vec![
            Row::act(icons::LOG, "Add files", "mod+o", move || {
                opening::pick(&files);
            }),
            Row::act(icons::FOLDER, "Add folder", "", move || {
                crate::folders::add_folder(&folder);
            }),
        ]
    });
    button
}

/// Why no flight is listed
fn nothing(shelf: &Rc<Shelf>) -> View {
    let (stats, trash, unanswered) = (shelf.stats, shelf.trash, shelf.unanswered);
    let shelf = shelf.clone();
    let narrowed = move || !trash.get() && stats.with(|stats| stats.total.flights > 0);
    view()
        .flex_1()
        .items_center()
        .gap(px(12.0))
        .px(px(16.0))
        .pt(px(36.0))
        .child(
            text(move || match (trash.get(), narrowed()) {
                _ if unanswered.get() => "Search isn't available offline",
                (true, _) => "Trash is empty",
                (_, true) => "No matching flights",
                _ => "Your flights will appear here",
            })
            .text_center()
            .text_color(look::ink_3()),
        )
        .child(when(narrowed, move || {
            let shelf = shelf.clone();
            button("Show all flights", false, move || shelf.show_all())
        }))
}

pub fn list(tabs: &Rc<Tabs>) -> View {
    let on_phone = untracked(is_phone);
    // A phone has its own, and does the rest from its menu
    let head = (!on_phone).then(|| head(tabs));
    let shelf = tabs.shelf.clone();
    let (found, trash, sort) = (shelf.found, shelf.trash, shelf.sort);
    let lines = computed(move || {
        let by_date = trash.get() || sort.get().0 == Sort::Start;
        Rc::new(found.with(|found| match by_date {
            true => lines(found),
            false => found.iter().cloned().map(Line::Flight).collect(),
        }))
    });
    let is_open = shelf.state;
    let chosen = chosen(tabs);
    let empty = move || lines.with(|lines| lines.is_empty()) && is_open.get() == State::Open;
    let (searched, listed) = (shelf.clone(), tabs.clone());
    let top = when(trash, {
        let shelf = shelf.clone();
        move || trash_head(&shelf)
    })
    .otherwise(move || {
        view()
            .flex_none()
            .child(search(&searched))
            .child(filter::chips(&searched))
            .child(counted(&listed))
    });
    let foot = foot(tabs);
    let foot = view()
        .flex_none()
        .child(crate::server_pages::offline(tabs))
        .children((!on_phone).then_some(foot));
    let context = Listed { lines, chosen };
    let tabs = tabs.clone();
    // The one of the flights shown stays at the top
    let months = computed(move || {
        lines.with(|lines| {
            let lines = lines.iter().enumerate();
            let months = lines.filter(|(_, line)| matches!(line, Line::Month { .. }));
            months.map(|(index, _)| index).collect::<Vec<_>>()
        })
    });
    let scrolled = Rc::new(Cell::new(Points::ZERO));
    let (width, height) = (signal(0.0), Rc::new(Cell::new(0.0)));
    let laid = height.clone();
    // The list takes its months once: it is made again, where it was, when they move
    let rows = dynamic(move || {
        let months = months.get();
        let (tabs, moved, at) = (tabs.clone(), scrolled.clone(), scrolled.get());
        let list = element_ref();
        let (sought, place, height) = (tabs.sought, scrolled.clone(), height.clone());
        effect(move || {
            let Some(id) = sought.get() else {
                return;
            };
            let found = lines.with_untracked(|lines| place_of(lines, id));
            // It doesn't move for one that is seen
            if let Some((index, top)) = found
                && !(place.get().0..place.get().0 + height.get() - row_height())
                    .contains(&(top - MONTH))
            {
                list.scroll_to_index(index as u32, percentage(0.5), px(0.0), true);
            }
        });
        after_render(move || {
            if at > Points::ZERO {
                list.scroll_to_offset(at, false);
            }
        });
        virtual_list(
            move || lines.with(|lines| lines.len()),
            move |at| {
                let line = computed(move || lines.with(|lines| lines.get(at.index()).cloned()));
                let is_month = move || line.with(|line| matches!(line, Some(Line::Month { .. })));
                let tabs = tabs.clone();
                when(is_month, move || heading(line)).otherwise(move || {
                    let entry = computed(move || match line.get() {
                        Some(Line::Flight(entry)) => Some(entry),
                        _ => None,
                    });
                    row(&tabs, entry, context)
                })
            },
        )
        .keys(move || {
            lines.with(|lines| {
                let key = |line: &Line| match line {
                    Line::Month { name, .. } => Err(name.clone()),
                    Line::Flight(entry) => Ok(entry.id),
                };
                lines.iter().map(key).collect::<Vec<_>>()
            })
        })
        .sticky_header_indices(months)
        .on_scroll(move |event: &ScrollEvent| moved.set(event.offset.y))
        .element_ref(&list)
        .estimated_item_size(px(row_height()))
        .fading_edge_length(look::fade_across(width))
        .flex_1()
        .style_when(empty, |s| s.hidden())
    });
    let rows = view()
        .flex_1()
        .min_h(px(0.0))
        .style_when(empty, |s| s.hidden())
        .on_layout(move |b: &Bounds<Points>| laid.set(b.size.height.0))
        .child(rows);
    view()
        .test_id("list")
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .flex_1()
        .min_h(px(0.0))
        .when(!on_phone, |v| v.border_r_1().border_color(line()))
        .children(head)
        .child(top)
        .child(when(empty, move || nothing(&shelf)))
        .child(rows)
        .child(foot)
}

/// Where a flight is among the lines, and how far under the first
fn place_of(lines: &[Line], id: usize) -> Option<(usize, f32)> {
    let mut top = 0.0;
    for (index, line) in lines.iter().enumerate() {
        top += match line {
            Line::Month { .. } => MONTH,
            Line::Flight(entry) if entry.id == id => return Some((index, top)),
            Line::Flight(_) => row_height(),
        };
    }
    None
}

fn heading(month: Memo<Option<Line>>) -> View {
    let of = move || match month.get() {
        Some(Line::Month {
            name,
            flights,
            time,
        }) => (name, format!("{}, {}", count(flights), time_flown(time))),
        _ => Default::default(),
    };
    view()
        .flex_row()
        .items_center()
        .justify_between()
        // Over the flights that go under it
        .bg(CONTENT)
        .h(px(MONTH))
        .px(px(14.0))
        .child(
            text(move || of().0)
                .font_weight(FontWeight::SEMIBOLD)
                .number_of_lines(1u32),
        )
        .child(small(move || SharedString::from(of().1)).style_when(is_narrow, |s| s.hidden()))
}

/// What a line says at its end: what the flights are in the order of, else their time
fn told(entry: &Entry, sort: Sort) -> Option<String> {
    match sort {
        Sort::Distance => Some(distance(entry.row.distance?, units())),
        Sort::MaxHeight => Some(measure(entry.row.max_height?, Quantity::Length, 0, units())),
        _ => entry.air_time().map(clock),
    }
}

/// What the rows share
#[derive(Clone, Copy)]
struct Listed {
    lines: Memo<Rc<Vec<Line>>>,
    chosen: Chosen,
}

impl Listed {
    fn ids(&self) -> Vec<usize> {
        let lines = self.lines.get_untracked();
        let ids = lines.iter().filter_map(|line| match line {
            Line::Flight(entry) => Some(entry.id),
            Line::Month { .. } => None,
        });
        ids.collect()
    }
}

/// Whether the key that adds one to the selection was held
pub fn adds_one(keys: Modifiers) -> bool {
    // A browser may run on a Mac or not
    keys.cmd || keys.ctrl && !cfg!(target_os = "macos")
}

fn row(tabs: &Rc<Tabs>, entry: Memo<Option<Rc<Entry>>>, listed: Listed) -> View {
    let (shown, picked, trash) = (tabs.shown, tabs.picked, tabs.shelf.trash);
    let pointed = tabs.pointed;
    let id = move || entry.with(|entry| entry.as_ref().map(|entry| entry.id));
    let open = move || id().is_some() && shown.get() == id();
    let is_picked = move || !trash.get() && id().is_some_and(|id| picked.has(id));
    let of = move |of: &dyn Fn(&Entry) -> String| {
        SharedString::from(entry.with(|entry| entry.as_ref().map(|e| of(e)).unwrap_or_default()))
    };
    let sort = tabs.shelf.sort;
    // The months over the flights tell the year
    let with_year = move || sort.get().0 != Sort::Start;
    let title = move || of(&|entry| entry.title.to_string());
    let state = move || {
        entry.with(|entry| {
            let ready = FlightState::Ready;
            entry.as_ref().map_or(ready, |entry| entry.row.state)
        })
    };
    let faint = move || state() != FlightState::Ready;
    let is_bare = move || of(&|entry| entry.subtitle(with_year())).is_empty();
    // Only another key opens it
    let refused = move || entry.with(|entry| entry.as_ref().is_some_and(|e| e.is_refused()));
    let (opens, acts) = (tabs.clone(), tabs.acts);
    let asked = move || {
        let entry = entry.get_untracked()?;
        let of = match trash.get_untracked() {
            true => vec![entry],
            false => {
                // Asked on one of those selected, it is about them all
                if !untracked(|| picked.has(entry.id)) {
                    picked.only(entry.id);
                }
                listed.chosen.get_untracked()
            }
        };
        let trash = trash.get_untracked();
        Some(Asked { of, trash })
    };
    let dropped = signal(false);
    let drawn = view()
        .flex_row()
        .items_center()
        .h(px(row_height()))
        .px(px(14.0))
        .gap(px(10.0))
        .hover(|s| s.bg(look::hover()))
        .on_mouse_enter(move |_: &MouseEvent| pointed.set(id()))
        .on_mouse_leave(move |_: &MouseEvent| {
            // Another one may have been entered already
            if pointed.get_untracked() == id() {
                pointed.set(None);
            }
        })
        // Apart, for it to show under the pointer too
        .child(
            view()
                .absolute()
                .inset_0()
                .bg(look::picked())
                .style_when(move || !is_picked(), |s| s.hidden()),
        )
        .label(title)
        .on_click(move |press: &PressEvent| match trash.get_untracked() {
            true => dropped.set(true),
            // A press shows it until the next one, two keep it open, as a keyboard does at once
            false => {
                let Some(entry) = entry.get_untracked() else {
                    return;
                };
                if press.modifiers.shift {
                    picked.reach(entry.id, &listed.ids());
                } else if adds_one(press.modifiers) {
                    picked.toggle(entry.id);
                } else {
                    picked.only(entry.id);
                    match untracked(is_phone) {
                        true => opens.open_alone(&entry),
                        false => opens.open(&entry, press.clicks != 1),
                    }
                }
            }
        })
        .child(
            view()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(px(2.0))
                .bg(ACCENT)
                .style_when(move || !open(), |s| s.hidden()),
        )
        .child(marked(
            move || entry.with(|entry| entry.as_ref()?.mark()),
            move || entry.with(|entry| Some(entry.as_ref()?.row.state)),
            42.0,
        ))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(dynamic(move || {
                            entry.with(|entry| entry.as_ref().and_then(|e| color_of(e)).map(dot))
                        }))
                        .child(
                            text(title)
                                .style_when(faint, |s| s.text_color(look::ink_2()))
                                .font_weight(FontWeight::MEDIUM)
                                .line_height(px(18.0))
                                .flex_shrink_1()
                                .number_of_lines(1u32),
                        ),
                )
                .child(
                    small(move || of(&|entry| entry.subtitle(with_year())))
                        // Without a line of its own, the name is in the middle
                        .style_when(is_bare, |s| s.hidden())
                        .style_when(faint, |s| s.text_color(WARNING))
                        .style_when(refused, |s| s.text_color(ERROR)),
                ),
        )
        .child(
            mono(move || of(&|entry| told(entry, sort.get().0).unwrap_or_default()))
                .flex_none()
                .style_when(is_narrow, |s| s.hidden()),
        );
    match untracked(is_phone) {
        // It only reads them
        true => view().child(drawn),
        false => view().child(acts.menu(tabs, drawn, dropped, asked)),
    }
}

#[cfg(test)]
mod tests {
    use dronerefly_library::FlightRow;

    use super::*;

    #[test]
    fn a_time_flown_is_in_hours_past_one() {
        assert_eq!(time_flown(48.0 * 60.0), "48 min");
        assert_eq!(time_flown(4860.0), "1 h 21");
        assert_eq!(time_flown(3600.0), "1 h 00");
    }

    #[test]
    fn flights_come_under_their_month_and_those_without_a_date_first() {
        let flight = |id: usize, start: Option<&str>| {
            let row = FlightRow {
                start: start.map(|start| start.parse().unwrap()),
                air_time: Some(60.0),
                ..FlightRow::default()
            };
            Rc::new(Entry::new(id, row))
        };
        let flights = [
            flight(0, Some("2026-12-24T10:00:00Z")),
            flight(1, Some("2026-12-02T10:00:00Z")),
            flight(2, Some("2026-08-02T10:00:00Z")),
            flight(3, None),
        ];
        let said: Vec<String> = lines(&flights)
            .into_iter()
            .map(|line| match line {
                Line::Month {
                    name,
                    flights,
                    time,
                } => format!("{name}: {flights}, {time}"),
                Line::Flight(entry) => entry.id.to_string(),
            })
            .collect();
        let expected = [
            "No date: 1, 60",
            "3",
            "December 2026: 2, 120",
            "0",
            "1",
            "August 2026: 1, 60",
            "2",
        ];
        assert_eq!(said, expected);
    }
}
