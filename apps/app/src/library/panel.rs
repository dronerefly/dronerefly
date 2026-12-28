//! At the right of the flights: the one chosen, or what can be changed of several at once

use std::collections::BTreeMap;

use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    theme,
    widgets::{self, Kind},
};
use dronerefly_library::{Edit, EquipmentKind, FlightState};
use egui::{
    Align2, Color32, CornerRadius, Frame, Key, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2,
};

use super::calendar::Pick;
use super::list::delete_label;
use super::screen::{air_time, color, equipment, serial_end, track, Look, NONE};
use super::shelf::{Dating, Naming, Shelf};
use super::{count, export, Action};
use crate::platform::key;

/// The colors a flight can take
const COLORS: [&str; 6] = [
    "#2f8cff", "#4cc78a", "#f0b43c", "#f28a3c", "#f25f5c", "#b07cf2",
];

pub fn ui(shelf: &mut Shelf, look: Look, ui: &mut Ui, actions: &mut Vec<Action>) {
    // Another flight was chosen while a date was typed: it is kept, if it is one
    let chosen = shelf.one().map(|row| row.flight.id.clone());
    if let Some(dating) = shelf
        .dating
        .take_if(|dating| Some(&dating.id) != chosen.as_ref())
    {
        let edit = dating.change().ok().flatten();
        actions.extend(edit.map(|edit| Action::Edit(vec![dating.id], edit)));
    }
    if shelf.chosen.is_empty() {
        let detail = "Click a flight to see it, twice to open it.";
        return widgets::placeholder(ui, Icon::Flight, "No flight chosen", detail);
    }
    egui::ScrollArea::vertical()
        .id_salt("library flight")
        .auto_shrink(false)
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(16, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 0.0;
                    match shelf.chosen.len() {
                        1 => one(shelf, look, ui, actions),
                        _ => several(shelf, ui, actions),
                    }
                    if shelf.can_delete() && !shelf.query.trash {
                        delete(shelf, ui, actions);
                    }
                });
        });
}

/// The last of the panel, as wide as it: in red where something would be lost
fn delete(shelf: &Shelf, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.add_space(22.0);
    let kind = match shelf.has().trash || shelf.handle.in_memory.is_some() {
        true => Kind::Secondary,
        false => Kind::Danger,
    };
    if widgets::wide_button(ui, kind, Some(Icon::Trash), delete_label(shelf)).clicked() {
        actions.push(Action::Delete(shelf.chosen_ids()));
    }
}

fn label(ui: &mut Ui, text: &str) {
    ui.add_space(16.0);
    let text = RichText::new(text).font(theme::medium(12.0));
    ui.label(text.color(theme::ink_3()));
    ui.add_space(7.0);
}

fn one(shelf: &mut Shelf, look: Look, ui: &mut Ui, actions: &mut Vec<Action>) {
    let Some(row) = shelf.one() else {
        return;
    };
    let flight = row.flight.clone();
    let title = row.title();
    let start = row.start();
    let zone = row.zone();
    let has = shelf.has();
    let edit = shelf.can_edit() && !shelf.query.trash;
    let ready = flight.state == FlightState::Ready;

    if edit && has.names {
        // Without a name, the title is that of the log: it looks as a name does, until one is typed
        let font = theme::semibold(17.0);
        let input = ui.scope(|ui| {
            let id = ui.make_persistent_id("flight name");
            if !ui.memory(|m| m.has_focus(id)) {
                ui.visuals_mut().weak_text_color = Some(theme::ink());
            }
            let field = egui::TextEdit::singleline(&mut shelf.draft.name)
                .id(id)
                .align(Align2::LEFT_CENTER)
                .hint_text(RichText::new(&title).font(font.clone()))
                .font(font)
                .text_color(theme::ink())
                .frame(Frame::NONE.inner_margin(Margin::symmetric(4, 4)))
                .desired_width(f32::INFINITY);
            ui.add(field)
        });
        let input = input.inner.on_hover_text("Name this flight");
        outline(ui, &input);
        keep(shelf, &input, actions);
    } else {
        let title = RichText::new(&title).font(theme::semibold(17.0));
        ui.add(egui::Label::new(title.color(theme::ink())).wrap());
    }
    ui.add_space(3.0);
    let start = start.map(|start| start.strftime(DATE).to_string());
    let inset = if edit && has.names { 4.0 } else { 0.0 };
    // One that waits for its key will tell it
    let missing = start.is_none() && flight.state != FlightState::Waiting;
    let can_date = edit && has.dates && (missing || flight.own_start);
    date(
        shelf, &flight.id, start, &zone, can_date, inset, ui, actions,
    );
    ui.add_space(12.0);
    if let Some(row) = shelf.one().filter(|row| !row.track.is_empty()) {
        let width = ui.available_width();
        let side = width.min(236.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, side), Sense::hover());
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        ui.painter().rect_filled(rect, radius, theme::chrome());
        let square = Rect::from_center_size(rect.center(), Vec2::splat(side));
        track(ui.painter(), square, row, 1.8);
        ui.add_space(12.0);
    }
    buttons(shelf, &flight.id, ui, actions);

    if !ready {
        why_not(ui, &flight, actions);
    } else {
        ui.add_space(14.0);
        values(
            ui,
            [
                ("Air time", air_time(&flight)),
                ("Distance", look.distance(flight.distance)),
                ("Max height", look.height(flight.max_height)),
                ("Max speed", look.speed(flight.max_speed)),
            ],
        );
    }

    ui.add_space(12.0);
    if flight.aircraft.model.is_some() || flight.aircraft.serial.is_some() {
        let name = look.aircraft(shelf, &flight);
        let model = flight.aircraft.model.clone();
        let detail = model.filter(|model| *model != name && !name.starts_with(model));
        let serial = flight.aircraft.serial.as_deref();
        let kind = EquipmentKind::Aircraft;
        named(
            shelf, look, "Aircraft", kind, serial, &name, detail, ui, actions,
        );
    }
    for battery in &flight.batteries {
        let serial = battery.serial.as_deref();
        let kind = EquipmentKind::Battery;
        let name = serial.map(|serial| equipment(shelf, look, kind, serial));
        let name = name.filter(|name| name != NONE);
        let cycles = battery.cycles.map(|cycles| count(cycles as usize, "cycle"));
        let Some(name) = name.or(cycles.is_some().then(|| NONE.into())) else {
            continue;
        };
        named(
            shelf, look, "Battery", kind, serial, &name, cycles, ui, actions,
        );
    }
    if let Some(bytes) = flight.files.first().and_then(|file| file.size) {
        fact(ui, "Log size", &size(bytes), None);
    }
    if let Some(by) = &flight.added_by {
        fact(ui, "Added by", by, None);
    }

    if has.tags && (edit || !flight.tags.is_empty()) {
        label(ui, "Tags");
        let ids = [flight.id.clone()];
        let all = flight.tags.iter().map(|tag| (tag.clone(), 1)).collect();
        tags(shelf, &ids, all, edit, ui, actions);
    }
    if has.notes && (edit || flight.notes.is_some()) {
        label(ui, "Notes");
        if edit {
            let input = ui.add(
                egui::TextEdit::multiline(&mut shelf.draft.notes)
                    .id_salt("flight notes")
                    .hint_text("What is worth remembering")
                    .font(theme::body(13.0))
                    .margin(Margin::symmetric(10, 8))
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            keep(shelf, &input, actions);
        } else {
            let notes = flight.notes.as_deref().unwrap_or_default();
            let notes = RichText::new(notes).font(theme::body(13.0));
            ui.add(egui::Label::new(notes.color(theme::ink_2())).wrap());
        }
    }
    let can = shelf.can();
    if can.edit_own && !can.edit && !flight.own && !shelf.query.trash {
        ui.add_space(16.0);
        let who = flight.added_by.as_deref().unwrap_or("someone else");
        let said = format!("Added by {who}. You can change the flights you added yourself.");
        let said = RichText::new(said).font(theme::body(12.5));
        ui.add(egui::Label::new(said.color(theme::ink_3())).wrap());
    }
    if has.colors && edit {
        label(ui, "Color");
        let now = flight.color.clone().unwrap_or_default();
        colors(ui, Some(&now), std::slice::from_ref(&flight.id), actions);
    }
}

const DATE: &str = "%Y-%m-%d %H:%M";

/// When the flight was, which can be written when its log doesn't tell it
#[expect(clippy::too_many_arguments, reason = "a line of the panel")]
fn date(
    shelf: &mut Shelf,
    id: &str,
    start: Option<String>,
    zone: &str,
    can: bool,
    inset: f32,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    if let Some(dating) = shelf.dating.as_mut().filter(|_| can) {
        let input = ui.add(
            egui::TextEdit::singleline(&mut dating.text)
                .align(Align2::LEFT_CENTER)
                .hint_text("2024-04-13 16:03")
                .font(theme::mono(12.0))
                .margin(Margin::symmetric(8, 5))
                .desired_width(f32::INFINITY),
        );
        if input.changed() {
            dating.wrong = false;
            dating.calendar.month = None;
        }
        if dating.wrong {
            let line = Stroke::new(1.0, theme::error());
            let radius = CornerRadius::same(theme::CONTROL_RADIUS);
            let outside = egui::StrokeKind::Outside;
            ui.painter().rect_stroke(input.rect, radius, line, outside);
            ui.add_space(5.0);
            let text = "A past date, as 2024-04-13 16:03 or 2024-04-13";
            let text = RichText::new(text).font(theme::body(12.0));
            ui.add(egui::Label::new(text.color(theme::error())).wrap());
        }
        // A click in the calendar doesn't leave the field
        let place = dating.calendar.place;
        let in_calendar = ui.input(|i| {
            let pointer = &i.pointer;
            let at = pointer.interact_pos().zip(place);
            (pointer.any_pressed() || pointer.any_released())
                && at.is_some_and(|(at, place)| place.contains(at))
        });
        if std::mem::take(&mut dating.focus) || (input.lost_focus() && in_calendar) {
            input.request_focus();
        } else if input.lost_focus() {
            let escaped = ui.input(|i| i.key_pressed(Key::Escape));
            match dating.change() {
                Err(()) if !escaped => dating.wrong = true,
                change => {
                    let edit = change.ok().flatten().filter(|_| !escaped);
                    actions.extend(edit.map(|edit| Action::Edit(vec![id.to_owned()], edit)));
                    shelf.dating = None;
                }
            }
        }
        let Some(dating) = shelf.dating.as_mut().filter(|_| input.has_focus()) else {
            return;
        };
        let at = egui::pos2(input.rect.left(), ui.cursor().top() + 4.0);
        let (day, time) = (dating.day(), dating.time());
        let id = input.id.with("calendar");
        let pick = dating.calendar.show(ui, id, at, day, time);
        if pick == Some(Pick::Done) {
            // Kept at the next frame, as when the field is left
            input.surrender_focus();
            ui.ctx().request_repaint();
        } else if let Some(pick) = pick {
            dating.set(pick);
            // To go on typing after it
            let mut state = egui::TextEdit::load_state(ui.ctx(), input.id).unwrap_or_default();
            let end = egui::text::CCursor::new(dating.text.chars().count());
            let range = egui::text::CCursorRange::one(end);
            state.cursor.set_char_range(Some(range));
            state.store(ui.ctx(), input.id);
        }
        return;
    }
    let (text, font, ink) = match &start {
        Some(start) => (format!("{start} {zone}"), theme::mono(12.0), theme::ink_3()),
        None if can => ("Set the date".into(), theme::body(12.5), theme::accent()),
        None => return,
    };
    ui.spacing_mut().interact_size.y = 16.0;
    ui.horizontal(|ui| {
        ui.add_space(inset);
        let label = egui::Label::new(RichText::new(text).font(font).color(ink));
        if !can {
            ui.add(label);
            return;
        }
        let response = ui.add(label.selectable(false).sense(Sense::click()));
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Set the date"));
        let clicked = response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Its log doesn't tell when it was")
            .clicked();
        if clicked {
            let start = start.unwrap_or_default();
            shelf.dating = Some(Dating::new(id, start));
        }
    });
}

/// The field being typed in is outlined: it looks as text otherwise
fn outline(ui: &Ui, input: &egui::Response) {
    let color = match (input.has_focus(), input.hovered()) {
        (true, _) => theme::accent(),
        (_, true) => theme::line(),
        _ => return,
    };
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    let line = Stroke::new(1.0, color);
    ui.painter()
        .rect_stroke(input.rect, radius, line, egui::StrokeKind::Outside);
}

/// Keeps what was typed once its field is left
fn keep(shelf: &mut Shelf, input: &egui::Response, actions: &mut Vec<Action>) {
    if input.lost_focus() {
        if let Some(edit) = shelf.draft.take() {
            actions.push(Action::Edit(vec![shelf.draft.id.clone()], edit));
        }
    }
}

/// What is done with a flight: opened, deleted, or put back
fn buttons(shelf: &mut Shelf, id: &str, ui: &mut Ui, actions: &mut Vec<Action>) {
    if !shelf.query.trash {
        let open = widgets::wide_button(ui, Kind::Primary, None, "Open the flight");
        if open.clicked() {
            actions.push(Action::Open(id.to_owned()));
        }
        ui.add_space(8.0);
        let row = shelf.row(id).map(|row| &row.flight);
        if let Some(what) = export::button(row.into_iter(), ui) {
            actions.push(Action::Export(vec![id.to_owned()], what));
        }
        return;
    }
    let ids = || vec![id.to_owned()];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if shelf.can_delete() && widgets::button(ui, Kind::Primary, None, "Put back").clicked() {
            actions.push(Action::Restore(ids()));
        }
        let purge = shelf.can().purge;
        if purge && widgets::button(ui, Kind::Secondary, None, "Delete for good…").clicked() {
            actions.push(Action::Purge(ids()));
        }
    });
}

/// Why a flight couldn't be read, and what to do
fn why_not(ui: &mut Ui, flight: &dronerefly_library::FlightRow, actions: &mut Vec<Action>) {
    ui.add_space(14.0);
    let text = match flight.state {
        FlightState::Waiting if !key::OWN => {
            "This log is encrypted, and its keys couldn't be fetched from DJI. Import it again to \
             try once more."
        }
        FlightState::Waiting => {
            "This log is encrypted. It is kept, and will be read once there is a DJI key that \
             opens it."
        }
        _ if cfg!(target_arch = "wasm32") => "This log can't be read.",
        _ => "This log can't be read. It is kept, for a later version of the app.",
    };
    let line = |text: &str, ink: Color32| RichText::new(text).font(theme::body(13.0)).color(ink);
    ui.add(egui::Label::new(line(text, theme::ink_2())).wrap());
    if let Some(error) = &flight.error {
        ui.add_space(8.0);
        ui.add(egui::Label::new(line(error, theme::ink_3())).wrap());
    }
    if key::OWN && flight.state == FlightState::Waiting {
        ui.add_space(12.0);
        if widgets::button(ui, Kind::Secondary, Some(Icon::Key), "Set the DJI key").clicked() {
            actions.push(Action::SetKey);
        }
    }
}

/// Four values in a frame, two by two
fn values(ui: &mut Ui, values: [(&str, String); 4]) {
    let size = Vec2::new(ui.available_width(), 100.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    let line = Stroke::new(1.0, theme::line());
    let radius = CornerRadius::same(4);
    painter.rect_stroke(rect, radius, line, egui::StrokeKind::Inside);
    painter.vline(rect.center().x, rect.y_range(), line);
    painter.hline(rect.x_range(), rect.center().y, line);
    for (index, (label, value)) in values.into_iter().enumerate() {
        let cell = rect.size() / 2.0;
        let at = Vec2::new((index % 2) as f32 * cell.x, (index / 2) as f32 * cell.y);
        let center = Rect::from_min_size(rect.min + at, cell).center();
        let caps = label.to_uppercase();
        let above = center - Vec2::new(0.0, 9.0);
        let small = theme::mono(10.5);
        painter.text(above, Align2::CENTER_CENTER, caps, small, theme::ink_3());
        let below = center + Vec2::new(0.0, 9.0);
        painter.text(
            below,
            Align2::CENTER_CENTER,
            value,
            theme::mono(15.0),
            theme::ink(),
        );
    }
}

/// A line of the panel: what it is at the left, its value at the right
fn fact(ui: &mut Ui, name: &str, value: &str, detail: Option<&str>) -> Rect {
    fact_of(ui, name, value, false, detail)
}

/// `is_serial` when the value is one, cut at its start
fn fact_of(ui: &mut Ui, name: &str, value: &str, is_serial: bool, detail: Option<&str>) -> Rect {
    const NAME: f32 = 70.0;
    let size = Vec2::new(ui.available_width(), 25.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    let font = theme::body(13.0);
    painter.text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        name,
        font,
        theme::ink_3(),
    );
    let mut right = rect.right();
    if let Some(detail) = detail {
        let font = theme::body(12.0);
        let at = rect.right_center();
        let drawn = painter.text(at, Align2::RIGHT_CENTER, detail, font, theme::ink_3());
        right = drawn.left() - 7.0;
    }
    let room = right - rect.left() - NAME;
    let font = theme::body(13.0);
    let value = match is_serial {
        true => serial_end(painter, value, room, &font),
        false => value.to_owned(),
    };
    let mut job = egui::text::LayoutJob::simple_singleline(value, font, theme::ink());
    job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(0.0));
    let galley = painter.layout_job(job);
    let at = egui::pos2(
        right - galley.size().x,
        rect.center().y - galley.size().y / 2.0,
    );
    let place = Rect::from_min_size(at, galley.size());
    painter.galley(at, galley, theme::ink());
    place
}

/// An aircraft or a battery, whose name can be changed by a click on it
#[expect(
    clippy::too_many_arguments,
    reason = "a line of the panel, of two kinds"
)]
fn named(
    shelf: &mut Shelf,
    look: Look,
    what: &str,
    kind: EquipmentKind,
    serial: Option<&str>,
    name: &str,
    detail: Option<String>,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let typing = |naming: &&mut Naming| naming.kind == kind && Some(&*naming.serial) == serial;
    if let Some(naming) = shelf.naming.as_mut().filter(typing) {
        let input = ui.add(
            egui::TextEdit::singleline(&mut naming.name)
                .align(egui::Align2::LEFT_CENTER)
                .hint_text(format!("{what} name"))
                .font(theme::body(13.0))
                .margin(Margin::symmetric(8, 5))
                .desired_width(f32::INFINITY),
        );
        if std::mem::take(&mut naming.focus) {
            input.request_focus();
        } else if input.lost_focus() {
            let escaped = ui.input(|i| i.key_pressed(Key::Escape));
            if let Some(naming) = shelf.naming.take().filter(|_| !escaped) {
                actions.push(Action::Name(kind, naming.serial, naming.name));
            }
        }
        return;
    }
    let place = fact_of(ui, what, name, Some(name) == serial, detail.as_deref());
    let Some(serial) = serial else {
        return;
    };
    let id = ui.scope_id().with(("name", what, serial));
    if !(shelf.has().equipment && shelf.can().edit && !shelf.query.trash) {
        if !look.hide_serials {
            let response = ui.interact(place.expand(4.0), id, Sense::hover());
            response.on_hover_text(serial);
        }
        return;
    }
    let response = ui.interact(place.expand(4.0), id, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Name this {what}"))
    });
    if response.hovered() {
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        ui.painter()
            .rect_filled(place.expand(4.0), radius, theme::wash_hover());
    }
    let tip = "Click to name it, for all its flights";
    let tip = match look.hide_serials {
        true => tip.to_owned(),
        false => format!("{serial}\n{tip}"),
    };
    let clicked = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked();
    if clicked {
        let mut all = shelf.facts.equipment.iter();
        let one = all.find(|e| e.kind == kind && e.serial == serial);
        shelf.naming = Some(Naming {
            kind,
            serial: serial.to_owned(),
            name: one.and_then(|e| e.name.clone()).unwrap_or_default(),
            focus: true,
        });
    }
}

/// The tags of the flights chosen, with how many have each, and the field that adds one
fn tags(
    shelf: &mut Shelf,
    ids: &[String],
    all: BTreeMap<String, usize>,
    edit: bool,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let change = |add: Vec<String>, remove: Vec<String>| {
        let mut change = Edit::default();
        (change.tags.add, change.tags.remove) = (add, remove);
        Action::Edit(ids.to_vec(), change)
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(6.0);
        for (tag, flights) in &all {
            let part = (*flights < ids.len()).then(|| format!("{flights} of {}", ids.len()));
            match chip(ui, tag, part.as_deref(), edit) {
                Some(Chip::Add) => actions.push(change(vec![tag.clone()], vec![])),
                Some(Chip::Remove) => actions.push(change(vec![], vec![tag.clone()])),
                None => {}
            }
        }
        if edit && shelf.tag.is_none() && add_button(ui, ids.len() > 1) {
            shelf.tag = Some(String::new());
            ui.data_mut(|d| d.insert_temp(egui::Id::unique("tag focus"), true));
        }
    });
    let Some(typed) = &mut shelf.tag else {
        return;
    };
    ui.add_space(6.0);
    let input = ui.add(
        egui::TextEdit::singleline(typed)
            .align(egui::Align2::LEFT_CENTER)
            .id_salt("new tag")
            .hint_text("New tag")
            .font(theme::body(13.0))
            .margin(Margin::symmetric(8, 6))
            .desired_width(f32::INFINITY),
    );
    let focus = egui::Id::unique("tag focus");
    if ui.data_mut(|d| d.remove_temp::<bool>(focus)).is_some() {
        input.request_focus();
        return;
    }
    // Those of the library that go on from what is typed
    let start = typed.trim().to_lowercase();
    let there = shelf.facts.tags.iter().map(|tag| &tag.tag);
    let missing = |tag: &&String| all.get(*tag).is_none_or(|n| *n < ids.len());
    let found: Vec<String> = there
        .filter(missing)
        .filter(|tag| tag.to_lowercase().contains(&start))
        .take(5)
        .cloned()
        .collect();
    let mut chosen = None;
    for tag in found {
        if widgets::menu_row(ui, Some(Icon::Tag), &tag, None, false).clicked() {
            chosen = Some(tag);
        }
    }
    let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
    if input.lost_focus() && enter {
        chosen = Some(typed.trim().to_owned());
        // Another one may follow
        typed.clear();
        ui.data_mut(|d| d.insert_temp(focus, true));
    }
    match chosen {
        Some(tag) if !tag.is_empty() => {
            typed.clear();
            actions.push(change(vec![tag], vec![]));
        }
        // An empty one ends it
        Some(_) => shelf.tag = None,
        None if escape || input.clicked_elsewhere() => shelf.tag = None,
        None => {}
    }
}

pub enum Chip {
    Add,
    Remove,
}

/// A tag: with a part of the flights that have it, it can be given to the others
pub fn chip(ui: &mut Ui, tag: &str, part: Option<&str>, edit: bool) -> Option<Chip> {
    const PAD: f32 = 8.0;
    const ICON: f32 = 16.0;
    let layout = |text: &str, font, ink| ui.painter().layout_no_wrap(text.into(), font, ink);
    let mut job =
        egui::text::LayoutJob::simple_singleline(tag.into(), theme::body(12.5), theme::ink_2());
    job.wrap = egui::text::TextWrapping::truncate_at_width(180.0);
    let name = ui.painter().layout_job(job);
    let part = part.map(|part| layout(part, theme::mono(11.0), theme::ink_3()));
    let icons = match (edit, &part) {
        (false, _) => 0.0,
        (true, None) => 1.0,
        (true, Some(_)) => 2.0,
    };
    let more = part.as_ref().map_or(0.0, |part| part.size().x + 6.0);
    let width = PAD + name.size().x + more + icons * (ICON + 2.0) + if edit { 4.0 } else { PAD };
    let (rect, whole) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::hover());
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    ui.painter()
        .rect_filled(rect, radius, theme::wash_selected());
    let mut x = rect.left() + PAD;
    let y = rect.center().y;
    let is_part = part.is_some();
    for galley in [Some(name), part].into_iter().flatten() {
        let size = galley.size();
        ui.painter()
            .galley(egui::pos2(x, y - size.y / 2.0), galley, theme::ink_2());
        x += size.x + 6.0;
    }
    if !edit {
        return None;
    }
    let mut done = None;
    let button = |x: f32, icon: Icon, tip: String| {
        let place = Rect::from_center_size(egui::pos2(x, y), Vec2::splat(ICON));
        // Of this chip: a tag may be called as an aircraft is
        let id = whole.id.with(("tag", tag, &tip));
        let response = ui.interact(place, id, Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
        let ink = match response.hovered() {
            true => theme::ink(),
            false => theme::ink_3(),
        };
        icons::paint(ui.painter(), place.shrink(3.0), icon, ink);
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tip)
            .clicked()
    };
    let end = rect.right() - 4.0 - ICON / 2.0;
    if is_part && button(end - ICON - 2.0, Icon::Add, format!("Add {tag} to all")) {
        done = Some(Chip::Add);
    }
    if button(end, Icon::Close, format!("Remove {tag}")) {
        done = Some(Chip::Remove);
    }
    done
}

fn add_button(ui: &mut Ui, all: bool) -> bool {
    let label = if all { "Add to all" } else { "Add" };
    let font = theme::body(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.into(), font, theme::ink_2());
    let size = Vec2::new(galley.size().x + 32.0, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Add a tag"));
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    if response.hovered() {
        ui.painter().rect_filled(rect, radius, theme::wash_hover());
    }
    let line = Stroke::new(1.0, theme::line());
    ui.painter()
        .rect_stroke(rect, radius, line, egui::StrokeKind::Inside);
    let icon = Rect::from_center_size(rect.left_center() + Vec2::new(14.0, 0.0), Vec2::splat(11.0));
    icons::paint(ui.painter(), icon, Icon::Add, theme::ink_2());
    let at = egui::pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, theme::ink_2());
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// The colors, the one of the flight ringed, and none
fn colors(ui: &mut Ui, now: Option<&str>, ids: &[String], actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for choice in COLORS.into_iter().chain([""]) {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
            let name = if choice.is_empty() {
                "No color"
            } else {
                choice
            };
            let on = now == Some(choice);
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name)
            });
            let center = rect.center();
            match color(Some(choice)) {
                Some(color) => ui.painter().circle_filled(center, 8.0, color),
                None => {
                    let line = Stroke::new(1.5, theme::ink_4());
                    ui.painter().circle_stroke(center, 7.5, line)
                }
            };
            if on || response.hovered() {
                let ink = if on { theme::ink() } else { theme::ink_4() };
                let line = Stroke::new(1.5, ink);
                ui.painter().circle_stroke(center, 11.0, line);
            }
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() && !on {
                let mut edit = Edit::default();
                edit.set.color = Some(choice.to_owned());
                actions.push(Action::Edit(ids.to_vec(), edit));
            }
        }
    });
}

/// What several flights have, and what can be changed of all of them
fn several(shelf: &mut Shelf, ui: &mut Ui, actions: &mut Vec<Action>) {
    let ids = shelf.chosen_ids();
    let has = shelf.has();
    let trash = shelf.query.trash;
    let edit = shelf.can_edit() && !trash;

    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 104.0), Sense::hover());
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    ui.painter().rect_filled(rect, radius, theme::chrome());
    let shown: Vec<_> = (ids.iter().filter_map(|id| shelf.row(id)))
        .filter(|row| !row.track.is_empty())
        .take(((rect.width() / 92.0) as usize).clamp(1, 3))
        .collect();
    let left = rect.center().x - shown.len() as f32 * 46.0;
    for (index, row) in shown.into_iter().enumerate() {
        let center = egui::pos2(left + 46.0 + 92.0 * index as f32, rect.center().y);
        let square = Rect::from_center_size(center, Vec2::splat(88.0));
        track(ui.painter(), square, row, 1.4);
    }
    ui.add_space(12.0);
    let title = RichText::new(count(ids.len(), "flight")).font(theme::semibold(17.0));
    ui.label(title.color(theme::ink()));
    ui.add_space(14.0);
    if trash {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let back = shelf.can_delete();
            if back && widgets::button(ui, Kind::Primary, None, "Put back").clicked() {
                actions.push(Action::Restore(ids.clone()));
            }
            let purge = shelf.can().purge;
            if purge && widgets::button(ui, Kind::Secondary, None, "Delete for good…").clicked() {
                actions.push(Action::Purge(ids.clone()));
            }
        });
    }
    if !trash {
        let rows = ids.iter().filter_map(|id| shelf.row(id));
        if let Some(what) = export::button(rows.map(|row| &row.flight), ui) {
            actions.push(Action::Export(ids.clone(), what));
        }
    }
    if !edit {
        return;
    }
    if has.tags {
        label(ui, "Tags");
        let mut all = BTreeMap::new();
        for tag in ids
            .iter()
            .filter_map(|id| shelf.row(id))
            .flat_map(|row| &row.flight.tags)
        {
            *all.entry(tag.clone()).or_insert(0) += 1;
        }
        tags(shelf, &ids, all, true, ui, actions);
    }
    if has.names {
        label(ui, "Name");
        let input = ui.add(
            egui::TextEdit::singleline(&mut shelf.common_name)
                .align(egui::Align2::LEFT_CENTER)
                .id_salt("name of all")
                .hint_text("The same for all, then Enter")
                .font(theme::body(13.0))
                .margin(Margin::symmetric(10, 7))
                .desired_width(f32::INFINITY),
        );
        let name = shelf.common_name.trim().to_owned();
        if input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !name.is_empty() {
            let mut edit = Edit::default();
            edit.set.name = Some(name);
            actions.push(Action::Edit(ids.clone(), edit));
            shelf.common_name.clear();
        }
    }
    if has.colors {
        label(ui, "Color");
        colors(ui, None, &ids, actions);
    }
}

/// Bytes, for people
pub fn size(bytes: u64) -> String {
    let mut size = bytes as f64;
    let mut unit = "B";
    for next in ["kB", "MB", "GB", "TB"] {
        if size < 999.5 {
            break;
        }
        size /= 1000.0;
        unit = next;
    }
    let precision = usize::from(size < 10.0 && unit != "B");
    format!("{} {unit}", widgets::number(size, precision))
}
