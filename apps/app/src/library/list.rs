//! The flights of the library, one a line: only those in view are drawn, and asked

use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    theme,
    widgets::{self, Kind},
};
use dronerefly_library::{EquipmentKind, FlightState, Sort};
use egui::{
    Align, Align2, Color32, CornerRadius, Key, Layout, Modifiers, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};

use super::nav::text;
use super::screen::{air_time, color, day, equipment, serial_end, track, Look, NONE};
use super::shelf::{Fold, Period, Row, Shelf, MONTH, ROW};
use super::{count, Action, LibraryView};
use crate::desktop::slide::faded;
use crate::platform::key;

/// As high as the name of the library beside it
const HEADER: f32 = super::bar::HEADER + 16.0;
const PAD: f32 = 14.0;

/// The columns after the name: what they are, their width, and how they sort
struct Column {
    title: &'static str,
    width: f32,
    sort: Option<Sort>,
    /// Its values are numbers, at its right
    number: bool,
    text: fn(&Shelf, &Row, Look) -> String,
}

const DATE: f32 = 104.0;

const COLUMNS: [Column; 4] = [
    Column {
        title: "Aircraft",
        width: 160.0,
        sort: None,
        number: false,
        text: |shelf, row, look| look.aircraft(shelf, &row.flight),
    },
    Column {
        title: "Air time",
        width: 80.0,
        sort: Some(Sort::AirTime),
        number: true,
        text: |_, row, _| air_time(&row.flight),
    },
    Column {
        title: "Distance",
        width: 84.0,
        sort: Some(Sort::Distance),
        number: true,
        text: |_, row, look| look.distance(row.flight.distance),
    },
    Column {
        title: "Height",
        width: 78.0,
        sort: Some(Sort::MaxHeight),
        number: true,
        text: |_, row, look| look.height(row.flight.max_height),
    },
];

/// The columns that fit in a width: the name keeps its room, and the last ones go first
fn columns(width: f32) -> &'static [Column] {
    const NAME: f32 = 250.0;
    let mut room = width - NAME - DATE - PAD;
    let fit = COLUMNS.iter().take_while(|column| {
        room -= column.width;
        room >= 0.0
    });
    &COLUMNS[..fit.count()]
}

/// The search by its key, and when nothing is typed anywhere, those of the list, and of the flight
/// chosen beside it or the map
pub fn keys(shelf: &mut Shelf, view: LibraryView, ui: &Ui, actions: &mut Vec<Action>) {
    let ctx = ui.ctx();
    // On the web, the browser takes it
    if cfg!(not(target_arch = "wasm32")) && ctx.input_mut(|i| i.consume_shortcut(&crate::app::FIND))
    {
        shelf.search = true;
    }
    if view == LibraryView::Overview
        || ctx.egui_wants_keyboard_input()
        || egui::Popup::is_any_open(ctx)
    {
        return;
    }
    let pressed = |modifiers, key| ctx.input_mut(|i| i.consume_key(modifiers, key));
    let list = view == LibraryView::List;
    if list && pressed(Modifiers::COMMAND, Key::A) {
        shelf.choose_all();
    }
    let arrows = [(Key::ArrowUp, -1), (Key::ArrowDown, 1)];
    for (key, by) in arrows.into_iter().filter(|_| list) {
        if pressed(Modifiers::SHIFT, key) {
            shelf.step(by, true);
        } else if pressed(Modifiers::NONE, key) {
            shelf.step(by, false);
        }
    }
    if pressed(Modifiers::NONE, Key::Enter) {
        let one = shelf.one().filter(|_| !shelf.query.trash);
        actions.extend(one.map(|row| Action::Open(row.flight.id.clone())));
    }
    let erase = pressed(Modifiers::NONE, Key::Delete) || pressed(Modifiers::NONE, Key::Backspace);
    if erase && !shelf.query.trash && shelf.can_delete() {
        actions.push(Action::Delete(shelf.chosen_ids()));
    }
}

/// How wide the flights are
enum Wide<'a> {
    /// All that is known of them, in these columns
    Whole(&'static [Column], Look),
    /// Beside the player, where this one is open: their track, their name, their date and their time
    Folded(Option<&'a str>),
    /// Alone on a phone, with the flight that is open
    Phone(Option<&'a str>),
    /// On the way from one to the other
    Between(&'static [Column], Look, &'a Folding<'a>),
}

/// How far the list is on its way beside the player
pub struct Folding<'a> {
    /// The flight that is open
    pub open: Option<&'a str>,
    /// From 0 when it is whole to 1
    pub part: f32,
    /// How wide it is whole, and beside the player
    pub whole: f32,
    pub folded: f32,
}

pub fn ui(shelf: &mut Shelf, look: Look, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    if shelf.query.trash {
        trash(shelf, ui, actions);
    }
    let columns = columns(ui.available_width());
    header(shelf, columns, ui);
    let top = ui.cursor().top();
    if shelf.is_filtered() {
        filtered(shelf, look, true, ui);
    }
    shelf.filters_height = ui.cursor().top() - top;
    let said = match (shelf.query.trash, shelf.is_filtered()) {
        (true, false) => ("The trash is empty", "Deleted flights are kept here."),
        (_, true) => ("No flight found", "Try other words, or fewer filters."),
        (false, false) => NONE_YET,
    };
    lines(shelf, Wide::Whole(columns, look), said, ui, actions);
}

const NONE_YET: (&str, &str) = ("No flights", "Drop your flight logs here to add them.");

/// The same beside the player, as they are filtered in the library
pub fn folded(
    shelf: &mut Shelf,
    look: Look,
    open: Option<&str>,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    // The trash is of the whole library
    if shelf.query.trash {
        shelf.query.trash = false;
        shelf.filter();
    }
    let height = filters_line(shelf, look, ui);
    ui.add_space(height);
    let said = match shelf.is_filtered() {
        true => ("No flight found", "The filters are in the library."),
        false => NONE_YET,
    };
    lines(shelf, Wide::Folded(open), said, ui, actions);
}

/// The same alone on the screen of a phone, where a touch also goes back to the flight that plays
pub fn on_a_phone(shelf: &mut Shelf, open: Option<&str>, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let none = ("No flights yet", "They are added from a computer.");
    lines(shelf, Wide::Phone(open), none, ui, actions);
}

/// The filters that are on, in a line beside the player, and how high it is
fn filters_line(shelf: &Shelf, look: Look, ui: &Ui) -> f32 {
    const HEIGHT: f32 = 30.0;
    let filters = filters(shelf, look, ui.painter());
    if filters.is_empty() {
        return 0.0;
    }
    let rect = ui.available_rect_before_wrap();
    let rect = rect.with_max_y(rect.top() + HEIGHT);
    let at = rect.left_center() + Vec2::new(PAD, 0.0);
    let (room, font) = (rect.width() - 2.0 * PAD, theme::body(12.0));
    text(ui.painter(), at, room, &filters, font, theme::ink_3());
    let line = Stroke::new(1.0, theme::line().gamma_multiply(0.5));
    ui.painter().hline(rect.x_range(), rect.bottom(), line);
    let id = ui.scope_id().with("filters line");
    ui.interact(rect, id, Sense::hover())
        .on_hover_text(&filters);
    HEIGHT
}

/// The list on its way beside the player: what is told of the flights goes out, and what is told
/// there comes in, each flight where it was
pub fn folding(shelf: &mut Shelf, look: Look, folding: &Folding, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let columns = columns(folding.whole);
    let (gone, come) = faded(folding.part);
    let rect = ui.available_rect_before_wrap();
    let part = |ui: &mut Ui, name: &str, top: f32, width: f32, opacity: f32| {
        let min = Pos2::new(rect.left(), top);
        let place = Rect::from_min_size(min, Vec2::new(width, rect.height()));
        let mut part = ui.new_child(UiBuilder::new().id_salt(name).max_rect(place));
        part.spacing_mut().item_spacing.y = 0.0;
        part.multiply_opacity(opacity);
        part
    };
    if gone > 0.0 {
        let ui = &mut part(ui, "titles", rect.top(), folding.whole, gone);
        header(shelf, columns, ui);
    }
    let top = rect.top() + HEADER;
    let mut filters = 0.0;
    if shelf.is_filtered() {
        if gone > 0.0 {
            let ui = &mut part(ui, "filters", top, folding.whole, gone);
            filtered(shelf, look, true, ui);
        }
        let ui = &part(ui, "filters line", top, folding.folded, come);
        let line = filters_line(shelf, look, ui);
        filters = egui::lerp(shelf.filters_height..=line, folding.part);
    }
    ui.add_space(HEADER + filters);
    lines(
        shelf,
        Wide::Between(columns, look, folding),
        NONE_YET,
        ui,
        &mut Vec::new(),
    );
}

/// The flights under their months, in the same places whatever their width is: `none` is said when
/// there are none
fn lines(
    shelf: &mut Shelf,
    wide: Wide,
    none: (&str, &str),
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    if shelf.rows.is_empty() && !shelf.asking && !shelf.changed {
        let (title, detail) = if shelf.unseen { UNSEEN } else { none };
        return widgets::placeholder(ui, Icon::Search, title, detail);
    }
    let mut area = egui::ScrollArea::vertical()
        .id_salt(("library flights", shelf.serial))
        .auto_shrink(false);
    let fold = match wide {
        Wide::Whole(..) => Fold::Whole,
        Wide::Between(..) => Fold::Between,
        Wide::Folded(_) | Wide::Phone(_) => Fold::Folded,
    };
    if shelf.scroll.0 != fold {
        area = area.vertical_scroll_offset(shelf.scroll.1);
    }
    if std::mem::take(&mut shelf.to_top) {
        area = area.vertical_scroll_offset(0.0);
    }
    let shown = area.show_viewport(ui, |ui, viewport| {
        let origin = ui.max_rect().min;
        let width = ui.available_width();
        ui.set_height(shelf.height().max(viewport.height()));
        let line = Stroke::new(1.0, theme::line());
        shelf.want(viewport.bottom());
        let to = match wide {
            Wide::Whole(..) if std::mem::take(&mut shelf.to_chosen) => shelf.head(),
            // Once it is there
            Wide::Folded(Some(open)) if shelf.to_open => shelf.position(open),
            _ => None,
        };
        if let Some(top) = to.map(|at| shelf.tops[at]) {
            shelf.to_open = false;
            let at = origin + Vec2::new(0.0, top);
            ui.scroll_to_rect(Rect::from_min_size(at, Vec2::new(width, ROW)), None);
        }
        for (y, month) in &shelf.months {
            if y + MONTH > viewport.top() && *y < viewport.bottom() {
                let at = origin + Vec2::new(PAD, y + MONTH - 12.0);
                let font = theme::medium(12.0);
                ui.painter()
                    .text(at, Align2::LEFT_CENTER, month, font, theme::ink_3());
                let y = origin.y + y + MONTH;
                ui.painter().hline(origin.x..=origin.x + width, y, line);
            }
        }
        for index in shelf.between(viewport.top(), viewport.bottom()) {
            let at = origin + Vec2::new(0.0, shelf.tops[index]);
            let rect = Rect::from_min_size(at, Vec2::new(width, ROW));
            match wide {
                Wide::Whole(columns, look) => {
                    flight(shelf, index, columns, look, rect, ui, actions);
                }
                Wide::Folded(open) => {
                    if beside(&shelf.rows[index], open, rect, ui)
                        && open != Some(&*shelf.rows[index].flight.id)
                    {
                        actions.push(Action::Open(shelf.rows[index].flight.id.clone()));
                    }
                }
                Wide::Phone(open) => {
                    if beside(&shelf.rows[index], open, rect, ui) {
                        actions.push(Action::Open(shelf.rows[index].flight.id.clone()));
                    }
                }
                Wide::Between(columns, look, folding) => {
                    between(shelf, index, columns, look, folding, rect, ui);
                }
            }
        }
    });
    shelf.scroll = (fold, shown.state.clamped_offset().y);
}

/// A flight on the way beside the player
fn between(
    shelf: &Shelf,
    index: usize,
    columns: &[Column],
    look: Look,
    folding: &Folding,
    rect: Rect,
    ui: &Ui,
) {
    let row = &shelf.rows[index];
    let id = &row.flight.id;
    let on = match folding.open {
        Some(open) => open == id,
        None => shelf.chosen.contains(id),
    };
    let painter = ui.painter();
    if on {
        painter.rect_filled(rect, 0, theme::accent().gamma_multiply(0.16));
    }
    let line = Stroke::new(1.0, theme::line().gamma_multiply(0.5));
    painter.hline(rect.x_range(), rect.bottom(), line);
    let y = rect.center().y;
    let small = Rect::from_center_size(Pos2::new(rect.left() + PAD + 22.0, y), Vec2::splat(44.0));
    let ready = picture(painter, small, row);
    let (gone, come) = faded(folding.part);
    let (mut going, mut coming) = (painter.clone(), painter.clone());
    going.multiply_opacity(gone);
    coming.multiply_opacity(come);
    let whole = Rect::from_min_size(rect.min, Vec2::new(folding.whole, ROW));
    let places = places(whole, columns);
    if gone > 0.0 {
        details(&going, shelf, row, columns, look, &places, ready);
    }
    let left = small.right() + 12.0;
    let right = rect.left() + folding.folded - PAD;
    let first = if has_two_lines(row) { y - 9.0 } else { y };
    let first = egui::lerp(first..=y - 8.5, folding.part);
    let mut x = left;
    if let Some(color) = color(row.flight.color.as_deref()) {
        going.circle_filled(Pos2::new(x + 4.0, first), 4.0, color);
        x += egui::lerp(15.0..=0.0, folding.part);
    }
    let room = egui::lerp(places[0].right()..=right, folding.part) - x;
    let font = theme::medium(NAME);
    let ink = name_ink(row);
    text(painter, Pos2::new(x, first), room, &row.title(), font, ink);
    if gone > 0.0 {
        under_name(&going, row, y, left, places[0].right());
    }
    if come > 0.0 {
        when(&coming, row, y, left, right);
    }
}

/// A flight beside the player, or on a phone: whether it is clicked
fn beside(row: &Row, open: Option<&str>, rect: Rect, ui: &Ui) -> bool {
    let id = &row.flight.id;
    let on = open == Some(&**id);
    let response = ui.interact(rect, ui.scope_id().with(("beside", id)), Sense::click());
    let painter = ui.painter();
    if on {
        painter.rect_filled(rect, 0, theme::accent().gamma_multiply(0.16));
    } else if response.hovered() {
        painter.rect_filled(rect, 0, theme::wash());
    }
    let line = Stroke::new(1.0, theme::line().gamma_multiply(0.5));
    painter.hline(rect.x_range(), rect.bottom(), line);
    let inside = rect
        .with_min_x(rect.left() + PAD)
        .with_max_x(rect.right() - PAD);
    in_short(row, on, inside, response, ui).clicked()
}

/// Over the trash: what it is, and what empties it
fn trash(shelf: &Shelf, ui: &mut Ui, actions: &mut Vec<Action>) {
    let size = Vec2::new(ui.available_width(), 46.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let inside = rect.shrink2(Vec2::new(PAD, 0.0));
    let layout = Layout::right_to_left(Align::Center);
    let mut ui = ui.new_child(UiBuilder::new().max_rect(inside).layout(layout));
    if shelf.can().purge && !shelf.rows.is_empty() {
        let there = shelf.next.is_none();
        let button = ui.add_enabled_ui(there, |ui| {
            widgets::button(ui, Kind::Secondary, Some(Icon::Trash), "Empty the trash…")
        });
        if button.inner.clicked() {
            actions.push(Action::EmptyTrash);
        }
    }
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        let said = egui::RichText::new("Kept here until you delete them for good");
        let said = said.font(theme::body(13.0)).color(theme::ink_2());
        ui.add(egui::Label::new(said).truncate());
    });
}

/// What the aircraft or the batteries ticked are called
fn gear(
    shelf: &Shelf,
    look: Look,
    kind: EquipmentKind,
    serials: &[String],
    painter: &egui::Painter,
) -> Vec<String> {
    let name = |serial: &String| {
        let name = equipment(shelf, look, kind, serial);
        match name == *serial {
            true => serial_end(painter, serial, 170.0, &theme::body(12.5)),
            false => name,
        }
    };
    serials.iter().map(name).collect()
}

/// The filters that are on, in words
pub fn filters(shelf: &Shelf, look: Look, painter: &egui::Painter) -> String {
    let query = &shelf.query;
    let typed = query.text.trim();
    let mut all = Vec::new();
    if !typed.is_empty() {
        all.push(format!("“{typed}”"));
    }
    if shelf.period != Period::Any {
        all.push(shelf.period.label());
    }
    all.extend(query.tags.iter().cloned());
    all.extend(query.people.iter().map(|name| by(name)));
    let of = |kind, serials: &[String]| gear(shelf, look, kind, serials, painter);
    all.extend(of(EquipmentKind::Aircraft, &query.aircraft));
    all.extend(of(EquipmentKind::Battery, &query.batteries));
    all.join(", ")
}

fn by(name: &str) -> String {
    format!("Added by {name}")
}

/// Instead of the flights, when only the server knows which they are
pub const UNSEEN: (&str, &str) = (
    "Not without the server",
    "This wasn't looked at on this computer before.",
);

/// The filters that are on, each taken off by a click, and how many flights fit them, or are chosen
/// in the `list`
pub fn filtered(shelf: &mut Shelf, look: Look, list: bool, ui: &mut Ui) {
    let query = &shelf.query;
    let of = |kind, serials: &[String]| gear(shelf, look, kind, serials, ui.painter());
    let typed = query.text.trim();
    let text = (!typed.is_empty()).then(|| format!("“{typed}”"));
    let date = (shelf.period != Period::Any).then(|| shelf.period.label());
    let all: [Vec<String>; 6] = [
        text.into_iter().collect(),
        date.into_iter().collect(),
        query.tags.clone(),
        query.people.iter().map(|name| by(name)).collect(),
        of(EquipmentKind::Aircraft, &query.aircraft),
        of(EquipmentKind::Battery, &query.batteries),
    ];
    let found = super::thousands(shelf.total as u64);
    let whole = match shelf.query.trash {
        true => Some(shelf.facts.trash),
        false => shelf.facts.info.as_ref().and_then(|info| info.count),
    };
    let chosen = shelf.chosen.len();
    let count = match whole {
        _ if list && chosen > 1 => format!("{} selected", super::thousands(chosen as u64)),
        Some(whole) => format!("{found} of {}", count(whole as usize, "flight")),
        None => count(shelf.total, "flight"),
    };
    let count = (ui.painter()).layout_no_wrap(count, theme::mono(12.0), theme::ink_3());
    let mut off = None;
    let margin = egui::Margin::symmetric(PAD as i8, 10);
    egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        let row = ui.available_rect_before_wrap();
        // In the middle of the first line of filters
        let at = Pos2::new(
            row.right() - count.size().x,
            row.top() + (24.0 - count.size().y) / 2.0,
        );
        let room = at.x - 12.0 - row.left();
        ui.painter().galley(at, count, theme::ink_3());
        ui.set_max_width(room.max(0.0));
        // No higher than the filters
        ui.spacing_mut().interact_size.y = 24.0;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
            for (part, names) in all.iter().enumerate() {
                for (index, name) in names.iter().enumerate() {
                    if super::panel::chip(ui, name, None, true).is_some() {
                        off = Some((part, index));
                    }
                }
            }
        });
    });
    let Some((part, index)) = off else {
        return;
    };
    let query = &mut shelf.query;
    match part {
        0 => query.text.clear(),
        1 => shelf.period = Period::Any,
        2 => drop(query.tags.remove(index)),
        3 => drop(query.people.remove(index)),
        4 => drop(query.aircraft.remove(index)),
        _ => drop(query.batteries.remove(index)),
    }
    shelf.filter();
}

fn header(shelf: &mut Shelf, columns: &[Column], ui: &mut Ui) {
    let size = Vec2::new(ui.available_width(), HEADER);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let line = Stroke::new(1.0, theme::line());
    ui.painter().hline(rect.x_range(), rect.top(), line);
    ui.painter().hline(rect.x_range(), rect.bottom(), line);
    let places = places(rect, columns);
    let mut clicked = None;
    let titles = [
        ("Name", Some(Sort::Name), false),
        ("Date", Some(Sort::Start), false),
    ];
    let titles = (titles.into_iter()).chain(columns.iter().map(|c| (c.title, c.sort, c.number)));
    for ((title, sort, number), place) in titles.zip(places) {
        let on = sort == Some(shelf.sort);
        let ink = if on { theme::ink() } else { theme::ink_3() };
        let (at, align) = match number {
            true => (place.right_center(), Align2::RIGHT_CENTER),
            false => (place.left_center(), Align2::LEFT_CENTER),
        };
        let drawn = ui
            .painter()
            .text(at, align, title, theme::medium(12.0), ink);
        let Some(sort) = sort else {
            continue;
        };
        if on {
            // Down from the latest, the longest or the highest
            let x = match number {
                true => drawn.left() - 8.0,
                false => drawn.right() + 8.0,
            };
            arrow(
                ui.painter(),
                Pos2::new(x, rect.center().y),
                shelf.descending,
            );
        }
        let response = ui.interact(place, ui.scope_id().with(("sort", title)), Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("Sort by {title}"))
        });
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            clicked = Some(sort);
        }
    }
    if let Some(sort) = clicked {
        // Names from A, the rest from the greatest
        shelf.descending = match sort == shelf.sort {
            true => !shelf.descending,
            false => sort != Sort::Name,
        };
        shelf.sort = sort;
        shelf.filter();
    }
}

fn arrow(painter: &egui::Painter, center: Pos2, down: bool) {
    if down {
        return widgets::chevron(painter, center, theme::ink_2());
    }
    let at = |x: f32, y: f32| center + Vec2::new(x, y);
    let line = vec![at(-3.5, 1.75), at(0.0, -1.75), at(3.5, 1.75)];
    painter.add(egui::Shape::line(line, Stroke::new(1.25, theme::ink_2())));
}

/// The places of the name, of the date and of the columns in a line
fn places(rect: Rect, columns: &[Column]) -> Vec<Rect> {
    let width: f32 = columns.iter().map(|column| column.width).sum();
    let mut x = rect.right() - PAD - width - DATE;
    let name = rect.with_min_x(rect.left() + PAD).with_max_x(x - PAD);
    let mut places = vec![name];
    for width in [DATE].into_iter().chain(columns.iter().map(|c| c.width)) {
        places.push(rect.with_min_x(x).with_max_x(x + width));
        x += width;
    }
    places
}

/// A line of the list, and what a click on it does
fn flight(
    shelf: &mut Shelf,
    index: usize,
    columns: &[Column],
    look: Look,
    rect: Rect,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let row = &shelf.rows[index];
    let id = row.flight.id.clone();
    let on = shelf.chosen.contains(&id);
    let title = row.title();
    let response = ui.interact(rect, ui.scope_id().with(("flight", &id)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &title));
    let painter = ui.painter();
    if on {
        painter.rect_filled(rect, 0, theme::accent().gamma_multiply(0.16));
    } else if response.hovered() {
        painter.rect_filled(rect, 0, theme::wash());
    }
    let line = Stroke::new(1.0, theme::line().gamma_multiply(0.5));
    painter.hline(rect.x_range(), rect.bottom(), line);

    let places = places(rect, columns);
    let mut x = places[0].left();
    let mut on_box = false;
    if shelf.chosen.len() > 1 {
        let place = Rect::from_center_size(Pos2::new(x + 8.0, rect.center().y), Vec2::splat(16.0));
        check_box(painter, place, on);
        let pointer = response.interact_pointer_pos();
        on_box = pointer.is_some_and(|at| at.x < place.right() + 6.0);
        x += 28.0;
    }
    let small = Rect::from_center_size(Pos2::new(x + 22.0, rect.center().y), Vec2::splat(44.0));
    let ready = picture(painter, small, row);
    let response = explained(response, small, row);
    x = small.right() + 12.0;
    name(painter, row, &title, rect.center().y, x, places[0].right());

    details(painter, shelf, row, columns, look, &places, ready);
    clicks(shelf, &id, on_box, response, ui, actions);
}

/// What is known of a flight, in its columns
fn details(
    painter: &egui::Painter,
    shelf: &Shelf,
    row: &Row,
    columns: &[Column],
    look: Look,
    places: &[Rect],
    ready: bool,
) {
    let start = row.start();
    let date = start.as_ref();
    let at = |dy: f32| Pos2::new(places[1].left(), places[1].center().y + dy);
    let year = shelf.sort != Sort::Start;
    let date_ink = if date.is_some() {
        theme::ink()
    } else {
        theme::ink_3()
    };
    let day = date.map_or(NONE.into(), |start| day(start, year));
    let up = if date.is_some() { -8.0 } else { 0.0 };
    text(
        painter,
        at(up),
        DATE - 8.0,
        &day,
        theme::body(13.0),
        date_ink,
    );
    if let Some(start) = date {
        let hour = start.strftime("%H:%M").to_string();
        text(
            painter,
            at(9.0),
            DATE,
            &hour,
            theme::body(12.0),
            theme::ink_3(),
        );
    }
    for (column, place) in columns.iter().zip(&places[2..]) {
        let value = (column.text)(shelf, row, look);
        let known = ready && value != NONE;
        let ink = if known { theme::ink() } else { theme::ink_3() };
        match column.number {
            true => {
                let font = theme::mono(12.5);
                painter.text(place.right_center(), Align2::RIGHT_CENTER, value, font, ink);
            }
            false => {
                let width = place.width() - 12.0;
                text(
                    painter,
                    place.left_center(),
                    width,
                    &value,
                    theme::body(13.0),
                    ink,
                );
            }
        }
    }
}

/// What a click on a flight of the list does, and its menu
fn clicks(
    shelf: &mut Shelf,
    id: &str,
    on_box: bool,
    response: Response,
    ui: &Ui,
    actions: &mut Vec<Action>,
) {
    let trash = shelf.query.trash;
    let modifiers = ui.input(|i| i.modifiers);
    if response.double_clicked() && !trash && !on_box {
        shelf.choose(id);
        actions.push(Action::Open(id.to_owned()));
    } else if response.clicked() {
        // What was typed elsewhere ends
        if let Some(focused) = ui.memory(|m| m.focused()) {
            ui.memory_mut(|m| m.surrender_focus(focused));
        }
        if modifiers.command || on_box {
            shelf.toggle(id);
        } else if modifiers.shift {
            shelf.extend(id);
        } else {
            shelf.choose(id);
        }
    }
    if response.secondary_clicked() && !shelf.chosen.contains(id) {
        shelf.choose(id);
    }
    let (delete, purge) = (shelf.can_delete(), shelf.can().purge);
    if trash && !delete && !purge {
        return;
    }
    crate::controls::context_menu(&response, 200.0, |ui| {
        let ids = || shelf.chosen_ids();
        let mut chosen = None;
        let mut item = |ui: &mut Ui, icon: Icon, label: &str, action: Action| {
            if widgets::menu_row(ui, Some(icon), label, None, false).clicked() {
                chosen = Some(action);
            }
        };
        if trash {
            if delete {
                item(ui, Icon::Left, "Put back", Action::Restore(ids()));
            }
            if purge {
                item(ui, Icon::Trash, "Delete for good…", Action::Purge(ids()));
            }
        } else {
            item(ui, Icon::Play, "Open", Action::Open(id.to_owned()));
            let submenu = widgets::submenu_row(ui, Some(Icon::Export), "Export", |ui| {
                let rows = ids().into_iter().filter_map(|id| shelf.row(&id));
                super::export::menu(rows.map(|row| &row.flight), ui)
            });
            let export = submenu.flatten().map(|what| Action::Export(ids(), what));
            if delete {
                let label = delete_label(shelf);
                item(ui, Icon::Trash, label, Action::Delete(ids()));
            }
            chosen = chosen.or(export);
        }
        if let Some(chosen) = chosen {
            actions.push(chosen);
            ui.close();
        }
    });
}

pub fn delete_label(shelf: &Shelf) -> &'static str {
    match shelf.has().trash {
        true => "Move to the trash",
        false if shelf.handle.in_memory.is_some() => "Remove from this session",
        false => "Delete for good…",
    }
}

/// The small track, or why there is none: whether the flight could be read
fn picture(painter: &egui::Painter, rect: Rect, row: &Row) -> bool {
    let ready = row.flight.state == FlightState::Ready;
    let (icon, ink) = match row.flight.state {
        FlightState::Ready if !row.track.is_empty() => {
            track(painter, rect, row, 1.2);
            return true;
        }
        // Nothing is wrong with it: flown without GPS
        FlightState::Ready => (Icon::Aircraft, theme::ink_3()),
        FlightState::Waiting => (Icon::Key, theme::warning()),
        FlightState::Failed => (Icon::Warning, theme::warning()),
    };
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    painter.rect_filled(rect, radius, theme::chrome());
    let place = Rect::from_center_size(rect.center(), Vec2::splat(18.0));
    icons::paint(painter, place, icon, ink);
    ready
}

/// Tells why a flight has no track, over its [`picture`]
fn explained(response: Response, rect: Rect, row: &Row) -> Response {
    let over = response.hover_pos().is_some_and(|at| rect.contains(at));
    if over && row.flight.state == FlightState::Ready && row.track.is_empty() {
        return response.on_hover_text_at_pointer("No GPS position in this log");
    }
    response
}

/// The size of the name of a flight
const NAME: f32 = 13.5;

/// Why a flight couldn't be read
fn why(row: &Row) -> Option<&'static str> {
    match row.flight.state {
        FlightState::Ready => None,
        FlightState::Waiting if key::OWN => Some("Encrypted: needs a DJI key"),
        FlightState::Waiting => Some("Encrypted, without its keys"),
        FlightState::Failed => Some("This log can't be read"),
    }
}

fn has_two_lines(row: &Row) -> bool {
    why(row).is_some() || !row.flight.tags.is_empty()
}

fn name_ink(row: &Row) -> Color32 {
    match why(row) {
        Some(_) => theme::ink_3(),
        None => theme::ink(),
    }
}

/// The name of a flight, and under it its tags or why it couldn't be read
fn name(painter: &egui::Painter, row: &Row, title: &str, y: f32, left: f32, right: f32) {
    let first = if has_two_lines(row) { y - 9.0 } else { y };
    let mut x = left;
    if let Some(color) = color(row.flight.color.as_deref()) {
        painter.circle_filled(Pos2::new(x + 4.0, first), 4.0, color);
        x += 15.0;
    }
    let (at, font) = (Pos2::new(x, first), theme::medium(NAME));
    text(painter, at, right - x, title, font, name_ink(row));
    under_name(painter, row, y, left, right);
}

fn under_name(painter: &egui::Painter, row: &Row, y: f32, left: f32, right: f32) {
    if let Some(why) = why(row) {
        let (at, font) = (Pos2::new(left, y + 10.0), theme::body(12.0));
        text(painter, at, right - left, why, font, theme::warning());
        return;
    }
    let mut x = left;
    for tag in &row.flight.tags {
        let font = theme::body(11.0);
        let galley = painter.layout_no_wrap(tag.clone(), font, theme::ink_2());
        let size = galley.size() + Vec2::new(12.0, 4.0);
        if x + size.x > right {
            let font = theme::body(11.0);
            let at = Pos2::new(x, y + 10.0);
            painter.text(at, Align2::LEFT_CENTER, "…", font, theme::ink_3());
            break;
        }
        let place = Rect::from_min_size(Pos2::new(x, y + 10.0 - size.y / 2.0), size);
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        painter.rect_filled(place, radius, theme::wash_selected());
        painter.galley(place.min + Vec2::new(6.0, 2.0), galley, theme::ink_2());
        x = place.right() + 4.0;
    }
}

pub fn check_box(painter: &egui::Painter, rect: Rect, on: bool) {
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    if on {
        painter.rect_filled(rect, radius, theme::accent());
        widgets::check(painter, rect.center(), Color32::WHITE);
    } else {
        let line = Stroke::new(1.5, theme::ink_4());
        painter.rect_stroke(rect, radius, line, StrokeKind::Inside);
    }
}

/// The height of a flight in a narrow list
pub const SMALL: f32 = 54.0;

/// A flight of a narrow list: its track, its name and its date
pub fn small_row(row: &Row, on: bool, ui: &mut Ui) -> Response {
    let size = Vec2::new(ui.available_width(), SMALL);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    if on {
        painter.rect_filled(rect, radius, theme::accent().gamma_multiply(0.16));
    } else if response.hovered() {
        painter.rect_filled(rect, radius, theme::wash_hover());
    }
    let inside = rect
        .with_min_x(rect.left() + 6.0)
        .with_max_x(rect.right() - 10.0);
    in_short(row, on, inside, response, ui)
}

/// What a line without columns tells of a flight
fn in_short(row: &Row, on: bool, rect: Rect, response: Response, ui: &Ui) -> Response {
    let title = row.title();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &title));
    let painter = ui.painter();
    let y = rect.center().y;
    let small = Rect::from_center_size(Pos2::new(rect.left() + 22.0, y), Vec2::splat(44.0));
    picture(painter, small, row);
    let left = small.right() + 12.0;
    let (at, font) = (Pos2::new(left, y - 8.5), theme::medium(NAME));
    text(painter, at, rect.right() - left, &title, font, theme::ink());
    when(painter, row, y, left, rect.right());
    explained(response, small, row).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Under the name of a flight without columns: its date, and its time at the end of the line
fn when(painter: &egui::Painter, row: &Row, y: f32, left: f32, right: f32) {
    let flight = &row.flight;
    let (under, time) = match flight.state {
        FlightState::Ready => {
            let date = row.start().map(|start| day(&start, true));
            (date.unwrap_or_else(|| "No date".into()), air_time(flight))
        }
        FlightState::Waiting if key::OWN => ("Needs a DJI key".to_owned(), String::new()),
        FlightState::Waiting => ("Without its keys".to_owned(), String::new()),
        FlightState::Failed => ("Can't be read".to_owned(), String::new()),
    };
    let (end, ink) = (Pos2::new(right, y + 9.5), theme::ink_3());
    let time = painter.text(end, Align2::RIGHT_CENTER, time, theme::mono(11.5), ink);
    let (at, room) = (Pos2::new(left, y + 9.5), time.left() - 8.0 - left);
    text(painter, at, room, &under, theme::body(12.0), ink);
}
