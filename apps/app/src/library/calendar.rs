//! The calendar under a date being typed: its day and its time are written by clicks

use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    theme, widgets,
};
use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Order, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use jiff::civil::{Date, Time};
use jiff::{ToSpan, ZonedDateTime};

const CELL: Vec2 = Vec2::new(30.0, 26.0);
const HEAD: f32 = 30.0;
/// Of the days, over them
const NAMES: f32 = 20.0;
const DAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

/// Under the head: as high whatever is shown, for nothing to move under the pointer
const BODY: f32 = NAMES + 6.0 * CELL.y;
const FOOT: f32 = 38.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum View {
    #[default]
    Days,
    Months,
    Hours,
    Minutes,
}

/// What was clicked
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pick {
    Day(Date),
    Hour(i8),
    Minute(i8),
    Done,
}

/// What a calendar shows
#[derive(Default)]
pub struct Calendar {
    /// A day of the month shown. None follows the date typed, or is today's.
    pub month: Option<Date>,
    pub view: View,
    /// Where it was drawn: a click there doesn't leave the field
    pub place: Option<Rect>,
}

impl Calendar {
    /// Drawn over the rest from this corner, with what is typed so far
    pub fn show(
        &mut self,
        ui: &Ui,
        id: Id,
        at: Pos2,
        day: Option<Date>,
        time: Option<Time>,
    ) -> Option<Pick> {
        let today = ZonedDateTime::now().date();
        let shown = self.month.or(day).unwrap_or(today).min(today);
        let mut pick = None;
        let area = egui::Area::new(id)
            .order(Order::Foreground)
            .kind(egui::UiKind::Picker)
            .fixed_pos(at)
            .show(ui.ctx(), |ui| {
                widgets::popup_frame().show(ui, |ui| {
                    let size = Vec2::new(7.0 * CELL.x, HEAD + BODY + FOOT);
                    // Its room between the cells is its own too
                    let (rect, _) = ui.allocate_exact_size(size, Sense::click());
                    let top = rect.min + Vec2::new(0.0, HEAD);
                    let body = Rect::from_min_size(top, Vec2::new(size.x, BODY));
                    self.head(ui, rect, shown, today);
                    pick = match self.view {
                        View::Days => days(ui, body, shown, today, day),
                        View::Months => {
                            self.year(ui, body, shown, today);
                            None
                        }
                        View::Hours => {
                            let on = time.map(Time::hour);
                            numbers(ui, body, "hour", 6, 24, 1, on).map(Pick::Hour)
                        }
                        View::Minutes => {
                            let on = time.map(Time::minute);
                            numbers(ui, body, "minute", 4, 12, 5, on).map(Pick::Minute)
                        }
                    };
                    let foot = Rect::from_min_max(body.left_bottom(), rect.max);
                    pick = self.foot(ui, foot, time).or(pick);
                });
            });
        self.place = Some(area.response.rect);
        // The minutes come after the hour, then the days are back
        match pick {
            Some(Pick::Hour(_)) => self.view = View::Minutes,
            Some(Pick::Minute(_)) => self.view = View::Days,
            _ => {}
        }
        pick
    }

    /// The time, each part of it chosen by a click, and the way out
    fn foot(&mut self, ui: &Ui, rect: Rect, time: Option<Time>) -> Option<Pick> {
        let line = Stroke::new(1.0, theme::line());
        ui.painter().hline(rect.x_range(), rect.top() + 4.0, line);
        let y = rect.center().y + 2.0;
        let label = Rect::from_center_size(Pos2::new(rect.left() + 24.0, y), Vec2::new(40.0, 24.0));
        write(ui, label, "Time", theme::body(12.5), theme::ink_3());
        let parts = [
            (View::Hours, "Hours", 66.0, time.map(Time::hour)),
            (View::Minutes, "Minutes", 108.0, time.map(Time::minute)),
        ];
        for (view, name, x, value) in parts {
            let place = Pos2::new(rect.left() + x, y);
            let place = Rect::from_center_size(place, Vec2::new(32.0, 24.0));
            let radius = CornerRadius::same(theme::CONTROL_RADIUS);
            ui.painter().rect_filled(place, radius, theme::controls());
            let on = self.view == view;
            if cell(ui, place, name, true, on).clicked() {
                self.view = if on { View::Days } else { view };
            }
            let text = value.map_or("--".into(), |value| format!("{value:02}"));
            write(ui, place, &text, theme::mono(12.5), ink(true, on));
        }
        let colon = Rect::from_center_size(Pos2::new(rect.left() + 87.0, y), Vec2::splat(8.0));
        write(ui, colon, ":", theme::mono(12.5), theme::ink_3());
        let done = Pos2::new(rect.right() - 27.0, y);
        let done = Rect::from_center_size(done, Vec2::new(48.0, 24.0));
        let clicked = cell(ui, done, "Done", true, false).clicked();
        write(ui, done, "Done", theme::medium(12.5), theme::accent());
        clicked.then_some(Pick::Done)
    }

    /// The month or the year, between those before and after
    fn head(&mut self, ui: &Ui, rect: Rect, shown: Date, today: Date) {
        let title = match self.view {
            View::Hours => Some("Hour"),
            View::Minutes => Some("Minutes"),
            _ => None,
        };
        if let Some(title) = title {
            let place = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 26.0));
            return write(ui, place, title, theme::medium(13.0), theme::ink());
        }
        let months = self.view == View::Months;
        let step = if months { 12.months() } else { 1.month() };
        let side = Vec2::new(CELL.x, 26.0);
        let y = rect.top() + 13.0;
        let left = Rect::from_center_size(Pos2::new(rect.left() + CELL.x / 2.0, y), side);
        let right = Rect::from_center_size(Pos2::new(rect.right() - CELL.x / 2.0, y), side);
        let first = shown.first_of_month();
        // Not beyond the current month, whichever the step is
        let next = first.checked_add(step).ok();
        let next = next.map(|next| next.min(today.first_of_month()));
        let next = next.filter(|next| *next > first);
        let turns = [
            (left, Icon::Left, "Before", first.checked_sub(step).ok()),
            (right, Icon::Right, "After", next),
        ];
        for (place, icon, name, to) in turns {
            let response = cell(ui, place, name, to.is_some(), false);
            let ink = match (to, response.hovered()) {
                (None, _) => theme::ink_4(),
                (_, true) => theme::ink(),
                _ => theme::ink_2(),
            };
            let place = Rect::from_center_size(place.center(), Vec2::splat(14.0));
            icons::paint(ui.painter(), place, icon, ink);
            if response.clicked() && to.is_some() {
                self.month = to;
            }
        }
        let format = if months { "%Y" } else { "%B %Y" };
        let title = first.strftime(format).to_string();
        let middle = Rect::from_min_max(left.right_top(), right.left_bottom());
        let response = cell(ui, middle, &title, true, false);
        write(ui, middle, &title, theme::medium(13.0), theme::ink());
        if response.clicked() {
            self.view = if months { View::Days } else { View::Months };
        }
    }

    fn year(&mut self, ui: &Ui, rect: Rect, shown: Date, today: Date) {
        let size = Vec2::new(rect.width() / 3.0, rect.height() / 4.0);
        for month in 1..=12_i8 {
            let index = usize::from(month.unsigned_abs()) - 1;
            let at = Vec2::new((index % 3) as f32 * size.x, (index / 3) as f32 * size.y);
            let place = Rect::from_min_size(rect.min + at, size);
            let first = Date::constant(shown.year(), month, 1);
            let name = first.strftime("%b").to_string();
            let past = first <= today;
            let on = month == shown.month();
            if cell(ui, place.shrink(2.0), &name, past, on).clicked() && past {
                self.month = Some(first);
                self.view = View::Days;
            }
            write(ui, place, &name, theme::body(13.0), ink(past, on));
        }
    }
}

/// The days of a month, from Monday on. Those to come can't be chosen.
fn days(ui: &Ui, rect: Rect, shown: Date, today: Date, day: Option<Date>) -> Option<Pick> {
    let top = rect.min;
    for (column, name) in DAYS.iter().enumerate() {
        let at = top + Vec2::new(column as f32 * CELL.x, 0.0);
        let place = Rect::from_min_size(at, Vec2::new(CELL.x, NAMES));
        write(ui, place, name, theme::body(11.0), theme::ink_3());
    }
    let first = shown.first_of_month();
    let before = first.weekday().to_monday_zero_offset();
    let mut clicked = None;
    for number in 1..=shown.days_in_month() {
        let date = Date::constant(shown.year(), shown.month(), number);
        let index = f32::from(before + number - 1);
        let (row, column) = ((index / 7.0).floor(), index % 7.0);
        let at = top + Vec2::new(column * CELL.x, NAMES + row * CELL.y);
        let place = Rect::from_min_size(at, CELL);
        let past = date <= today;
        let on = day == Some(date);
        let name = date.strftime("%B %-d, %Y").to_string();
        if cell(ui, place.shrink(1.0), &name, past, on).clicked() && past {
            clicked = Some(Pick::Day(date));
        }
        if date == today && !on {
            let radius = CornerRadius::same(theme::CONTROL_RADIUS);
            let line = Stroke::new(1.0, theme::line());
            let place = place.shrink(1.0);
            ui.painter()
                .rect_stroke(place, radius, line, StrokeKind::Inside);
        }
        let text = number.to_string();
        write(ui, place, &text, theme::body(12.5), ink(past, on));
    }
    clicked
}

/// Numbers from zero on, `step` apart, in so many columns
fn numbers(
    ui: &Ui,
    rect: Rect,
    name: &str,
    columns: usize,
    count: usize,
    step: i8,
    on: Option<i8>,
) -> Option<i8> {
    let rows = count / columns;
    let size = rect.size() / Vec2::new(columns as f32, rows as f32);
    let mut clicked = None;
    for (index, number) in (0..60)
        .step_by(step.unsigned_abs().into())
        .take(count)
        .enumerate()
    {
        let at = Vec2::new((index % columns) as f32, (index / columns) as f32) * size;
        let place = Rect::from_min_size(rect.min + at, size).shrink(2.0);
        let on = on == Some(number);
        if cell(ui, place, &format!("{name} {number}"), true, on).clicked() {
            clicked = Some(number);
        }
        let text = format!("{number:02}");
        write(ui, place, &text, theme::body(13.0), ink(true, on));
    }
    clicked
}

fn ink(enabled: bool, on: bool) -> Color32 {
    match (enabled, on) {
        (true, true) => Color32::WHITE,
        (true, false) => theme::ink(),
        (false, _) => theme::ink_4(),
    }
}

/// What can be clicked in it, without its text
fn cell(ui: &Ui, rect: Rect, name: &str, enabled: bool, on: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, ui.scope_id().with(("calendar", name)), sense);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name));
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    if on {
        ui.painter().rect_filled(rect, radius, theme::accent());
    } else if enabled && response.hovered() {
        ui.painter().rect_filled(rect, radius, theme::wash_hover());
    }
    match enabled {
        true => response.on_hover_cursor(egui::CursorIcon::PointingHand),
        false => response,
    }
}

fn write(ui: &Ui, rect: Rect, text: &str, font: FontId, ink: Color32) {
    let at = rect.center();
    ui.painter()
        .text(at, Align2::CENTER_CENTER, text, font, ink);
}
