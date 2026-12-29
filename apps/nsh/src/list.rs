//! The list of the flights, by month, which a search narrows.

use std::rc::Rc;

use dronerefly_flight_display::format::clock;
use dronerefly_library::FlightState;
use nsh_core::element::{ImageSrc, input, list as virtual_list};
use nsh_core::prelude::*;

use crate::app::{FREE_BAR, Tabs, adds, library_rows};
use crate::export;
use crate::flights::{Entry, MARK, waiting};
use crate::icons::{self, icon, icon_of, logo, markup};
use crate::info::{color_of, colors, dot, paint};
use crate::look::{self, ACCENT, Clicked, ERROR, SUNKEN, WARNING, line, mono, small};
use crate::menu::{Row, drops, menu, menu_at, menu_under};
use crate::settings::settings;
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
    let names = view()
        .flex_1()
        .min_w(px(0.0))
        .child(
            text(move || SharedString::from(name.get()))
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .number_of_lines(1u32),
        )
        .child(
            small(move || SharedString::from(trouble.get().unwrap_or("This computer")))
                .number_of_lines(1u32)
                .style_when(move || trouble.get().is_some(), |s| s.text_color(WARNING)),
        );
    let button = view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .h(px(46.0))
        .pl(px(6.0))
        .pr(px(8.0))
        .child(
            view()
                .size(px(32.0))
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(look::RADIUS))
                .bg(look::CONTROL)
                .style_when(is_narrow, |s| s.hidden())
                .child(logo().size(px(20.0))),
        )
        .child(names)
        .child(drops());
    view()
        .flex_row()
        .items_center()
        .flex_none()
        .gap(px(4.0))
        .p(px(6.0))
        .border_b_1()
        .border_color(line())
        .child(
            menu_under(button, "Library", false, move || library_rows(&of))
                .flex_1()
                .min_w(px(0.0)),
        )
        .child(adds(tabs))
}

pub fn list(tabs: &Rc<Tabs>) -> View {
    let head = FREE_BAR.then(|| head(tabs));
    let shelf = tabs.shelf.clone();
    let (search, found, trash) = (shelf.search, shelf.found, shelf.trash);
    let lines = computed(move || Rc::new(lines(&found.get())));
    let asked = shelf.clone();
    let field = view()
        .flex_row()
        .items_center()
        .flex_none()
        .mx(px(10.0))
        .mt(px(10.0))
        .h(px(30.0))
        .px(px(9.0))
        .gap(px(8.0))
        .rounded(px(look::RADIUS))
        .bg(SUNKEN)
        .child(icon(icons::SEARCH).size(px(14.0)).text_color(look::ink_3()))
        .child(
            input()
                .value(move || search.get())
                .on_change(move |text: &str| asked.find(text))
                .placeholder("Search flights")
                .placeholder_color(move || color(look::ink_3()))
                .test_id("search")
                .flex_1()
                .font_family(look::FONT)
                .text_size(px(13.0))
                .text_color(look::INK),
        );
    let (stats, trashed, has_trash) = (shelf.stats, shelf.trashed, shelf.has_trash);
    let (tag, tags) = (shelf.tag, shelf.tags);
    let number = move || {
        let number = count(found.with(|found| found.len()));
        if let Some(tag) = tag.get().filter(|_| !trash.get()) {
            return format!("{tag}, {number}");
        }
        match trash.get() {
            true => format!("Trash, {number}"),
            false => number,
        }
    };
    let exported = tabs.clone();
    let places = menu(number, "What is listed", false, move || {
        let (all, bin) = (shelf.clone(), shelf.clone());
        let mut rows = vec![Row::choice(
            format!("All flights, {}", stats.with(|stats| stats.total.flights)),
            !trash.get() && tag.with(Option::is_none),
            move || all.show_tag(None),
        )];
        if has_trash.get() {
            rows.push(Row::choice(
                format!("Trash, {}", trashed.get()),
                trash.get(),
                move || bin.show_trash(true),
            ));
        }
        let tags = tags.get();
        if !tags.is_empty() {
            rows.push(Row::Heading("Tags"));
        }
        rows.extend(tags.iter().map(|counted| {
            let (shelf, name) = (shelf.clone(), counted.tag.clone());
            let on = !trash.get() && tag.with(|tag| tag.as_ref() == Some(&name));
            let says = format!("{name}, {}", counted.flights);
            Row::choice(says, on, move || shelf.show_tag(Some(name.clone())))
        }));
        if !trash.get() && found.with(|found| !found.is_empty()) {
            let tabs = exported.clone();
            rows.push(Row::Heading("What is listed"));
            rows.push(Row::choice("Export these flights", false, move || {
                export::ask(&tabs, found.get_untracked().to_vec());
            }));
        }
        rows
    });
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
        .child(field)
        .child(
            view()
                .flex_row()
                .items_center()
                .h(px(34.0))
                .flex_none()
                .px(px(6.0))
                .border_b_1()
                .border_color(line())
                .child(places),
        )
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
            .flex_1(),
        )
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

type Asked = Signal<Option<(Rc<Entry>, Point<Points>)>>;

fn row(tabs: &Rc<Tabs>, entry: Memo<Option<Rc<Entry>>>, asked: Asked) -> View {
    let (shown, chosen, trash) = (tabs.shown, tabs.picked, tabs.shelf.trash);
    let id = move || entry.with(|entry| entry.as_ref().map(|entry| entry.id));
    let open = move || id().is_some() && shown.get() == id();
    let is_picked = move || id().is_some() && chosen.get() == id();
    let of = move |of: fn(&Entry) -> String| {
        SharedString::from(entry.with(|entry| entry.as_ref().map(|e| of(e)).unwrap_or_default()))
    };
    let title = move || of(|entry| entry.title.to_string());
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
                    small(move || of(Entry::subtitle))
                        .style_when(faint, |s| s.text_color(WARNING))
                        .style_when(refused, |s| s.text_color(ERROR)),
                ),
        )
        .child(
            mono(move || of(|entry| entry.air_time().map_or(String::new(), clock)))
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
