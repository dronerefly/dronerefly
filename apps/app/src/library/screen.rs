//! The library on the screen: the filters at the left, the flights, and at the right the
//! one chosen; and beside the player, the flights alone.

use dronerefly_flight_views::internal::{
    icons::Icon,
    theme,
    widgets::{self, Kind},
};
use dronerefly_flight_views::Units;
use dronerefly_library::{EquipmentKind, FlightRow, LibraryError};
use dronerefly_model::Quantity;
use egui::{
    Align, CornerRadius, FontId, Frame, Layout, Rect, RichText, Stroke, Ui, UiBuilder, Vec2,
};
use jiff::ZonedDateTime;

use super::shelf::{Row, Shelf};
use super::{
    bar, cards, list, map, nav, overview, panel, Action, Atlas, Libraries, LibraryView, Part,
    State, Widths,
};

/// How values are written
#[derive(Clone, Copy)]
pub struct Look {
    pub units: Units,
    pub hide_serials: bool,
}

impl Look {
    pub fn distance(self, meters: Option<f64>) -> String {
        let Some(meters) = meters else {
            return NONE.into();
        };
        let (distance, unit) = self.units.distance(meters);
        match distance < 1.0 {
            true => self.height(Some(meters)),
            false => format!("{} {unit}", widgets::number(distance, 2)),
        }
    }

    pub fn height(self, meters: Option<f64>) -> String {
        self.value(Quantity::Length, meters, 0)
    }

    pub fn speed(self, speed: Option<f64>) -> String {
        self.value(Quantity::Speed, speed, 1)
    }

    fn value(self, quantity: Quantity, value: Option<f64>, precision: usize) -> String {
        value.map_or(NONE.into(), |value| {
            let value = self.units.convert(quantity, value);
            let unit = self.units.unit(quantity);
            format!("{} {unit}", widgets::number(value, precision))
        })
    }

    /// What the aircraft of a flight is called
    pub fn aircraft(self, shelf: &Shelf, flight: &FlightRow) -> String {
        self.equipment(
            shelf.aircraft_name(flight),
            flight.aircraft.model.as_deref(),
        )
    }

    /// A name that may end with a part of a serial, left out when serials are hidden
    pub fn equipment(self, name: Option<String>, model: Option<&str>) -> String {
        match (name, model) {
            (Some(name), Some(model)) if self.hide_serials && name.contains(" …") => {
                model.to_owned()
            }
            (Some(name), _) => name,
            (None, _) => NONE.into(),
        }
    }
}

/// What isn't known
pub const NONE: &str = "–";

/// Seconds in the air, or of the log when it doesn't tell
pub fn air_time(flight: &FlightRow) -> String {
    let Some(seconds) = flight.air_time.or(flight.duration) else {
        return NONE.into();
    };
    let seconds = seconds.round().max(0.0) as u64;
    match seconds / 3600 {
        0 => format!("{}:{:02}", seconds / 60, seconds % 60),
        hours => format!("{hours}:{:02}:{:02}", seconds / 60 % 60, seconds % 60),
    }
}

pub fn day(start: &ZonedDateTime, year: bool) -> String {
    let format = if year { "%b %-d, %Y" } else { "%b %-d" };
    start.strftime(format).to_string()
}

/// The library in the whole window. Gives what the user wants.
pub fn ui(libraries: &mut Libraries, look: Look, ui: &mut Ui) -> Vec<Action> {
    let mut actions = Vec::new();
    // At the left whatever the state is: another library is one click away
    let rect = ui.available_rect_before_wrap();
    let (left, _) = libraries.kept.widths.library(rect.width());
    let (side, rest) = rect.split_left_right_at_x(rect.left() + left);
    let line = Stroke::new(1.0, theme::line());
    ui.painter().vline(side.right(), rect.y_range(), line);
    let top = side.shrink(8.0);
    let top = top.with_max_y(top.top() + bar::SWITCH);
    let mut name = ui.new_child(UiBuilder::new().id_salt("library name").max_rect(top));
    actions.extend(bar::switch(libraries, &mut name));
    let mut rest = ui.new_child(UiBuilder::new().id_salt("library rest").max_rect(rest));
    match &mut libraries.state {
        State::Open(shelf) if shelf.facts.info.is_some() => match shelf.is_empty() {
            true => empty(&mut rest, shelf.can().add, &mut actions),
            false => {
                let kept = &mut libraries.kept;
                let shown = (shelf.view(kept.view), &mut libraries.atlas);
                whole(shelf, &mut kept.widths, shown, look, ui, &mut actions);
            }
        },
        State::Closed(error, backups) => {
            closed(&mut rest, error, backups, &libraries.kept, &mut actions);
        }
        _ => {}
    }
    actions
}

/// The filters, then the list or the map with the flight chosen, or the overview alone
fn whole(
    shelf: &mut Shelf,
    widths: &mut Widths,
    (view, atlas): (LibraryView, &mut Atlas),
    look: Look,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let rect = ui.available_rect_before_wrap();
    let (left, right) = widths.library(rect.width());
    let (side, rest) = rect.split_left_right_at_x(rect.left() + left);
    let overview = view == LibraryView::Overview;
    let right = if overview { 0.0 } else { right };
    let (middle, end) = rest.split_left_right_at_x(rest.right() - right);
    let line = Stroke::new(1.0, theme::line());
    if !overview {
        ui.painter().vline(end.left(), rect.y_range(), line);
    }
    let part = |ui: &mut Ui, rect: Rect, name: &str| {
        let builder = UiBuilder::new().id_salt(name).max_rect(rect);
        let mut ui = ui.new_child(builder.layout(Layout::top_down(Align::Min)));
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        ui
    };
    // Not under a dialog, nor the settings
    if ui.memory(|m| m.top_modal_layer().is_none()) {
        list::keys(shelf, view, ui, actions);
    }
    // Under the name of the library
    let mut filters = side.with_min_y(side.top() + 8.0 + bar::SWITCH);
    if shelf.can().add {
        // Always at the bottom, the filters scroll over it
        let place = filters.shrink(8.0);
        let place = place.with_min_y(place.bottom() - theme::CONTROL_HEIGHT);
        filters.max.y = place.top() - 8.0;
        ui.painter().hline(side.x_range(), filters.bottom(), line);
        bar::import(&mut part(ui, place, "import"), actions);
    }
    nav::ui(shelf, look, &mut part(ui, filters, "filters"), actions);
    match view {
        LibraryView::Overview => {
            overview::ui(shelf, look, &mut part(ui, middle, "overview"), actions);
        }
        LibraryView::Map => {
            // Between the lines at its sides
            let middle = middle.shrink2(Vec2::new(0.5, 0.0));
            map::ui(shelf, atlas, look, &mut part(ui, middle, "map"), actions);
            map::side(shelf, look, &mut part(ui, end, "flight"), actions);
        }
        LibraryView::List => {
            list::ui(shelf, look, &mut part(ui, middle, "flights"), actions);
            panel::ui(shelf, look, &mut part(ui, end, "flight"), actions);
        }
    }
    let caught = |x: f32| Rect::from_x_y_ranges(x - 3.0..=x + 3.0, rect.y_range());
    let mut moved = widths.edge(Part::Filters, caught(side.right()), |x| x - rect.left(), ui);
    if !overview {
        moved |= widths.edge(Part::Flight, caught(end.left()), |x| rect.right() - x, ui);
    }
    if moved {
        actions.push(Action::KeepWidths);
    }
}

/// The flights beside the player, those the library shows: a click opens one. What is found and
/// how is chosen in the library only, one click away.
pub fn sidebar(
    libraries: &mut Libraries,
    look: Look,
    open: Option<&str>,
    ui: &mut Ui,
) -> Vec<Action> {
    let mut actions = Vec::new();
    Frame::new()
        .fill(theme::bg())
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(theme::PANEL_RADIUS))
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            let rect = ui.available_rect_before_wrap();
            let mut top = ui.new_child(UiBuilder::new().id_salt("library name").max_rect(rect));
            let under = bar::back(libraries, look, &mut top, &mut actions);
            let rect = rect.with_min_y(under - 2.0).shrink(8.0);
            let mut rest = UiBuilder::new().id_salt("library rest").max_rect(rect);
            rest.layout = Some(Layout::top_down(Align::Min));
            let ui = &mut ui.new_child(rest);
            match &mut libraries.state {
                State::Open(shelf) => {
                    list::small(shelf, open, ui, &mut actions);
                }
                State::Closed(error, _) => {
                    widgets::placeholder(
                        ui,
                        Icon::Warning,
                        "The library isn't open",
                        &super::sentence(error),
                    );
                }
                State::Opening | State::Away => {}
            }
        });
    actions
}

/// Something said at the middle of the room, over buttons
fn message(ui: &mut Ui, tall: f32, content: impl FnOnce(&mut Ui)) {
    let room = ui.available_rect_before_wrap();
    let width = room.width().min(680.0);
    let size = Vec2::new(width, tall.min(room.height()));
    let rect = Rect::from_center_size(room.center(), size);
    let builder = UiBuilder::new()
        .max_rect(rect)
        .layout(Layout::top_down(Align::Center));
    content(&mut ui.new_child(builder));
}

fn title(ui: &mut Ui, text: &str) {
    let text = RichText::new(text).font(theme::semibold(22.0));
    ui.label(text.color(theme::ink()));
}

fn words(ui: &mut Ui, text: &str) {
    let text = RichText::new(text).font(theme::body(14.0));
    ui.label(text.color(theme::ink_2()));
}

/// Two buttons or more side by side, at the middle: which one was clicked
fn buttons(ui: &mut Ui, buttons: &[(Kind, Option<Icon>, &str)]) -> Option<usize> {
    let wide = |ui: &Ui, icon: Option<Icon>, label: &str| {
        let font = theme::medium(14.0);
        let galley = ui
            .painter()
            .layout_no_wrap(label.into(), font, theme::ink());
        galley.size().x + 24.0 + icon.map_or(0.0, |_| 22.0)
    };
    let width: f32 = buttons
        .iter()
        .map(|(_, icon, label)| wide(ui, *icon, label))
        .sum();
    let gaps = 10.0 * (buttons.len().max(1) - 1) as f32;
    let size = Vec2::new(width + gaps, theme::CONTROL_HEIGHT);
    let layout = Layout::left_to_right(Align::Center);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let mut clicked = None;
        for (index, (kind, icon, label)) in buttons.iter().enumerate() {
            if widgets::button(ui, *kind, *icon, label).clicked() {
                clicked = Some(index);
            }
        }
        clicked
    })
    .inner
}

/// A library without any flight yet
fn empty(ui: &mut Ui, can_add: bool, actions: &mut Vec<Action>) {
    message(ui, 300.0, |ui| {
        let (mark, _) = ui.allocate_exact_size(Vec2::splat(64.0), egui::Sense::hover());
        crate::logo::paint(ui.painter(), mark, theme::ink());
        ui.add_space(14.0);
        if !can_add {
            return title(ui, "This library has no flights yet");
        }
        title(ui, "Your flights, in one place");
        ui.add_space(4.0);
        words(ui, "Drop your flight logs here, or a whole folder of them.");
        words(ui, "They are copied into your library, on this computer.");
        ui.add_space(18.0);
        if buttons(ui, &[(Kind::Primary, Some(Icon::Open), "Choose logs")]).is_some() {
            actions.push(Action::PickLogs);
        }
        ui.add_space(18.0);
        let makers = crate::home::makers();
        let makers = RichText::new(makers).font(theme::body(12.5));
        ui.label(makers.color(theme::ink_3()));
    });
}

/// A library that didn't open: why, and what can be done
fn closed(
    ui: &mut Ui,
    error: &LibraryError,
    backups: &[jiff::civil::Date],
    kept: &super::Kept,
    actions: &mut Vec<Action>,
) {
    let place = kept.places.get(kept.current).cloned().unwrap_or_default();
    let folder = place.path.display().to_string();
    message(ui, 320.0, |ui| {
        let (mark, _) = ui.allocate_exact_size(Vec2::splat(44.0), egui::Sense::hover());
        dronerefly_flight_views::internal::icons::paint(
            ui.painter(),
            mark,
            Icon::Warning,
            theme::warning(),
        );
        ui.add_space(12.0);
        let show = (Kind::Secondary, None, crate::platform::files::SHOW_FOLDER);
        match error {
            LibraryError::Damaged(_) => {
                title(ui, &format!("“{}” can't be opened", place.name));
                ui.add_space(4.0);
                words(
                    ui,
                    "Its database is damaged. The logs are files of their own, beside it.",
                );
                ui.add_space(14.0);
                let text = match backups.first() {
                    Some(day) => format!(
                        "It can be made again from its backup of {}, and from the logs added \
                         since. Names, tags and notes written after that day may be lost.",
                        day.strftime("%B %-d, %Y")
                    ),
                    None => "It has no backup: it can be made again from the logs alone, \
                             without the names, tags nor notes."
                        .to_owned(),
                };
                words(ui, &text);
                ui.add_space(18.0);
                match buttons(ui, &[(Kind::Primary, None, "Repair the library"), show]) {
                    Some(0) => actions.push(Action::Repair),
                    Some(_) => actions.push(Action::ShowFolder(place.path)),
                    None => {}
                }
                ui.add_space(12.0);
                let kept = "The damaged database is kept beside: nothing is erased.";
                let kept = RichText::new(kept).font(theme::body(12.5));
                ui.label(kept.color(theme::ink_3()));
            }
            LibraryError::InUse(by) if by == super::computer() => {
                title(ui, &format!("“{}” is already open", place.name));
                ui.add_space(4.0);
                words(
                    ui,
                    "Another window of the app has it. Close that one first.",
                );
                ui.add_space(18.0);
                if buttons(ui, &[(Kind::Primary, None, "Try again")]).is_some() {
                    actions.push(Action::Retry);
                }
            }
            LibraryError::InUse(by) => {
                title(ui, &format!("“{}” is open on another computer", place.name));
                ui.add_space(4.0);
                words(
                    ui,
                    &format!(
                        "{by} has it open, or left it so. Changing it from two computers at once \
                         can damage it."
                    ),
                );
                ui.add_space(18.0);
                let choices = [
                    (Kind::Primary, None, "Try again"),
                    (Kind::Secondary, None, "Open anyway"),
                ];
                match buttons(ui, &choices) {
                    Some(0) => actions.push(Action::Retry),
                    Some(_) => actions.push(Action::TakeOver),
                    None => {}
                }
            }
            error => {
                title(ui, &format!("“{}” can't be opened", place.name));
                ui.add_space(4.0);
                let why = match error {
                    LibraryError::Unavailable(_) => {
                        "Its folder isn't there. If it is on another disk, connect it.".to_owned()
                    }
                    error => super::sentence(error),
                };
                words(ui, &why);
                words(ui, &folder);
                ui.add_space(18.0);
                if buttons(ui, &[(Kind::Primary, None, "Try again")]).is_some() {
                    actions.push(Action::Retry);
                }
            }
        }
    });
}

impl Libraries {
    /// What is in the top bar of the window over the library: its search, and how the flights are shown
    pub fn bar(&mut self, ui: &mut Ui, center: egui::Pos2) {
        bar::ui(self, ui, center);
    }

    /// What floats over the app: the dialogs, and how the import goes
    pub fn over(&mut self, ctx: &egui::Context) -> Vec<Action> {
        cards::ui(self, ctx)
    }
}

/// The dot of the color of a flight
pub fn color(text: Option<&str>) -> Option<egui::Color32> {
    egui::Color32::from_hex(text?).ok()
}

/// The small track of a flight, in a square
pub fn track(painter: &egui::Painter, rect: Rect, row: &Row, width: f32) {
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    painter.rect_filled(rect, radius, theme::chrome());
    let side = rect.width() * 0.8;
    let at = |point: &Vec2| rect.center() + *point * side;
    let Some(first) = row.track.first() else {
        return;
    };
    if row.track.len() > 1 {
        let line = row.track.iter().map(at).collect();
        painter.add(egui::Shape::line(line, Stroke::new(width, theme::accent())));
    }
    painter.circle_filled(at(first), width * 1.6, theme::ink());
}

/// The name of an aircraft or a battery, as it is shown
pub fn equipment(shelf: &Shelf, look: Look, kind: EquipmentKind, serial: &str) -> String {
    let all = &shelf.facts.equipment;
    let one = all.iter().find(|e| e.kind == kind && e.serial == serial);
    let model = one.and_then(|e| e.model.as_deref());
    if let Some(name) = shelf.equipment_name(kind, serial) {
        return look.equipment(Some(name), model);
    }
    // No log tells the model of a battery: it is known by its serial, or by a number when serials
    // are hidden
    if !look.hide_serials {
        return serial.to_owned();
    }
    let mut same = all.iter().filter(|e| e.kind == kind);
    let what = match kind {
        EquipmentKind::Aircraft => "Aircraft",
        EquipmentKind::Battery => "Battery",
    };
    let at = same.position(|e| e.serial == serial);
    at.map_or(NONE.into(), |at| format!("{what} {}", at + 1))
}

/// A serial cut at its start to fit in a width: two of them differ by their end
pub fn serial_end(painter: &egui::Painter, serial: &str, width: f32, font: &FontId) -> String {
    let wide = |text: &str| {
        let galley = painter.layout_no_wrap(text.to_owned(), font.clone(), theme::ink());
        galley.size().x
    };
    if wide(serial) <= width {
        return serial.to_owned();
    }
    let cut = |(at, _)| format!("…{}", &serial[at..]);
    let mut shorter = serial.char_indices().skip(1).map(cut);
    let fits = shorter.find(|text| wide(text) <= width);
    fits.unwrap_or_else(|| "…".into())
}
