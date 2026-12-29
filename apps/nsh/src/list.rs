//! The list of the flights, by month, which a search narrows.

use std::collections::BTreeMap;
use std::rc::Rc;

use dronerefly_flight_display::format::clock;
use nsh_core::element::{ImageSrc, input};
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::flights::{Entry, MARK};
use crate::icons::{self, icon, markup};
use crate::look::{self, ACCENT, SUNKEN, line, mono, small};

pub const WIDTH: f32 = 288.0;

/// The track of a flight, as large as asked
pub fn mark(entry: &Entry, width: f32) -> View {
    let [w, h] = MARK;
    let scale = width / w;
    let drawing = entry.mark.as_ref().map(|path| {
        let image = markup(&format!("0 0 {w} {h}"), path, 1.3 / scale.min(1.0));
        svg(ImageSrc::svg_markup(&image))
            .size_full()
            .text_color(ACCENT)
    });
    view()
        .w(px(w * scale))
        .h(px(h * scale))
        .flex_none()
        .children(drawing)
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

/// A month's flights, under its name
#[derive(Clone, PartialEq)]
struct Month {
    name: String,
    entries: Vec<Rc<Entry>>,
}

/// The months of the flights a search finds, the last first
fn months(flights: &[Rc<Entry>], search: &str) -> Vec<Month> {
    let mut by_month: BTreeMap<String, Month> = BTreeMap::new();
    for entry in flights.iter().filter(|entry| entry.matches(search)) {
        let key = entry.start("%Y-%m").unwrap_or_default();
        let name = entry.start("%B %Y").unwrap_or("No date".to_owned());
        by_month
            .entry(key)
            .or_insert(Month {
                name,
                entries: Vec::new(),
            })
            .entries
            .push(entry.clone());
    }
    by_month.into_values().rev().collect()
}

pub fn list(tabs: &Rc<Tabs>) -> View {
    let search = signal(String::new());
    let flights = tabs.flights;
    let found = computed(move || flights.with(|flights| months(flights, &search.get())));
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
                .on_change(move |text: &str| search.set(text.to_owned()))
                .placeholder("Search flights")
                .placeholder_color(move || color(look::ink_3()))
                .test_id("search")
                .flex_1()
                .font_family(look::FONT)
                .text_size(px(13.0))
                .text_color(look::INK),
        );
    let number = computed(move || {
        found.with(|months| {
            months
                .iter()
                .map(|month| month.entries.len())
                .sum::<usize>()
        })
    });
    let tabs = tabs.clone();
    view()
        .w(px(WIDTH))
        .flex_none()
        .border_r_1()
        .border_color(line())
        .child(field)
        .child(
            view()
                .h(px(34.0))
                .flex_none()
                .px(px(12.0))
                .justify_center()
                .border_b_1()
                .border_color(line())
                .child(small(move || count(number.get()))),
        )
        .child(scroll().flex_1().child(each(
            move || found.get(),
            |month| month.name.clone(),
            move |month, _| {
                let tabs = tabs.clone();
                view().child(heading(month)).child(each(
                    move || month.get().entries,
                    |entry| entry.id,
                    move |entry, _| row(&tabs, &entry.get_untracked()),
                ))
            },
        )))
}

fn heading(month: ReadSignal<Month>) -> View {
    let total = move || {
        month.with(|month| {
            let time: f64 = month.entries.iter().map(|entry| entry.air_time()).sum();
            format!("{}, {}", count(month.entries.len()), time_flown(time))
        })
    };
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(34.0))
        .px(px(14.0))
        .child(text(move || month.get().name).font_weight(FontWeight::SEMIBOLD))
        .child(small(total))
}

fn row(tabs: &Rc<Tabs>, entry: &Rc<Entry>) -> View {
    let (tabs, opened) = (tabs.clone(), entry.clone());
    let (shown, id) = (tabs.shown, entry.id);
    let open = move || shown.get() == Some(id);
    view()
        .flex_row()
        .items_center()
        .h(px(52.0))
        .px(px(14.0))
        .gap(px(10.0))
        .hover(|s| s.bg(look::hover()))
        .style_when(open, |s| s.bg(look::picked()))
        .label(entry.title.clone())
        .on_press(move || tabs.open(&opened))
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
        .child(mark(entry, 42.0))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(
                    text(entry.title.clone())
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(px(18.0))
                        .number_of_lines(1u32),
                )
                .child(small(entry.subtitle())),
        )
        .child(mono(clock(entry.air_time())).flex_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_flown_is_in_hours_past_one() {
        assert_eq!(time_flown(48.0 * 60.0), "48 min");
        assert_eq!(time_flown(4860.0), "1 h 21");
        assert_eq!(time_flown(3600.0), "1 h 00");
    }

    #[test]
    fn a_search_leaves_no_empty_month() {
        let flights = crate::flights::all();
        let all: usize = months(&flights, "").iter().map(|m| m.entries.len()).sum();
        assert_eq!(all, flights.len());
        assert_eq!(months(&flights, "rocky").len(), 1);
        assert!(months(&flights, "no such flight").is_empty());
    }
}
