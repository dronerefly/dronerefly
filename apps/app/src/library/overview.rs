//! The flights as totals, in place of the list: those the filters leave, by month, the records,
//! by aircraft and by battery. A click on a part goes to its flights.

use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    theme, widgets,
};
use dronerefly_library::{EquipmentKind, EquipmentTotal, FlightRow, MonthTotal, Stats, Total};
use egui::{
    Align, Align2, CornerRadius, Layout, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2,
};

use super::nav::text;
use super::screen::{air_time, day, equipment, serial_end, track, Look, NONE};
use super::shelf::{Period, Row, Shelf};
use super::{count, list, thousands, Action, LibraryView};

const PAD: f32 = 24.0;
/// Wider, the eye loses the lines
const MOST: f32 = 1080.0;
const GAP: f32 = 32.0;

/// How many aircraft or batteries are shown before the others are asked for
const FIRST: usize = 6;

/// What is chosen in the page
#[derive(Default)]
pub struct Choices {
    /// The months tell their flights rather than their time
    by_flights: bool,
    all_aircraft: bool,
    all_batteries: bool,
}

pub fn ui(shelf: &mut Shelf, look: Look, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    if shelf.is_filtered() {
        list::filtered(shelf, look, false, ui);
        let line = Stroke::new(1.0, theme::line());
        let y = ui.cursor().top();
        ui.painter().hline(ui.max_rect().x_range(), y, line);
    }
    // Out of the shelf while it is drawn, as a click changes the filters
    let Some(stats) = shelf.stats.take() else {
        if shelf.away().is_some() && !shelf.stats_old {
            let (title, detail) = list::UNSEEN;
            widgets::placeholder(ui, Icon::CloudOff, title, detail);
        }
        return;
    };
    if stats.total.flights == 0 {
        let detail = "Try other words, or fewer filters.";
        widgets::placeholder(ui, Icon::Search, "No flight found", detail);
    } else {
        egui::ScrollArea::vertical()
            .id_salt(("library overview", shelf.serial))
            .auto_shrink(false)
            .show(ui, |ui| {
                let width = ui.available_width().min(MOST + 2.0 * PAD);
                let room = ui.available_rect_before_wrap();
                let left = room.center().x - width / 2.0;
                let place = room
                    .with_min_x(left + PAD)
                    .with_max_x(left + width - PAD)
                    .with_min_y(room.top() + PAD);
                let builder = UiBuilder::new().id_salt("page").max_rect(place);
                let mut inside = ui.new_child(builder.layout(Layout::top_down(Align::Min)));
                page(&stats, shelf, look, &mut inside, actions);
                let height = inside.min_rect().bottom() + PAD - room.top();
                ui.allocate_exact_size(Vec2::new(room.width(), height), Sense::hover());
            });
    }
    shelf.stats = Some(stats);
}

fn page(stats: &Stats, shelf: &mut Shelf, look: Look, ui: &mut Ui, actions: &mut Vec<Action>) {
    totals(stats, look, ui);
    ui.add_space(GAP);
    activity(stats, shelf, ui, actions);
    // Before the aircraft and the batteries, whose lists may be long
    records(stats, shelf, look, ui, actions);

    let aircraft = !stats.aircraft.is_empty();
    // A single line would only say that no log tells its battery
    let batteries = stats.batteries.iter().any(|one| one.serial.is_some());
    let kinds = [
        (aircraft, EquipmentKind::Aircraft, &stats.aircraft),
        (batteries, EquipmentKind::Battery, &stats.batteries),
    ];
    let kinds: Vec<_> = kinds.into_iter().filter(|(any, ..)| *any).collect();
    let across = if ui.available_width() < 620.0 { 1 } else { 2 };
    for line in kinds.chunks(across) {
        ui.add_space(GAP);
        columns(ui, line.len().max(across), |ui, at| {
            if let Some((_, kind, all)) = line.get(at) {
                gear(all, *kind, shelf, look, ui, actions);
            }
        });
    }
}

/// Columns of one width side by side
fn columns(ui: &mut Ui, count: usize, mut content: impl FnMut(&mut Ui, usize)) {
    let room = ui.available_rect_before_wrap();
    let width = (room.width() - GAP * (count - 1) as f32) / count as f32;
    let mut bottom = room.top();
    for at in 0..count {
        let left = room.left() + (width + GAP) * at as f32;
        let rect = Rect::from_x_y_ranges(left..=left + width, room.y_range());
        let builder = UiBuilder::new().id_salt(("column", at)).max_rect(rect);
        let mut ui = ui.new_child(builder.layout(Layout::top_down(Align::Min)));
        content(&mut ui, at);
        bottom = bottom.max(ui.min_rect().bottom());
    }
    let size = Vec2::new(room.width(), bottom - room.top());
    ui.allocate_exact_size(size, Sense::hover());
}

fn heading(ui: &mut Ui, title: &str) {
    widgets::section_label(ui, title);
    ui.add_space(10.0);
}

/// Hours and minutes: "42 h 10 min", "1,240 h", "46 min", "32 s"
fn hours(seconds: f64) -> String {
    let seconds = seconds.max(0.0);
    if seconds < 59.5 {
        return format!("{seconds:.0} s");
    }
    let minutes = (seconds / 60.0).round() as u64;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{} h", thousands(hours)),
        (hours, _) if hours >= 1000 => format!("{} h", thousands(hours)),
        (hours, minutes) => format!("{hours} h {minutes:02} min"),
    }
}

/// What all the flights make, and how many don't tell
fn totals(stats: &Stats, look: Look, ui: &mut Ui) {
    let total = &stats.total;
    // Not known, rather than zero
    let known = |without: u64, value: String| match without < total.flights {
        true => value,
        false => NONE.to_owned(),
    };
    // Of the flights that tell it. Of a single one, it would only repeat the total
    let mean = |without: u64, sum: f64, told: &dyn Fn(f64) -> String| {
        let flights = total.flights.saturating_sub(without);
        (flights > 1).then(|| format!("avg {}", told(sum / flights as f64)))
    };
    let far = |meters: f64| distance(look, meters);
    let (no_time, no_distance) = (total.without_time, total.without_distance);
    let mut all = vec![
        (
            "Air time",
            known(no_time, hours(total.time)),
            mean(no_time, total.time, &hours),
        ),
        ("Flights", thousands(total.flights), pace(&stats.months)),
        (
            "Distance",
            known(no_distance, far(total.distance)),
            mean(no_distance, total.distance, &far),
        ),
    ];
    if stats.photos > 0 {
        all.push(("Photos", thousands(stats.photos), None));
    }
    if stats.videos > 0 {
        all.push(("Videos", thousands(stats.videos), None));
    }
    let wide = ui.available_width();
    // Two lines rather than numbers that are cut
    let across = match wide / (all.len() as f32) < 140.0 {
        true => all.len().div_ceil(2),
        false => all.len(),
    };
    let lines = all.len().div_ceil(across);
    // A line less when there is no average
    let tall = match all.iter().any(|(_, _, mean)| mean.is_some()) {
        true => 104.0,
        false => 82.0,
    };
    let size = Vec2::new(wide, tall * lines as f32);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    let line = Stroke::new(1.0, theme::line());
    let radius = CornerRadius::same(theme::PANEL_RADIUS);
    painter.rect_stroke(rect, radius, line, StrokeKind::Inside);
    let width = wide / across as f32;
    for (index, (label, value, mean)) in all.iter().enumerate() {
        let (column, row) = (index % across, index / across);
        let at = rect.min + Vec2::new(width * column as f32, tall * row as f32);
        if column > 0 {
            painter.vline(at.x, at.y..=at.y + tall, line);
        } else if row > 0 {
            painter.hline(rect.x_range(), at.y, line);
        }
        let room = width - 28.0;
        let place = |y: f32| Pos2::new(at.x + 16.0, at.y + y);
        let (small, faint) = (theme::body(12.5), theme::ink_3());
        text(painter, place(23.0), room, label, small.clone(), faint);
        let font = fitted(painter, value, room);
        text(painter, place(52.0), room, value, font, theme::ink());
        if let Some(mean) = mean {
            text(painter, place(81.0), room, mean, small, faint);
            if *label == "Flights" {
                let cell = Rect::from_min_size(at, Vec2::new(width, tall));
                let id = ui.scope_id().with("pace");
                let response = ui.interact(cell, id, Sense::hover());
                response.on_hover_text("Months without a flight aren't counted");
            }
        }
    }

    let mut missing = Vec::new();
    for (without, what) in [
        (total.without_time, "an air time"),
        (total.without_distance, "a distance"),
    ] {
        if without > 0 {
            missing.push(format!(
                "{} without {what}",
                count(without as usize, "flight")
            ));
        }
    }
    note(ui, &missing.join(", "));
}

/// Flights in a month, of those with some: a long pause would make it nothing. Of a single month, it
/// would only repeat the total.
fn pace(months: &[MonthTotal]) -> Option<String> {
    if months.len() < 2 {
        return None;
    }
    let flights: u64 = months.iter().map(|month| month.total.flights).sum();
    let mean = flights as f64 / months.len() as f64;
    let told = match mean < 9.95 {
        true => format!("{mean:.1}"),
        false => thousands(mean.round() as u64),
    };
    let told = told.strip_suffix(".0").unwrap_or(&told);
    Some(format!("avg {told} per month"))
}

/// The largest font of a number that fits
fn fitted(painter: &egui::Painter, value: &str, room: f32) -> egui::FontId {
    let wide = |size: f32| {
        let galley = painter.layout_no_wrap(value.to_owned(), theme::mono(size), theme::ink());
        galley.size().x
    };
    let size = [24.0, 21.0, 18.0]
        .into_iter()
        .find(|size| wide(*size) <= room);
    theme::mono(size.unwrap_or(15.0))
}

fn distance(look: Look, meters: f64) -> String {
    let (value, unit) = look.units.distance(meters);
    match value < 100.0 {
        true => look.distance(Some(meters)),
        false => format!("{} {unit}", thousands(value.round() as u64)),
    }
}

/// What the numbers over it leave out
fn note(ui: &mut Ui, said: &str) {
    if said.is_empty() {
        return;
    }
    ui.add_space(8.0);
    let said = egui::RichText::new(said).font(theme::body(12.5));
    ui.label(said.color(theme::ink_3()));
}

/// A month or a year of the activity
struct Bar {
    period: Period,
    /// Under it, and the year under the first month and each January
    label: String,
    year: Option<String>,
    total: Total,
}

/// The months of the flights with those between them, a year at least; the years when they are many
fn bars(months: &[MonthTotal], period: Period) -> Vec<Bar> {
    /// Months shown one by one
    const MONTHS: i32 = 36;
    let read = |month: &MonthTotal| {
        let (year, number) = month.month.split_once('-')?;
        let (year, number): (i32, i32) = (year.parse().ok()?, number.parse().ok()?);
        Some((year * 12 + number - 1, month.total))
    };
    let known: Vec<(i32, Total)> = months.iter().filter_map(read).collect();
    let (Some(&(mut first, _)), Some(&(mut last, _))) = (known.first(), known.last()) else {
        return Vec::new();
    };
    // Those of a year, or of one of its months, in the whole of it
    if let Period::Year(year) | Period::Month(year, _) = period {
        let january = i32::from(year) * 12;
        (first, last) = (first.min(january), last.max(january + 11));
    }
    first = first.min(last - 11);

    let sum = |from: i32, to: i32| {
        let of = known
            .iter()
            .filter(|(month, _)| (from..=to).contains(month));
        of.fold(Total::default(), |sum, (_, one)| Total {
            flights: sum.flights + one.flights,
            time: sum.time + one.time,
            distance: sum.distance + one.distance,
            without_time: sum.without_time + one.without_time,
            without_distance: sum.without_distance + one.without_distance,
        })
    };
    if last - first >= MONTHS {
        let years = first.div_euclid(12)..=last.div_euclid(12);
        let bar = |year: i32| Bar {
            period: Period::Year(year as i16),
            label: year.to_string(),
            year: None,
            total: sum(year * 12, year * 12 + 11),
        };
        return years.map(bar).collect();
    }
    let bar = |month: i32| {
        let (year, number) = (month.div_euclid(12), month.rem_euclid(12));
        let period = Period::Month(year as i16, number as i8 + 1);
        Bar {
            period,
            label: period.label().chars().take(3).collect(),
            year: (month == first || number == 0).then(|| year.to_string()),
            total: sum(month, month),
        }
    };
    (first..=last).map(bar).collect()
}

/// Between two lines of the activity: four of them at most reach the highest bar
fn step(most: f64, by_flights: bool) -> f64 {
    const MINUTES: [f64; 7] = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0];
    let enough = |step: &f64| most / step <= 4.0;
    let round = |unit: f64| {
        let powers = (0..9).map(move |power| unit * 10f64.powi(power));
        powers.flat_map(|unit| [unit, 2.0 * unit, 5.0 * unit])
    };
    let found = match by_flights {
        true => round(1.0).find(enough),
        false => {
            let minutes = MINUTES.into_iter().map(|minutes| minutes * 60.0);
            minutes.chain(round(3600.0)).find(enough)
        }
    };
    found.unwrap_or(most.max(1.0))
}

fn activity(stats: &Stats, shelf: &mut Shelf, ui: &mut Ui, actions: &mut Vec<Action>) {
    const PLOT: f32 = 150.0;
    const SCALE: f32 = 52.0;
    let bars = bars(&stats.months, shelf.period);
    let undated = stats.total.flights - stats.months.iter().map(|m| m.total.flights).sum::<u64>();
    if bars.is_empty() {
        heading(ui, "Activity");
        return note(ui, "None of these flights has a date.");
    }
    ui.horizontal(|ui| {
        widgets::section_label(ui, "Activity");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let on = usize::from(shelf.overview.by_flights);
            let options = ["Air time", "Flights"];
            if let Some(chosen) = widgets::segmented(ui, &options, on) {
                shelf.overview.by_flights = chosen == 1;
            }
        });
    });
    ui.add_space(12.0);

    let by_flights = shelf.overview.by_flights;
    let value = |total: &Total| match by_flights {
        true => total.flights as f64,
        false => total.time,
    };
    // The years have a line of their own under the months
    let labels = match bars.iter().any(|bar| bar.year.is_some()) {
        true => 38.0,
        false => 22.0,
    };
    let size = Vec2::new(ui.available_width(), PLOT + labels);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let plot = rect
        .with_min_x(rect.left() + SCALE)
        .with_max_y(rect.top() + PLOT);
    let most = bars.iter().map(|bar| value(&bar.total)).fold(0.0, f64::max);
    let step = step(most, by_flights);
    let lines = (most / step).ceil().max(1.0);
    // Half a line of text over the highest one
    let height = plot.height() - 8.0;
    let y = |value: f64| plot.bottom() - (value / (step * lines)) as f32 * height;
    let faint = Stroke::new(1.0, theme::line().gamma_multiply(0.6));
    for index in 0..=lines as u32 {
        let at = f64::from(index) * step;
        let line = if index == 0 {
            Stroke::new(1.0, theme::line())
        } else {
            faint
        };
        ui.painter().hline(plot.x_range(), y(at), line);
        let label = match (index, by_flights) {
            (0, _) => "0".to_owned(),
            (_, true) => thousands(at as u64),
            (_, false) => hours(at),
        };
        let place = Pos2::new(plot.left() - 10.0, y(at));
        let font = theme::mono(11.0);
        ui.painter()
            .text(place, Align2::RIGHT_CENTER, label, font, theme::ink_3());
    }

    let slot = plot.width() / bars.len() as f32;
    let width = (slot * 0.62).clamp(2.0, 32.0);
    // Every label, or one out of two, three...
    let every = (34.0 / slot).ceil().max(1.0) as usize;
    let mut clicked = None;
    for (index, bar) in bars.iter().enumerate() {
        let left = plot.left() + slot * index as f32;
        let column = Rect::from_x_y_ranges(left..=left + slot, plot.y_range());
        let middle = column.center().x;
        if bar.total.flights > 0 {
            let id = ui.scope_id().with(("bar", bar.period.label()));
            let whole = column.with_max_y(rect.bottom());
            let response = ui.interact(whole, id, Sense::click());
            let title = bar.period.label();
            let flights = count(bar.total.flights as usize, "flight");
            let time = match bar.total.without_time < bar.total.flights {
                true => hours(bar.total.time),
                false => "no air time".to_owned(),
            };
            let said = format!("{title}: {time}, {flights}");
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &said));
            let on = response.hovered() || response.has_focus();
            if on {
                ui.painter().rect_filled(column, 0, theme::wash_hover());
            }
            let value = value(&bar.total);
            if value > 0.0 {
                // Never so low that it isn't seen
                let top = y(value).min(plot.bottom() - 2.0);
                let shape = Rect::from_x_y_ranges(
                    middle - width / 2.0..=middle + width / 2.0,
                    top..=plot.bottom(),
                );
                let round = (width / 2.0).min(shape.height()).min(4.0) as u8;
                let radius = CornerRadius {
                    nw: round,
                    ne: round,
                    sw: 0,
                    se: 0,
                };
                ui.painter().rect_filled(shape, radius, theme::accent());
            }
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if on {
                let color = |drawn: bool| match drawn {
                    true => theme::accent(),
                    false => egui::Color32::TRANSPARENT,
                };
                let flights = thousands(bar.total.flights);
                let rows = [
                    (color(!by_flights), "Air time".to_owned(), time),
                    (color(by_flights), "Flights".to_owned(), flights),
                ];
                widgets::values_tooltip(&response, &title, &rows);
            }
            if response.clicked() {
                clicked = Some(bar.period);
            }
        }
        // Counted from January, so that it always has one
        let from_january = match bar.period {
            Period::Month(_, month) => month as usize - 1,
            _ => index,
        };
        let font = theme::body(11.5);
        if from_january.is_multiple_of(every) {
            let at = Pos2::new(middle, plot.bottom() + 12.0);
            ui.painter().text(
                at,
                Align2::CENTER_CENTER,
                &bar.label,
                font.clone(),
                theme::ink_3(),
            );
        }
        if let Some(year) = &bar.year {
            // The first year goes when the next one is too near
            let next = bars.iter().skip(1).position(|bar| bar.year.is_some());
            let room = next.map_or(f32::INFINITY, |next| (next + 1) as f32 * slot);
            if index > 0 || room > 40.0 {
                let at = Pos2::new(middle, plot.bottom() + 28.0);
                ui.painter()
                    .text(at, Align2::CENTER_CENTER, year, font, theme::ink_2());
            }
        }
    }
    if undated > 0 {
        note(
            ui,
            &format!("{} without a date", count(undated as usize, "flight")),
        );
    }
    if let Some(period) = clicked {
        shelf.period = period;
        shelf.filter();
        actions.push(Action::Show(LibraryView::List));
    }
}

/// The aircraft or the batteries, the most flown first
fn gear(
    all: &[EquipmentTotal],
    kind: EquipmentKind,
    shelf: &mut Shelf,
    look: Look,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let (title, open) = match kind {
        EquipmentKind::Aircraft => ("Aircraft", shelf.overview.all_aircraft),
        EquipmentKind::Battery => ("Batteries", shelf.overview.all_batteries),
    };
    heading(ui, title);
    let most = all.iter().map(|one| one.total.time).fold(0.0, f64::max);
    // One more rather than a button for it
    let many = all.len() > FIRST + 1;
    let shown = if many && !open { FIRST } else { all.len() };
    for (index, one) in all[..shown].iter().enumerate() {
        let response = ui.push_id((title, index), |ui| piece(one, kind, most, shelf, look, ui));
        if let Some(serial) = one.serial.clone().filter(|_| response.inner.clicked()) {
            match kind {
                EquipmentKind::Aircraft => shelf.query.aircraft = vec![serial],
                EquipmentKind::Battery => shelf.query.batteries = vec![serial],
            }
            shelf.filter();
            actions.push(Action::Show(LibraryView::List));
        }
    }
    if many {
        let label = match open {
            true => "Show fewer".to_owned(),
            false => format!("Show all {}", all.len()),
        };
        ui.add_space(6.0);
        let said = egui::RichText::new(&label).font(theme::medium(12.5));
        let said = egui::Label::new(said.color(theme::accent())).selectable(false);
        let more = ui.add(said.sense(Sense::click()));
        more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        if more
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            let open = match kind {
                EquipmentKind::Aircraft => &mut shelf.overview.all_aircraft,
                EquipmentKind::Battery => &mut shelf.overview.all_batteries,
            };
            *open = !*open;
        }
    }
}

/// An aircraft or a battery: its name, its flights and its time, over its part of the most flown
fn piece(
    one: &EquipmentTotal,
    kind: EquipmentKind,
    most: f64,
    shelf: &Shelf,
    look: Look,
    ui: &mut Ui,
) -> Response {
    let sense = match one.serial {
        Some(_) => Sense::click(),
        None => Sense::hover(),
    };
    let size = Vec2::new(ui.available_width(), 44.0);
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let name = match (&one.serial, &one.model) {
        (Some(serial), _) => equipment(shelf, look, kind, serial),
        // Of one aircraft or of several: the log tells only the model
        (None, Some(model)) => format!("{model}, no serial"),
        (None, None) => match kind {
            EquipmentKind::Aircraft => "Unknown aircraft".to_owned(),
            EquipmentKind::Battery => "Unknown battery".to_owned(),
        },
    };
    let time = match one.total.without_time < one.total.flights {
        true => hours(one.total.time),
        false => NONE.to_owned(),
    };
    let mut told = count(one.total.flights as usize, "flight");
    // None is what a log that doesn't count them tells
    if let Some(cycles) = one.cycles.filter(|cycles| *cycles > 0) {
        told = format!("{told}, {}", count(cycles as usize, "cycle"));
    }
    if one.serial.is_some() {
        let said = format!("{name}: {time}, {told}");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &said));
    }
    let painter = ui.painter();
    if one.serial.is_some() && (response.hovered() || response.has_focus()) {
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        let around = rect.expand2(Vec2::new(8.0, 0.0));
        painter.rect_filled(around, radius, theme::wash_hover());
    }
    let y = rect.top() + 16.0;
    let right = |x: f32, said: String, font, ink| {
        let at = Pos2::new(x, y);
        painter
            .text(at, Align2::RIGHT_CENTER, said, font, ink)
            .left()
    };
    let end = right(rect.right(), time, theme::mono(12.5), theme::ink());
    // In a column, whatever the times are
    let end = end.min(rect.right() - 92.0) - 12.0;
    let end = right(end, told, theme::body(12.0), theme::ink_3()) - 12.0;
    let font = theme::medium(13.0);
    let room = end - rect.left();
    let name = match one.serial.as_ref() == Some(&name) {
        true => serial_end(painter, &name, room, &font),
        false => name,
    };
    let ink = match one.serial {
        Some(_) => theme::ink(),
        None => theme::ink_3(),
    };
    text(painter, Pos2::new(rect.left(), y), room, &name, font, ink);

    let whole = Rect::from_x_y_ranges(rect.x_range(), rect.top() + 30.0..=rect.top() + 34.0);
    painter.rect_filled(whole, 2, theme::wash_selected());
    if one.total.time > 0.0 && most > 0.0 {
        let width = (whole.width() * (one.total.time / most) as f32).max(4.0);
        let part = whole.with_max_x(whole.left() + width);
        painter.rect_filled(part, 2, theme::accent());
    }
    match one.serial {
        Some(_) => response.on_hover_cursor(egui::CursorIcon::PointingHand),
        None => response,
    }
}

/// The flights that went the farthest in each way: a click opens one
fn records(stats: &Stats, shelf: &Shelf, look: Look, ui: &mut Ui, actions: &mut Vec<Action>) {
    type Value = fn(&FlightRow, Look) -> String;
    let all = &stats.records;
    let all: [(&str, &Option<FlightRow>, Value); 4] = [
        ("Longest", &all.longest, |flight, _| air_time(flight)),
        ("Farthest", &all.farthest, |flight, look| {
            look.distance(flight.max_distance)
        }),
        ("Highest", &all.highest, |flight, look| {
            look.height(flight.max_height)
        }),
        ("Fastest", &all.fastest, |flight, look| {
            look.speed(flight.max_speed)
        }),
    ];
    let all: Vec<_> = (all.iter())
        .filter_map(|(title, flight, value)| Some((*title, flight.as_ref()?, value)))
        .collect();
    // Of one flight, they only repeat what it tells
    if all.is_empty() || stats.total.flights < 2 {
        return;
    }
    ui.add_space(GAP);
    heading(ui, "Records");
    let across = if ui.available_width() < 900.0 { 2 } else { 4 };
    let size = Vec2::new(
        ui.available_width(),
        72.0 * all.len().div_ceil(across) as f32,
    );
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let width = rect.width() / across as f32;
    for (index, (title, flight, value)) in all.into_iter().enumerate() {
        let at = Vec2::new(
            width * (index % across) as f32,
            72.0 * (index / across) as f32,
        );
        let place = Rect::from_min_size(rect.min + at, Vec2::new(width, 64.0));
        let id = ui.scope_id().with(("record", title));
        let response = ui.interact(place, id, Sense::click());
        let row = shelf.row(&flight.id);
        let small;
        let row = match row {
            Some(row) => row,
            None => {
                small = Row::from(flight.clone());
                &small
            }
        };
        let value = value(flight, look);
        let name = row.title();
        let said = format!("{title}: {value}, {name}");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &said));
        let painter = ui.painter();
        if response.hovered() || response.has_focus() {
            let radius = CornerRadius::same(theme::CONTROL_RADIUS);
            let around = place
                .with_min_x(place.left() - 8.0)
                .shrink2(Vec2::new(4.0, 0.0));
            painter.rect_filled(around, radius, theme::wash_hover());
        }
        let square = Rect::from_center_size(
            Pos2::new(place.left() + 24.0, place.center().y),
            Vec2::splat(48.0),
        );
        track(painter, square, row, 1.2);
        if row.track.is_empty() {
            let icon = Rect::from_center_size(square.center(), Vec2::splat(18.0));
            icons::paint(painter, icon, Icon::Aircraft, theme::ink_3());
        }
        let left = square.right() + 12.0;
        let room = place.right() - 12.0 - left;
        let at = |dy: f32| Pos2::new(left, place.center().y + dy);
        text(
            painter,
            at(-18.0),
            room,
            title,
            theme::body(12.0),
            theme::ink_3(),
        );
        text(
            painter,
            at(0.0),
            room,
            &value,
            theme::mono(15.0),
            theme::ink(),
        );
        text(
            painter,
            at(18.0),
            room,
            &name,
            theme::body(12.0),
            theme::ink_3(),
        );
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let date = row.start().map(|start| day(&start, true));
        let whole: Vec<String> = [name].into_iter().chain(date).collect();
        if response.on_hover_text(whole.join("\n")).clicked() {
            actions.push(Action::Open(flight.id.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn months(all: &[(&str, u64)]) -> Vec<MonthTotal> {
        let month = |(month, flights): &(&str, u64)| MonthTotal {
            month: (*month).to_owned(),
            total: Total {
                flights: *flights,
                ..Total::default()
            },
        };
        all.iter().map(month).collect()
    }

    fn shown(all: &[(&str, u64)], period: Period) -> (Vec<Period>, Vec<u64>) {
        let bars = bars(&months(all), period);
        let periods = bars.iter().map(|bar| bar.period).collect();
        (periods, bars.iter().map(|bar| bar.total.flights).collect())
    }

    #[test]
    fn months_without_flights_are_shown_and_many_months_are_years() {
        let (periods, flights) = shown(&[("2026-01", 2), ("2026-03", 5)], Period::Any);
        assert_eq!(periods.len(), 12);
        assert_eq!(periods[0], Period::Month(2025, 4));
        assert_eq!(flights[9..], [2, 0, 5]);

        // The whole of the year that is chosen
        let (periods, flights) = shown(&[("2026-03", 5)], Period::Month(2026, 3));
        assert_eq!(periods[0], Period::Month(2026, 1));
        assert_eq!((periods.len(), flights[2]), (12, 5));

        let many = [("2020-12", 1), ("2023-01", 2), ("2023-12", 4)];
        let (periods, flights) = shown(&many, Period::Any);
        let years = [2020, 2021, 2022, 2023].map(Period::Year);
        assert_eq!(periods, years);
        assert_eq!(flights, [1, 0, 0, 6]);
        assert!(shown(&[], Period::Any).0.is_empty());
    }

    #[test]
    fn the_pace_is_of_the_months_with_flights() {
        let told = |all: &[(&str, u64)]| pace(&months(all));
        assert_eq!(told(&[("2026-01", 4)]), None);
        let expected = Some("avg 3 per month".to_owned());
        assert_eq!(told(&[("2020-01", 2), ("2026-03", 4)]), expected);
        let expected = Some("avg 2.5 per month".to_owned());
        assert_eq!(told(&[("2020-01", 1), ("2026-03", 4)]), expected);
        let expected = Some("avg 1,250 per month".to_owned());
        assert_eq!(told(&[("2020-01", 1000), ("2026-03", 1500)]), expected);
    }

    #[test]
    fn the_scale_has_round_numbers() {
        assert_eq!(step(3.0, true), 1.0);
        assert_eq!(step(130.0, true), 50.0);
        assert_eq!(step(50.0 * 60.0, false), 15.0 * 60.0);
        assert_eq!(step(30.0 * 3600.0, false), 10.0 * 3600.0);
        assert_eq!(step(0.0, false), 60.0);
    }

    #[test]
    fn times_are_told_in_hours_and_minutes() {
        let told = [32.0, 59.7, 2760.0, 3600.0, 151_800.0, 4_466_000.0].map(hours);
        let expected = ["32 s", "1 min", "46 min", "1 h", "42 h 10 min", "1,240 h"];
        assert_eq!(told, expected);
    }
}
