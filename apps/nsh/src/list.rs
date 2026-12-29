//! The list of the flights, by month, which a search narrows.

use std::rc::Rc;

use dronerefly_flight_display::format::clock;
use dronerefly_library::{FlightState, Sort};
use dronerefly_model::Quantity;
use nsh_core::element::{ImageSrc, input, list as virtual_list};
use nsh_core::prelude::*;

#[cfg(not(target_arch = "wasm32"))]
use crate::app::MOD_O;
use crate::app::{BAR, FREE_BAR, Tabs, library_rows};
use crate::export;
use crate::filter;
use crate::flights::{Entry, MARK, distance, measure, waiting};
use crate::icons::{self, icon, icon_of, markup};
use crate::info::{color_of, colors, dot, paint};
use crate::look::{
    self, ACCENT, CHROME, Clicked, ERROR, SUNKEN, WARNING, hint, icon_button, line, mono, small,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::menu::menu_at_side;
use crate::menu::{Row, button, drops, menu, menu_at, menu_under};
use crate::opening;
use crate::settings::{settings, units};
use crate::shelf::{Shelf, State};
use crate::slide::{Edge, width};

/// The track of a flight, as large as asked
pub fn mark(entry: &Entry, width: f32) -> View {
    let path = entry.mark();
    marked(move || path.clone(), width)
}

fn marked(path: impl Fn() -> Option<String> + 'static, width: f32) -> View {
    let [w, h] = MARK;
    let scale = width / w;
    // As wide on the screen however small it is, and hardly wider when large
    let line = (1.3 * scale.max(1.0)).min(2.2) / scale;
    let drawing = svg(move || {
        let (path, view_box) = (path().unwrap_or_default(), format!("0 0 {w} {h}"));
        ImageSrc::svg_markup(&markup(&view_box, &path, line))
    });
    view()
        .w(px(w * scale))
        .h(px(h * scale))
        .flex_none()
        .child(drawing.size_full().text_color(ACCENT))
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
    width(Edge::Left) < 210.0
}

/// The library whose flights are listed, which drops its menu
fn head(tabs: &Rc<Tabs>) -> View {
    let (name, of) = (tabs.shelf.name, tabs.clone());
    #[cfg(not(target_arch = "wasm32"))]
    let trouble = {
        let shelf = tabs.shelf.clone();
        computed(move || crate::libraries::trouble(&shelf))
    };
    #[cfg(target_arch = "wasm32")]
    let trouble = computed(|| None::<&'static str>);
    let button = view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .h(px(30.0))
        .px(px(8.0))
        .child(
            icon(PLACE)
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
        .bg(CHROME)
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
}

/// Where the library lives, as in its menu
#[cfg(not(target_arch = "wasm32"))]
const PLACE: &str = icons::LIBRARY;
#[cfg(target_arch = "wasm32")]
const PLACE: &str = icons::GLOBE;

/// The search, and the filters beside it
fn search(shelf: &Rc<Shelf>) -> View {
    let (typed, asked, cleared) = (shelf.search, shelf.clone(), shelf.clone());
    let field = view()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w(px(0.0))
        .h(px(30.0))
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
                .text_size(px(13.0))
                .text_color(look::INK),
        )
        .child(
            icon_button(icons::CLOSE, "Clear the search", move || cleared.find(""))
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
        .pt(px(10.0))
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
    let tabs = tabs.clone();
    let listed = menu(number, "What is listed", false, move || {
        let tabs = tabs.clone();
        vec![Row::choice("Export these flights", false, move || {
            let flights = found.get_untracked().to_vec();
            if !flights.is_empty() {
                export::ask(&tabs, flights);
            }
        })]
    });
    under_search()
        .justify_between()
        .child(listed)
        .child(filter::sorts(shelf))
}

fn under_search() -> View {
    view()
        .flex_row()
        .items_center()
        .h(px(36.0))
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
        .child(icon_button(icons::LEFT, "Back to the flights", move || {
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
        .child(adds(tabs))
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
        .child(icon(icons::PLUS).size(px(16.0)).text_color(ACCENT))
        .child(
            text("Add flights")
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1u32),
        );
    let tabs = tabs.clone();
    #[cfg(target_arch = "wasm32")]
    let button = button
        .hover(|s| s.bg(look::hover()))
        .label("Add flights")
        .on_click(move || opening::pick(&tabs));
    #[cfg(not(target_arch = "wasm32"))]
    let button = menu_at_side(button, "Add flights", false, Placement::Top, move || {
        let (files, folder) = (tabs.clone(), tabs.clone());
        vec![
            Row::act(icons::LOG, "Add files", MOD_O, move || {
                opening::pick(&files);
            }),
            Row::act(icons::FOLDER, "Add a folder", "", move || {
                crate::libraries::add_folder(&folder);
            }),
        ]
    });
    button
}

/// Why no flight is listed
fn nothing(shelf: &Rc<Shelf>) -> View {
    let (stats, trash, shelf) = (shelf.stats, shelf.trash, shelf.clone());
    let narrowed = move || !trash.get() && stats.with(|stats| stats.total.flights > 0);
    view()
        .flex_1()
        .items_center()
        .gap(px(12.0))
        .px(px(16.0))
        .pt(px(36.0))
        .child(
            text(move || match (trash.get(), narrowed()) {
                (true, _) => "The trash is empty",
                (_, true) => "Nothing matches",
                _ => "Your flights will be listed here",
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
    let head = FREE_BAR.then(|| head(tabs));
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
    // The flight whose menu is open, and where
    let asked: Asked = signal(None);
    let (acted, tabs) = (tabs.clone(), tabs.clone());
    let acts = menu_at(asked, move |entry| actions(&acted, entry));
    let rows = virtual_list(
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
                row(&tabs, entry, asked)
            })
        },
    );
    view()
        .test_id("list")
        .flex_1()
        .min_h(px(0.0))
        .border_r_1()
        .border_color(line())
        .children(head)
        .child(top)
        .child(when(empty, move || nothing(&shelf)))
        .child(
            rows.keys(move || {
                lines.with(|lines| {
                    let key = |line: &Line| match line {
                        Line::Month { name, .. } => Err(name.clone()),
                        Line::Flight(entry) => Ok(entry.id),
                    };
                    lines.iter().map(key).collect::<Vec<_>>()
                })
            })
            .estimated_item_size(px(52.0))
            .flex_1()
            .style_when(empty, |s| s.hidden()),
        )
        .child(foot)
        .child(acts)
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
        .h(px(34.0))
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

type Asked = Signal<Option<(Rc<Entry>, Point<Points>)>>;

fn row(tabs: &Rc<Tabs>, entry: Memo<Option<Rc<Entry>>>, asked: Asked) -> View {
    let (shown, chosen, trash) = (tabs.shown, tabs.picked, tabs.shelf.trash);
    let id = move || entry.with(|entry| entry.as_ref().map(|entry| entry.id));
    let open = move || id().is_some() && shown.get() == id();
    let is_picked = move || id().is_some() && chosen.get() == id();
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
    // Only another key opens it
    let refused = move || state() == FlightState::Waiting && waiting().1;
    let picked = tabs.clone();
    let ask = move |at: Point<Points>| {
        if let Some(entry) = entry.get_untracked() {
            asked.set(Some((entry, at)));
        }
    };
    view()
        .flex_row()
        .items_center()
        .h(px(52.0))
        .px(px(14.0))
        .gap(px(10.0))
        .hover(|s| s.bg(look::hover()))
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
            true => ask(press.page_position),
            // A press picks, two open, as a keyboard does at once
            false => {
                if let Some(entry) = entry.get_untracked() {
                    chosen.set(Some(entry.id));
                    if press.clicks != 1 {
                        picked.open(&entry);
                    }
                }
            }
        })
        .on_context_menu(move |event: &ContextMenuEvent| ask(event.page_position))
        .on_long_press(move |press: &PressEvent| ask(press.page_position))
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
        .child(
            marked(move || entry.with(|entry| entry.as_ref()?.mark()), 42.0).child(
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .style_when(move || !faint(), |s| s.hidden())
                    .child(
                        icon_of(move || match state() {
                            FlightState::Waiting => icons::KEY,
                            _ => icons::WARNING,
                        })
                        .size(px(18.0))
                        .text_color(WARNING)
                        .style_when(refused, |s| s.text_color(ERROR)),
                    ),
            ),
        )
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
                        .style_when(faint, |s| s.text_color(WARNING))
                        .style_when(refused, |s| s.text_color(ERROR)),
                ),
        )
        .child(
            mono(move || of(&|entry| told(entry, sort.get().0).unwrap_or_default()))
                .flex_none()
                .style_when(is_narrow, |s| s.hidden()),
        )
}

/// What can be done to a flight, in the menu of its row
pub fn actions(tabs: &Rc<Tabs>, entry: &Rc<Entry>) -> Vec<Row> {
    let choice = |name: &str, act: fn(&Rc<Tabs>, &Rc<Entry>)| {
        let (tabs, entry) = (tabs.clone(), entry.clone());
        Row::choice(name, false, move || act(&tabs, &entry))
    };
    if tabs.shelf.trash.get_untracked() {
        return vec![
            choice("Restore", Tabs::restore),
            choice("Erase for good", Tabs::erase),
        ];
    }
    let remove = match tabs.shelf.has_trash.get_untracked() {
        true => "Move to the trash",
        false => "Remove",
    };
    let mut rows = Vec::new();
    if tabs.shelf.edits.get_untracked() {
        let (tabs, entry) = (tabs.clone(), entry.clone());
        rows.push(Row::Drawn(Rc::new(move |close| {
            let (tabs, entry) = (tabs.clone(), entry.clone());
            let now = color_of(&entry);
            let pick = move |color| {
                close();
                paint(&tabs, &Some(entry.clone()), color);
            };
            colors(move || now, Rc::new(pick)).px(px(8.0)).pb(px(4.0))
        })));
    }
    rows.push(choice("Open", Tabs::open));
    if !settings().info.get_untracked() {
        rows.push(choice("Tags and note", |tabs, entry| {
            tabs.picked.set(Some(entry.id));
            settings().info.set(true);
        }));
    }
    rows.extend([
        choice("Rename", Tabs::rename),
        choice("Export", |tabs, entry| {
            export::ask(tabs, vec![entry.clone()])
        }),
        choice(remove, Tabs::remove),
    ]);
    rows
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
