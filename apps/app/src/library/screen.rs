//! The library on the screen: the filters at the left, the flights, and at the right the
//! one chosen; and folded beside the player, the flights alone.

use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    theme,
    widgets::{self, Kind},
};
use dronerefly_flight_views::Units;
use dronerefly_library::{EquipmentKind, FlightRow};
use dronerefly_model::Quantity;
use egui::{Align, CornerRadius, FontId, Layout, Rect, RichText, Stroke, Ui, UiBuilder, Vec2};
use jiff::ZonedDateTime;

use super::shelf::{Row, Shelf};
use super::unopened;
use super::{
    bar, cards, list, map, nav, overview, panel, Action, Atlas, Libraries, LibraryView, Part,
    State, Widths,
};
use crate::desktop::slide::faded;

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

/// The room for the name of the library, over what is in it
const NAME: f32 = bar::HEADER + 16.0;

/// The library in the whole window, under its bar. Gives what the user wants.
pub fn ui(libraries: &mut Libraries, look: Look, ui: &mut Ui) -> Vec<Action> {
    let mut actions = Vec::new();
    // At the left whatever the state is: another library is one click away
    let rect = ui.available_rect_before_wrap();
    let (left, _) = libraries.kept.widths.library(rect.width());
    let (side, rest) = rect.split_left_right_at_x(rect.left() + left);
    let line = Stroke::new(1.0, theme::line());
    ui.painter().vline(side.right(), rect.y_range(), line);
    // The flight chosen goes up to the top of the window
    let end = rect.right() - libraries.card_width(rect.width());
    ui.painter().hline(rect.left()..=end, rect.top(), line);
    if end < rect.right() {
        let tall = rect.top() - crate::desktop::BAR_HEIGHT..=rect.bottom();
        ui.painter().vline(end, tall, line);
    }
    actions.extend(bar::switch(libraries, 0.0, &mut name(side, ui)));
    let mut rest = ui.new_child(UiBuilder::new().id_salt("library rest").max_rect(rest));
    let host = libraries.server().map(|server| server.host.clone());
    match &mut libraries.state {
        State::Open(shelf) if shelf.facts.info.is_some() => match shelf.is_empty()
            && !shelf.query.trash
        {
            true => {
                match libraries.work.is_some() {
                    // Its card tells how far it is
                    true => message(&mut rest, 60.0, |ui| title(ui, "Adding your flights…")),
                    false => empty(&mut rest, shelf, host.as_deref(), &mut actions),
                }
                // As with flights, at 0: nothing moves once the first ones are there
                filters(shelf, look, side, ui, &mut actions);
                let caught =
                    Rect::from_x_y_ranges(side.right() - 3.0..=side.right() + 3.0, rect.y_range());
                let widths = &mut libraries.kept.widths;
                if widths.edge(Part::Filters, caught, |x| x - rect.left(), ui) {
                    actions.push(Action::KeepWidths);
                }
            }
            false => {
                let kept = &mut libraries.kept;
                let shown = (shelf.view(kept.view), &mut libraries.atlas);
                if let (Some(away), Some(host)) = (shelf.away(), &host) {
                    // Over the flights, at the right of the filters
                    let builder = UiBuilder::new().id_salt("library away");
                    let place = rect.with_min_x(rect.left() + left);
                    let place = place.with_max_y(rect.top() + unopened::AWAY);
                    let mut top = ui.new_child(builder.max_rect(place));
                    unopened::away(&mut top, away, host, &mut actions);
                }
                whole(shelf, &mut kept.widths, shown, look, ui, &mut actions);
            }
        },
        State::Closed(error, backups) => match &host {
            Some(host) => unopened::lost(&mut rest, error, host, &libraries.kept, &mut actions),
            // Only those of servers may not open there
            #[cfg(target_arch = "wasm32")]
            None => drop(std::mem::take(backups)),
            #[cfg(not(target_arch = "wasm32"))]
            None => unopened::closed(&mut rest, error, backups, &libraries.kept, &mut actions),
        },
        _ => {}
    }
    actions
}

/// Where the name of the library goes, at the top of `side`, and the line under it
fn name(side: Rect, ui: &mut Ui) -> Ui {
    let under = side.top() + NAME;
    let line = Stroke::new(1.0, theme::line());
    ui.painter().hline(side.x_range(), under, line);
    let place = side.with_max_y(under).shrink(8.0);
    ui.new_child(UiBuilder::new().id_salt("library name").max_rect(place))
}

/// A part of the screen, that nothing in it goes out of
fn part(ui: &mut Ui, rect: Rect, name: &str) -> Ui {
    let builder = UiBuilder::new().id_salt(name).max_rect(rect);
    let mut ui = ui.new_child(builder.layout(Layout::top_down(Align::Min)));
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    ui
}

/// At the left, under the name of the library: its places and its filters, over the import
fn filters(shelf: &mut Shelf, look: Look, side: Rect, ui: &mut Ui, actions: &mut Vec<Action>) {
    let mut filters = side.with_min_y(side.top() + NAME);
    if shelf.can().add {
        // Always at the bottom, the filters scroll over it
        let place = filters.shrink(8.0);
        let place = place.with_min_y(place.bottom() - theme::CONTROL_HEIGHT);
        filters.max.y = place.top() - 8.0;
        if shelf.handle.in_memory.is_some() {
            filters.max.y -= gone_note(ui, place) + 8.0;
        }
        let line = Stroke::new(1.0, theme::line());
        ui.painter().hline(side.x_range(), filters.bottom(), line);
        bar::import(&mut part(ui, place, "import"), actions);
    }
    nav::ui(shelf, look, &mut part(ui, filters, "filters"), actions);
}

/// Over the import, tells that the flights go with the page. Gives how high it is.
fn gone_note(ui: &Ui, import: Rect) -> f32 {
    const PAD: f32 = 10.0;
    const ICON: f32 = 14.0;
    let painter = ui.painter();
    let warning = theme::warning();
    let title = "Nothing is saved".to_owned();
    let title = painter.layout_no_wrap(title, theme::semibold(12.5), warning);
    let said = "Flights are cleared when you close or reload this page.".to_owned();
    let ink = theme::ink_2();
    let said = painter.layout(said, theme::body(12.0), ink, import.width() - 2.0 * PAD);
    let first = title.size().y.max(ICON);
    let height = PAD + first + 5.0 + said.size().y + PAD;
    let bottom = import.top() - 8.0;
    let card = Rect::from_x_y_ranges(import.x_range(), bottom - height..=bottom);
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    painter.rect(
        card,
        radius,
        warning.gamma_multiply(0.08),
        Stroke::new(1.0, warning.gamma_multiply(0.25)),
        egui::StrokeKind::Inside,
    );
    let at = card.min + Vec2::splat(PAD);
    let middle = at.y + first / 2.0;
    let icon = egui::pos2(at.x + ICON / 2.0, middle);
    let icon = Rect::from_center_size(icon, Vec2::splat(ICON));
    icons::paint(painter, icon, Icon::Warning, warning);
    let left = egui::pos2(at.x + ICON + 7.0, middle - title.size().y / 2.0);
    painter.galley(left, title, warning);
    painter.galley(at + Vec2::new(0.0, first + 5.0), said, ink);
    height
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
    let rest = match shelf.is_away() {
        true => rest.with_min_y(rest.top() + unopened::AWAY),
        false => rest,
    };
    let overview = view == LibraryView::Overview;
    let right = if overview { 0.0 } else { right };
    let (middle, end) = rest.split_left_right_at_x(rest.right() - right);
    // Not under a dialog, nor the settings
    if ui.memory(|m| m.top_modal_layer().is_none()) {
        list::keys(shelf, view, ui, actions);
    }
    filters(shelf, look, side, ui, actions);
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

/// The library folded beside the player, under its bar: its name, that unfolds it, and the flights it
/// shows, that a click opens
pub fn folded(
    libraries: &mut Libraries,
    look: Look,
    open: Option<&str>,
    ui: &mut Ui,
) -> Vec<Action> {
    let mut actions = Vec::new();
    let rect = ui.available_rect_before_wrap();
    let line = Stroke::new(1.0, theme::line());
    ui.painter().hline(rect.x_range(), rect.top(), line);
    actions.extend(bar::back(libraries, 1.0, &mut name(rect, ui)));
    let ui = &mut part(ui, rect.with_min_y(rect.top() + NAME), "flights");
    match &mut libraries.state {
        State::Open(shelf) => list::folded(shelf, look, open, ui, &mut actions),
        State::Closed(error, _) => {
            let why = super::sentence(error);
            widgets::placeholder(ui, Icon::Warning, "The library isn't open", &why);
        }
        State::Opening | State::Away => {}
    }
    actions
}

/// The library on a phone: its name, which opens the menu of the others, and its flights, that a
/// touch plays
pub fn on_a_phone(libraries: &mut Libraries, open: Option<&str>, ui: &mut Ui) -> Vec<Action> {
    let mut actions = Vec::new();
    let rect = ui.available_rect_before_wrap();
    let under = rect.top() + bar::HEADER + 4.0;
    let top = rect.with_max_y(under).shrink2(Vec2::new(8.0, 2.0));
    let mut top = ui.new_child(UiBuilder::new().id_salt("library name").max_rect(top));
    actions.extend(bar::switch(libraries, 0.0, &mut top));
    let line = Stroke::new(1.0, theme::line());
    ui.painter().hline(rect.x_range(), under, line);
    let mut rest = rect.with_min_y(under);
    let host = libraries.server().map(|server| server.host.clone());
    match &mut libraries.state {
        State::Open(shelf) => {
            if let (Some(away), Some(host)) = (shelf.away(), &host) {
                let (top, under) = rest.split_top_bottom_at_y(rest.top() + unopened::AWAY);
                unopened::away(&mut part(ui, top, "away"), away, host, &mut actions);
                rest = under;
            }
            list::on_a_phone(shelf, open, &mut part(ui, rest, "flights"), &mut actions);
        }
        State::Closed(error, _) => {
            let host = host.unwrap_or_default();
            let ui = &mut part(ui, rest, "lost");
            unopened::lost(ui, error, &host, &libraries.kept, &mut actions);
        }
        State::Opening | State::Away => {}
    }
    actions
}

/// The library on its way beside the player, under its bar, up to the flight whose left is `edge`:
/// without the flight chosen, which goes with that edge
pub fn folding(
    libraries: &mut Libraries,
    look: Look,
    (part, edge): (f32, f32),
    open: Option<&str>,
    ui: &mut Ui,
) -> Vec<Action> {
    let mut actions = Vec::new();
    let rect = ui.available_rect_before_wrap();
    ui.set_clip_rect(ui.clip_rect().with_max_x(edge));
    let kept = &libraries.kept;
    let (filters_width, _) = kept.widths.library(rect.width());
    let folded = kept.widths.beside(rect.width());
    let card = libraries.card_width(rect.width());
    let (gone, come) = faded(part);
    let away = egui::lerp(filters_width..=0.0, part);
    let side = Rect::from_min_size(rect.min, Vec2::new(filters_width, rect.height()));
    let side = side.translate(Vec2::new(away - filters_width, 0.0));
    let line = Stroke::new(1.0, theme::line());
    let view = libraries.kept.view;
    if let State::Open(shelf) = &mut libraries.state {
        if shelf.facts.info.is_some() && !shelf.is_empty() {
            // Under what is told of a library away
            let told = if shelf.is_away() { unopened::AWAY } else { 0.0 };
            let mut rest = rect.with_min_x(side.right());
            rest.min.y += egui::lerp(told..=0.0, part);
            let middle = Rect::from_min_max(
                rect.min + Vec2::new(filters_width, told),
                rect.max - Vec2::new(card, 0.0),
            );
            // It goes with the filters
            let middle = middle.translate(Vec2::new(away - filters_width, 0.0));
            let view = shelf.view(view);
            let whole = middle.width();
            let list = |part| list::Folding {
                open,
                part,
                whole,
                folded,
            };
            if view == LibraryView::List {
                rest.max.x = edge.max(rest.left());
                list::folding(
                    shelf,
                    look,
                    &list(part),
                    &mut self::part(ui, rest, "flights"),
                );
            } else if gone > 0.0 {
                let ui = &mut self::part(ui, middle, "middle");
                match view {
                    LibraryView::Map => {
                        let flight = open.and_then(|id| shelf.flight(id));
                        let flight = flight.or(shelf.one().map(|row| &row.flight));
                        let takeoff = flight.and_then(|flight| flight.takeoff);
                        libraries.atlas.dive(takeoff.map(|at| (at, 1.0 - gone)));
                        map::ui(shelf, &mut libraries.atlas, look, ui, &mut actions);
                    }
                    _ => overview::ui(shelf, look, ui, &mut actions),
                }
                // The map doesn't fade by itself
                let veil = theme::bg().gamma_multiply(1.0 - gone);
                ui.painter().rect_filled(middle, 0, veil);
            } else {
                let place = rect.with_min_y(rect.top() + NAME);
                let place = place.with_max_x(rect.left() + folded);
                let ui = &mut self::part(ui, place, "flights beside");
                ui.multiply_opacity(come);
                list::folded(shelf, look, open, ui, &mut actions);
            }
            if away > 0.0 {
                ui.painter().rect_filled(side, 0, theme::bg());
                ui.painter().vline(side.right(), rect.y_range(), line);
                filters(shelf, look, side, ui, &mut actions);
            }
        }
    }
    // What is asked of what goes away is let go
    actions.clear();
    let width = egui::lerp(filters_width..=folded, part);
    let top = Rect::from_min_size(rect.min, Vec2::new(width, NAME));
    ui.painter().rect_filled(top, 0, theme::bg());
    ui.painter().hline(rect.x_range(), rect.top(), line);
    let ui = &mut name(top, ui);
    match part < 0.5 {
        true => drop(bar::switch(libraries, part, ui)),
        false => actions.extend(bar::back(libraries, part, ui)),
    }
    actions
}

/// The flight chosen, going with the edge of the player
pub fn card(libraries: &mut Libraries, look: Look, opacity: f32, ui: &mut Ui) {
    let view = libraries.kept.view;
    let Some(shelf) = libraries.shelf_mut() else {
        return;
    };
    ui.multiply_opacity(opacity);
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0, theme::bg());
    let under = rect.with_min_y(rect.top() + crate::desktop::BAR_HEIGHT);
    let ui = &mut part(ui, under, "flight");
    let mut actions = Vec::new();
    match shelf.view(view) {
        LibraryView::Map => map::side(shelf, look, ui, &mut actions),
        _ => panel::ui(shelf, look, ui, &mut actions),
    }
}

/// Something said at the middle of the room, over buttons
pub fn message(ui: &mut Ui, tall: f32, content: impl FnOnce(&mut Ui)) {
    let room = ui.available_rect_before_wrap();
    let width = room.width().min(680.0);
    let size = Vec2::new(width, tall.min(room.height()));
    let rect = Rect::from_center_size(room.center(), size);
    let builder = UiBuilder::new()
        .max_rect(rect)
        .layout(Layout::top_down(Align::Center));
    content(&mut ui.new_child(builder));
}

pub fn title(ui: &mut Ui, text: &str) {
    let text = RichText::new(text).font(theme::semibold(22.0));
    ui.label(text.color(theme::ink()));
}

pub fn words(ui: &mut Ui, text: &str) {
    let text = RichText::new(text).font(theme::body(14.0));
    ui.label(text.color(theme::ink_2()));
}

/// Two buttons or more side by side, at the middle: which one was clicked
pub fn buttons(ui: &mut Ui, buttons: &[(Kind, Option<Icon>, &str)]) -> Option<usize> {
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
fn empty(ui: &mut Ui, shelf: &Shelf, host: Option<&str>, actions: &mut Vec<Action>) {
    message(ui, 300.0, |ui| {
        let (mark, _) = ui.allocate_exact_size(Vec2::splat(64.0), egui::Sense::hover());
        crate::logo::paint(ui.painter(), mark, theme::ink());
        ui.add_space(14.0);
        if !shelf.can().add {
            return title(ui, "This library has no flights yet");
        }
        match host {
            Some(_) => title(ui, "This library has no flights yet"),
            None => title(ui, "Your flights, in one place"),
        }
        ui.add_space(4.0);
        words(
            ui,
            match cfg!(target_arch = "wasm32") {
                // A page can't look inside folders
                true => "Drop your flight logs here.",
                false => "Drop your flight logs here, or a whole folder of them.",
            },
        );
        match host {
            Some(host) => words(
                ui,
                &format!("They are sent to {host}, for all those who open this library."),
            ),
            None if shelf.handle.in_memory.is_some() => {
                words(
                    ui,
                    "They stay here until you close this page, and go nowhere else.",
                );
            }
            None => words(ui, "They are copied into your library, on this computer."),
        }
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

impl Libraries {
    /// What is over the library: how the flights are shown, and its search
    pub fn bar(&mut self, ui: &mut Ui) {
        bar::ui(self, ui);
    }

    /// How wide the flight chosen is, in a library this wide: 0 when it isn't told
    pub fn card_width(&self, room: f32) -> f32 {
        let shown = self.shelf().is_some_and(|shelf| {
            let empty = shelf.is_empty() && !shelf.query.trash;
            let overview = shelf.view(self.kept.view) == LibraryView::Overview;
            shelf.facts.info.is_some() && !empty && !overview
        });
        match shown {
            true => self.kept.widths.library(room).1,
            false => 0.0,
        }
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
