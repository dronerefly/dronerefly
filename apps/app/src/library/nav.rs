//! At the left of the flights: all of them, the trash, and those of a time, a tag, an aircraft or a
//! battery

use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    theme, widgets,
};
use dronerefly_library::EquipmentKind;
use egui::{
    Align, Align2, CornerRadius, Frame, Layout, Margin, Rect, Response, RichText, Sense, Stroke,
    Ui, Vec2,
};
use jiff::ZonedDateTime;

use super::list::check_box;
use super::screen::{equipment, serial_end, Look};
use super::shelf::{Period, Shelf};
use super::{thousands, Action};

pub fn ui(shelf: &mut Shelf, look: Look, ui: &mut Ui, actions: &mut Vec<Action>) {
    egui::ScrollArea::vertical()
        .id_salt("library filters")
        .auto_shrink(false)
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::same(8))
                .show(ui, |ui| lists(shelf, look, ui, actions));
        });
}

fn lists(shelf: &mut Shelf, look: Look, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let all = !shelf.query.trash;
    let flights = shelf.facts.info.as_ref().and_then(|info| info.count);
    if row(ui, Icon::List, "All flights", flights, all).clicked() {
        shelf.query.trash = false;
        shelf.clear_filters();
    }
    if shelf.has().trash {
        let trash = Some(shelf.facts.trash);
        if row(ui, Icon::Trash, "Trash", trash, shelf.query.trash).clicked() {
            shelf.clear_filters();
            shelf.query.trash = true;
            // Whole: it can be emptied at once
            shelf.wanted = 1_000_000;
        }
    }

    let (aircraft, battery) = (EquipmentKind::Aircraft, EquipmentKind::Battery);
    filters(shelf, ui);
    dates(shelf, ui);
    if shelf.has().tags {
        tags(shelf, ui);
    }
    if shelf.has().people {
        people(shelf, ui);
    }
    gear(shelf, look, aircraft, ui, actions);
    gear(shelf, look, battery, ui, actions);
}

/// What sets the boxes to tick apart from the places over them
fn filters(shelf: &mut Shelf, ui: &mut Ui) {
    ui.add_space(12.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    let line = Stroke::new(1.0, theme::line());
    ui.painter().hline(rect.x_range(), rect.center().y, line);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.set_min_height(24.0);
        ui.add_space(8.0);
        widgets::section_label(ui, "Filters");
        if !shelf.is_ticked() {
            return;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(8.0);
            let text = RichText::new("Clear").font(theme::medium(12.0));
            let label = egui::Label::new(text.color(theme::accent())).selectable(false);
            let clear = ui.add(label.sense(Sense::click()));
            clear.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Clear"));
            let clear = clear.on_hover_cursor(egui::CursorIcon::PointingHand);
            if clear.clicked() {
                shelf.untick();
            }
        });
    });
}

fn dates(shelf: &mut Shelf, ui: &mut Ui) {
    heading(ui, "Date");
    let mut choices = Period::choices(&ZonedDateTime::now());
    // A month or an old year, from the overview
    if !choices.contains(&shelf.period) {
        choices.push(shelf.period);
    }
    let labels: Vec<String> = choices.iter().map(|period| period.label()).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let on = choices.iter().position(|period| *period == shelf.period);
    if let Some(chosen) = widgets::dropdown(ui, "library dates", &labels, on.unwrap_or(0)) {
        shelf.period = choices[chosen];
        shelf.query.trash = false;
        shelf.filter();
    }
}

fn tags(shelf: &mut Shelf, ui: &mut Ui) {
    heading(ui, "Tags");
    if shelf.facts.tags.is_empty() {
        Frame::new()
            .inner_margin(Margin::symmetric(8, 2))
            .show(ui, |ui| {
                let text = RichText::new("No tags yet").font(theme::body(12.5));
                ui.label(text.color(theme::ink_4()));
            });
        return;
    }
    let mut clicked = None;
    for tag in &shelf.facts.tags {
        let on = shelf.query.tags.contains(&tag.tag);
        if line(ui, Mark::Box, &tag.tag, false, Some(tag.flights), on).clicked() {
            clicked = Some(tag.tag.clone());
        }
    }
    if let Some(tag) = clicked {
        flip(&mut shelf.query.tags, tag);
        shelf.query.trash = false;
        shelf.filter();
    }
}

/// Those who added flights, when there are several
fn people(shelf: &mut Shelf, ui: &mut Ui) {
    if shelf.facts.people.len() < 2 && shelf.query.people.is_empty() {
        return;
    }
    heading(ui, "Added by");
    let mut clicked = None;
    for one in &shelf.facts.people {
        let on = shelf.query.people.contains(&one.name);
        if line(ui, Mark::Box, &one.name, false, Some(one.flights), on).clicked() {
            clicked = Some(one.name.clone());
        }
    }
    if let Some(name) = clicked {
        flip(&mut shelf.query.people, name);
        shelf.query.trash = false;
        shelf.filter();
    }
}

/// The aircraft or the batteries that have flights
fn gear(
    shelf: &mut Shelf,
    look: Look,
    kind: EquipmentKind,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let all = shelf.facts.equipment.iter();
    let mut all: Vec<(String, String, u64)> = all
        .filter(|e| e.kind == kind && e.flights > 0)
        .map(|e| {
            let name = equipment(shelf, look, kind, &e.serial);
            (name, e.serial.clone(), e.flights)
        })
        .collect();
    all.sort_by_key(|(name, ..)| name.to_lowercase());
    if all.is_empty() {
        return;
    }
    heading(
        ui,
        match kind {
            EquipmentKind::Aircraft => "Aircraft",
            EquipmentKind::Battery => "Batteries",
        },
    );
    let can_name = shelf.can().edit;
    for (name, serial, flights) in all {
        let chosen = match kind {
            EquipmentKind::Aircraft => &mut shelf.query.aircraft,
            EquipmentKind::Battery => &mut shelf.query.batteries,
        };
        let on = chosen.contains(&serial);
        let is_serial = name == serial;
        let mut shown = line(ui, Mark::Box, &name, is_serial, Some(flights), on);
        if !look.hide_serials {
            shown = shown.on_hover_text(&serial);
        }
        let clicked = shown.clicked();
        if clicked {
            flip(chosen, serial.clone());
        }
        if can_name {
            naming(ui, shelf, &shown, kind, &name, &serial, actions);
        }
        if clicked {
            shelf.query.trash = false;
            shelf.filter();
        }
    }
}

/// A right click names an aircraft or a battery
fn naming(
    ui: &Ui,
    shelf: &Shelf,
    row: &Response,
    kind: EquipmentKind,
    name: &str,
    serial: &str,
    actions: &mut Vec<Action>,
) {
    let id = ui.make_persistent_id(("equipment name", kind_word(kind), serial));
    let all = &shelf.facts.equipment;
    let mut own = all.iter().filter(|e| e.kind == kind && e.serial == serial);
    let own = own.find_map(|e| e.name.clone()).unwrap_or_default();
    egui::Popup::context_menu(row)
        .frame(widgets::popup_frame())
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(220.0);
            widgets::menu_heading(ui, &format!("Name of this {}", kind_word(kind)));
            let kept = ui.data(|d| d.get_temp::<String>(id));
            let first = kept.is_none();
            let mut typed = kept.unwrap_or(own);
            let input = ui.add(
                egui::TextEdit::singleline(&mut typed)
                    .align(egui::Align2::LEFT_CENTER)
                    .hint_text(name)
                    .font(theme::body(13.0))
                    .margin(Margin::symmetric(8, 6))
                    .desired_width(f32::INFINITY),
            );
            if first {
                input.request_focus();
            }
            let entered = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if entered {
                actions.push(Action::Name(kind, serial.to_owned(), typed));
                ui.data_mut(|d| d.remove::<String>(id));
                ui.close();
            } else {
                ui.data_mut(|d| d.insert_temp(id, typed));
            }
        });
    if !egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(row)) {
        ui.data_mut(|d| d.remove::<String>(id));
    }
}

fn kind_word(kind: EquipmentKind) -> &'static str {
    match kind {
        EquipmentKind::Aircraft => "aircraft",
        EquipmentKind::Battery => "battery",
    }
}

fn flip(all: &mut Vec<String>, one: String) {
    match all.iter().position(|there| *there == one) {
        Some(at) => {
            all.remove(at);
        }
        None => all.push(one),
    }
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        let text = RichText::new(text).font(theme::medium(12.0));
        ui.label(text.color(theme::ink_3()));
    });
    ui.add_space(4.0);
}

fn row(ui: &mut Ui, icon: Icon, label: &str, count: Option<u64>, on: bool) -> Response {
    line(ui, Mark::Icon(icon), label, false, count, on)
}

/// What is before a label
#[derive(Clone, Copy)]
enum Mark {
    /// Of a place to go to
    Icon(Icon),
    /// To tick, of a filter
    Box,
}

/// `is_serial` when the label is one, cut at its start
fn line(
    ui: &mut Ui,
    mark: Mark,
    label: &str,
    is_serial: bool,
    count: Option<u64>,
    on: bool,
) -> Response {
    let size = Vec2::new(ui.available_width(), 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let role = match mark {
        Mark::Icon(_) => egui::Role::Button,
        Mark::Box => egui::Role::CheckBox,
    };
    response.widget_info(|| egui::WidgetInfo::selected(role, true, on, label));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    if on && matches!(mark, Mark::Icon(_)) {
        painter.rect_filled(rect, radius, theme::wash_selected());
    } else if response.hovered() {
        painter.rect_filled(rect, radius, theme::wash_hover());
    }
    let ink = match on || response.hovered() {
        true => theme::ink(),
        false => theme::ink_2(),
    };
    let place =
        Rect::from_center_size(rect.left_center() + Vec2::new(15.0, 0.0), Vec2::splat(14.0));
    match mark {
        Mark::Icon(icon) => icons::paint(painter, place, icon, ink),
        Mark::Box => check_box(painter, place, on),
    }
    let end = rect.right() - 8.0;
    let mut room = end;
    if let Some(count) = count {
        let text = thousands(count);
        let at = egui::pos2(end, rect.center().y);
        let font = theme::mono(12.0);
        let drawn = painter.text(at, Align2::RIGHT_CENTER, text, font, theme::ink_3());
        room = drawn.left() - 6.0;
    }
    let left = place.right() + 9.0;
    let font = theme::body(13.0);
    let label = match is_serial {
        true => serial_end(painter, label, room - left, &font),
        false => label.to_owned(),
    };
    text(
        painter,
        egui::pos2(left, rect.center().y),
        room - left,
        &label,
        font,
        ink,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A line of text cut at a width, from the middle of its left edge: how wide it is
pub fn text(
    painter: &egui::Painter,
    at: egui::Pos2,
    width: f32,
    text: &str,
    font: egui::FontId,
    ink: egui::Color32,
) -> f32 {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    let galley = painter.layout_job(job);
    let size = galley.size();
    painter.galley(at - Vec2::new(0.0, size.y / 2.0), galley, ink);
    size.x
}
