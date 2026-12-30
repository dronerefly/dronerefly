//! The date of a flight whose log tells none: typed, or picked in a calendar.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dronerefly_library::{Edit, Fields, FlightState};
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, ToSpan, ZonedDateTime};
use nsh_core::element::input;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::button;
use crate::flights::Entry;
use crate::icons;
use crate::info::Told;
use crate::look::{
    self, ACCENT, Clicked, ERROR, INK, MONO, RADIUS, SUNKEN, icon_button, rule, small,
};
use crate::shelf::Change;

/// As it is typed, in the time of the clocks here
pub const FORMAT: &str = "%Y-%m-%d %H:%M";
const DAY: &str = "%Y-%m-%d";
const DAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
const CELL: f32 = 30.0;
/// Of the card, with its padding and its border
const WIDTH: f32 = 7.0 * CELL + 26.0;
/// A little more than the card takes
const HEIGHT: f32 = 340.0;

/// Where the card goes from a point of the window, to stay in it
pub fn side(at: Point<Points>) -> (Placement, Align) {
    let room = window();
    let placement = match at.y.0 + HEIGHT > room.height.0 && at.y.0 > HEIGHT {
        true => Placement::Top,
        false => Placement::Bottom,
    };
    let align = match at.x.0 + WIDTH > room.width.0 {
        true => Align::End,
        false => Align::Start,
    };
    (placement, align)
}

/// Its log tells no date, so that the user may write one, or change theirs. One still encrypted
/// may tell it once it is read.
pub fn is_open(entry: &Entry) -> bool {
    let row = &entry.row;
    row.state != FlightState::Waiting && (row.start.is_none() || row.own_start)
}

/// The date typed, as a library takes it. A day alone is enough.
fn read(text: &str, zone: &TimeZone, now: Timestamp) -> Option<String> {
    let at = DateTime::strptime(FORMAT, text).ok();
    let day = || {
        Some(
            Date::strptime(DAY, text)
                .ok()?
                .to_datetime(Time::midnight()),
        )
    };
    let at = at.or_else(day)?.to_zoned_datetime(zone.clone()).ok()?;
    // A flight was flown
    (at.timestamp() <= now).then(|| at.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string())
}

/// What to write in the library, an empty text to have no date again; none when it is none
fn written(typed: &str) -> Option<String> {
    match typed.trim() {
        "" => Some(String::new()),
        typed => read(typed, &TimeZone::system(), Timestamp::now()),
    }
}

/// The day typed so far
fn day_of(typed: &str) -> Option<Date> {
    Date::strptime(DAY, typed.split_whitespace().next()?).ok()
}

/// The same with another day: its time stays
fn with_day(typed: &str, day: Date) -> String {
    let day = day.strftime(DAY);
    match typed.split_whitespace().nth(1) {
        Some(time) => format!("{day} {time}"),
        None => format!("{day} "),
    }
}

/// The date of a flight, over the window: kept when it is left, but by escape
pub fn card(tabs: &Rc<Tabs>, told: Told, open: Signal<bool>) -> View {
    let Some(entry) = told.get_untracked().map(|(entry, _)| entry) else {
        return view();
    };
    let was = entry.start(FORMAT).unwrap_or_default();
    let (typed, month) = (signal(was.clone()), signal(None::<Date>));
    let wrong = signal(false);
    // Apart from the field, whose signal goes with it
    let last = Rc::new(RefCell::new(was.clone()));
    let dropped = Rc::new(Cell::new(false));
    let write = {
        let last = last.clone();
        move |text: String| {
            last.borrow_mut().clone_from(&text);
            batch(|| {
                typed.set(text);
                month.set(None);
                wrong.set(false);
            });
        }
    };
    let (kept, left, own, tabs) = (last.clone(), dropped.clone(), was.clone(), tabs.clone());
    let of = [entry.clone()];
    cleanup(move || {
        let now = kept.borrow();
        if left.get() || now.trim() == own {
            return;
        }
        if let Some(start) = written(&now) {
            let set = Fields {
                start: Some(start),
                ..Fields::default()
            };
            let edit = Edit {
                set,
                ..Edit::default()
            };
            tabs.change(&of, Change::Edit(edit));
        }
    });
    let save = Rc::new(move || match written(&last.borrow()) {
        Some(_) => open.set(false),
        None => wrong.set(true),
    });
    let escape = Rc::new(move || {
        dropped.set(true);
        open.set(false);
    });
    let (escaped, entered) = (escape.clone(), save.clone());
    on_key("escape", move |_| escaped());
    // Not to the flight picked in the list
    on_key("enter", move |_| entered());
    let (entered, typing, picking) = (save.clone(), write.clone(), write.clone());
    let field = element_ref();
    let typed_in = input()
        .element_ref(&field)
        .value(move || typed.get())
        .on_change(move |text: &str| typing(text.to_owned()))
        .on_submit(move |_: &str| entered())
        // The field has the key for itself
        .on_key_press(move |key: &str| {
            if key == "Escape" {
                escape();
            }
        })
        .submit_behavior(SubmitBehavior::Submit)
        .auto_focus(true)
        .placeholder("2024-04-13 16:03")
        .placeholder_color(move || color(look::ink_3()))
        .test_id("date")
        .h(px(30.0))
        .px(px(9.0))
        .rounded(px(RADIUS))
        .bg(SUNKEN)
        .font_family(MONO)
        .text_size(px(13.0))
        .text_color(INK);
    let pick = Rc::new(move |day: Date| {
        picking(typed.with_untracked(|typed| with_day(typed, day)));
        // To go on with the time
        field.focus();
    });
    let removes = !was.is_empty();
    let foot = view()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .children(removes.then(|| {
            button("Remove", false, move || {
                write(String::new());
                open.set(false);
            })
        }))
        .child(button("Save", true, move || save()));
    view()
        .test_id("dating")
        .w(px(WIDTH))
        .p(px(12.0))
        .gap(px(8.0))
        .child(typed_in)
        .child(when(wrong, || {
            small("A past date, as 2024-04-13 16:03 or 2024-04-13")
                .number_of_lines(2u32)
                .text_color(ERROR)
        }))
        .child(calendar(typed, month, pick))
        .child(rule())
        .child(foot)
}

/// The days of the month of the date typed, else of today's, or of the one turned to
fn calendar(
    typed: Signal<String>,
    month: Signal<Option<Date>>,
    pick: Rc<dyn Fn(Date)>,
) -> impl IntoElement {
    let day = computed(move || typed.with(|typed| day_of(typed)));
    dynamic(move || {
        let (today, day) = (ZonedDateTime::now().date(), day.get());
        let first = month.get().or(day).unwrap_or(today).min(today);
        let first = first.first_of_month();
        let turn = |path, name, by: Span| {
            let to = first.checked_add(by).ok();
            // The months to come have no flights
            let to = to.map(|to| to.min(today.first_of_month()));
            let to = to.filter(|to| *to != first);
            icon_button(path, name, move || {
                if to.is_some() {
                    month.set(to);
                }
            })
            .size(px(24.0))
            .when(to.is_none(), |v| v.opacity(0.3))
        };
        let head = view()
            .flex_row()
            .items_center()
            .child(turn(icons::BACK, "The year before", -1.year()))
            .child(turn(icons::LEFT, "The month before", -1.month()))
            .child(
                text(first.strftime("%B %Y").to_string())
                    .flex_1()
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(turn(icons::RIGHT, "The month after", 1.month()))
            .child(turn(icons::FORWARD, "The year after", 1.year()));
        let cell = || view().w(px(CELL)).items_center().justify_center();
        let names = DAYS.map(|name| cell().h(px(20.0)).child(small(name)));
        let before = first.weekday().to_monday_zero_offset();
        let days = (0..before).map(|_| cell().h(px(26.0)));
        let days = days.chain((1..=first.days_in_month()).map(|number| {
            let date = first
                .with()
                .day(number)
                .build()
                .expect("it is of the month");
            let (on, pick) = (day == Some(date), pick.clone());
            let ink = match (on, date <= today) {
                (true, _) => rgb(0xffffff).into(),
                (false, true) => INK,
                (false, false) => look::ink_3(),
            };
            let cell = cell()
                .h(px(26.0))
                .rounded(px(RADIUS))
                .child(text(number.to_string()).text_size(px(12.0)).text_color(ink));
            match (on, date <= today) {
                (true, _) => cell.bg(ACCENT),
                (false, true) => cell
                    .when(date == today, |v| v.border_1().border_color(look::line()))
                    .hover(|s| s.bg(look::hover()))
                    .label(date.strftime("%B %-d, %Y").to_string())
                    .on_click(move || pick(date)),
                (false, false) => cell.opacity(0.5),
            }
        }));
        let grid = view()
            .flex_row()
            .flex_wrap()
            .w(px(7.0 * CELL))
            // As high for each month, for nothing to move under the pointer
            .h(px(20.0 + 6.0 * 26.0))
            .items_start()
            .content_start()
            .children(names)
            .children(days);
        view().gap(px(4.0)).child(head).child(grid)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_typed_is_read_in_the_time_here() {
        let zone = TimeZone::fixed(jiff::tz::offset(2));
        let now: Timestamp = "2024-04-13T15:00:00Z".parse().unwrap();
        let read = |text: &str| read(text, &zone, now);
        let at = |text: &str| Some(text.to_owned());
        assert_eq!(read("2024-04-13 16:03"), at("2024-04-13T16:03:00+02:00"));
        assert_eq!(read("2024-04-13"), at("2024-04-13T00:00:00+02:00"));
        for wrong in ["2024-04-13 17:30", "2024-04-31", "yesterday", "13/04/2024"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_day_picked_leaves_the_time() {
        let day = Date::constant(2024, 4, 13);
        assert_eq!(with_day("2023-01-02 16:03", day), "2024-04-13 16:03");
        assert_eq!(with_day("", day), "2024-04-13 ");
        assert_eq!(day_of("2024-04-13 1"), Some(day));
        assert_eq!(day_of("2024-04"), None);
    }
}
