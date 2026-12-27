//! What is over the flights: the name of the library, that switches to another one, the way back to
//! it from the player, and the search

use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    shortcut_tip, theme,
    widgets::{self, Kind},
};
use egui::{CornerRadius, Margin, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};

use super::screen::Look;
use super::shelf::Shelf;
use super::{count, Action, Libraries, LibraryView, Place, Server};

/// The name of the current library, as wide as the column it is at the top of, and under it the
/// menu of the others
pub fn switch(libraries: &Libraries, ui: &mut Ui) -> Option<Action> {
    let response = header(libraries, ui);
    let mut action = None;
    let menu = egui::Popup::menu(&response).id(response.id.with("menu"));
    widgets::fitted_menu(menu, &response, false, |ui| {
        action = places(libraries, ui);
        separator(ui);
        let added = widgets::roomy_submenu_row(ui, Some(Icon::Add), "Add a library", |ui| {
            ui.set_width(210.0);
            let ways = [
                (Icon::Add, "New local library…", Action::New),
                (Icon::Open, "Open a library's folder…", Action::OpenFolder),
                (Icon::Cloud, "Connect to a server…", Action::Connect(None)),
            ];
            let mut chosen = None;
            for (icon, label, way) in ways {
                if widgets::roomy_menu_row(ui, Some(icon), label, false).clicked() {
                    chosen = Some(way);
                }
            }
            chosen
        });
        action = action.take().or(added.flatten());
        let settings = Some(Icon::Settings);
        if widgets::roomy_menu_row(ui, settings, "Library settings…", false).clicked() {
            action = Some(Action::Settings);
        }
        if action.is_some() {
            ui.close();
        }
    });
    action
}

/// The current library over its flights: its name, where it is, and the sign of a menu
fn header(libraries: &Libraries, ui: &mut Ui) -> egui::Response {
    const TILE: f32 = 32.0;
    const CHEVRON: f32 = 7.0;
    let size = Vec2::new(ui.available_width(), HEADER);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let server = libraries.server();
    let place = server.map_or("This computer", |server| &server.host);
    let label = format!("Library: {}, {place}", libraries.name());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let painter = ui.painter();
    let open = egui::Popup::is_id_open(ui.ctx(), response.id.with("menu"));
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    if response.hovered() || open {
        painter.rect_filled(rect, radius, theme::wash_hover());
    }
    let y = rect.center().y;
    let tile = Pos2::new(rect.left() + 6.0 + TILE / 2.0, y);
    let tile = Rect::from_center_size(tile, Vec2::splat(TILE));
    painter.rect_filled(tile, radius, theme::controls());
    let icon = Rect::from_center_size(tile.center(), Vec2::splat(16.0));
    icons::paint(painter, icon, self::icon(libraries), theme::ink());
    let chevron = Pos2::new(rect.right() - PAD - CHEVRON / 2.0, y + 1.0);
    widgets::chevron(painter, chevron, theme::ink_3());
    let left = tile.right() + 10.0;
    let room = chevron.x - CHEVRON - left;
    let (name, font) = (libraries.name(), theme::semibold(14.0));
    let at = Pos2::new(left, y - 8.5);
    super::nav::text(painter, at, room, name, font, theme::ink());
    let at = Pos2::new(left, y + 9.0);
    super::nav::text(painter, at, room, place, theme::body(11.5), theme::ink_3());
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Library")
}

/// Over what the settings say of a library: which one it is, and the others in a menu
pub fn chosen(libraries: &Libraries, ui: &mut Ui) -> Option<Action> {
    let several = libraries.kept.places.len() > 1;
    // Its icon in line with the cards under it
    let mut rect = ui.available_rect_before_wrap();
    rect.min.x -= PAD;
    let mut inside = ui.new_child(UiBuilder::new().id_salt("chosen library").max_rect(rect));
    let response = name(libraries, f32::INFINITY, several, &mut inside);
    ui.allocate_rect(response.rect.intersect(ui.max_rect()), Sense::hover());
    if !several {
        return None;
    }
    let mut action = None;
    let menu = egui::Popup::menu(&response).id(response.id.with("menu"));
    widgets::fitted_menu(menu, &response, false, |ui| {
        action = places(libraries, ui);
        if action.is_some() {
            ui.close();
        }
    });
    action
}

/// The libraries in a menu: another one is opened by a click
fn places(libraries: &Libraries, ui: &mut Ui) -> Option<Action> {
    ui.set_width(250.0);
    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
    let mut action = None;
    let servers = &libraries.kept.servers;
    let mut all: Vec<(Option<&Server>, usize, &Place)> = (libraries.kept.places.iter())
        .enumerate()
        .map(|(index, place)| (libraries.server_of(place), index, place))
        .collect();
    // This computer first, then each server
    all.sort_by_key(|(server, ..)| {
        server.and_then(|server| servers.iter().position(|one| *one == *server))
    });
    let mut under = None;
    for (server, index, place) in all {
        if !servers.is_empty() && under != Some(server) {
            if under.is_some() {
                separator(ui);
            }
            heading(ui, server);
            ui.add_space(2.0);
            under = Some(server);
        }
        let current = index == libraries.kept.current;
        let icon = if current {
            icon(libraries)
        } else {
            icon_of(place)
        };
        // Two may have the same name
        let tip = match &place.on {
            Some(on) if on.adds => None,
            Some(_) => Some("Read only".to_owned()),
            None => Some(short_path(&place.path)),
        };
        let mut row = widgets::roomy_menu_row(ui, Some(icon), &place.name, current);
        if let Some(tip) = tip {
            row = row.on_hover_text(tip);
        }
        if row.clicked() && !current {
            action = Some(Action::Switch(index));
        }
    }
    action
}

/// Between the parts of the menu
fn separator(ui: &mut Ui) {
    ui.add_space(3.0);
    widgets::menu_separator(ui);
    ui.add_space(3.0);
}

/// The server over its libraries, with the account signed in to it
fn heading(ui: &mut Ui, server: Option<&Server>) {
    let top = ui.cursor().top();
    widgets::menu_heading(ui, server.map_or("This computer", |server| &server.host));
    if let Some(account) = server.and_then(|server| server.account.as_ref()) {
        let y = top + widgets::MENU_HEADING_HEIGHT - 4.0;
        let at = Pos2::new(ui.max_rect().right() - 8.0, y);
        let font = theme::body(11.5);
        let align = egui::Align2::RIGHT_BOTTOM;
        ui.painter().text(at, align, account, font, theme::ink_3());
    }
}

fn icon_of(place: &Place) -> Icon {
    match place.on {
        Some(_) => Icon::Cloud,
        None => Icon::Disk,
    }
}

/// Of the current library
fn icon(libraries: &Libraries) -> Icon {
    let place = libraries.kept.places.get(libraries.kept.current);
    let away = libraries
        .shelf()
        .is_some_and(|shelf| shelf.away().is_some());
    match place.map_or(Icon::Disk, icon_of) {
        Icon::Cloud if away => Icon::CloudOff,
        icon => icon,
    }
}

/// The name of the library, `width` wide or as wide as it needs, that opens a menu
fn name(libraries: &Libraries, width: f32, menu: bool, ui: &mut Ui) -> egui::Response {
    const CHEVRON: f32 = 7.0;
    const ICON: f32 = 14.0;
    let left = PAD + ICON + 9.0;
    let right = if menu { 7.0 + CHEVRON + PAD } else { PAD };
    let mut job = egui::text::LayoutJob::simple_singleline(
        libraries.name().to_owned(),
        theme::semibold(13.5),
        theme::ink(),
    );
    let room = width.min(ui.available_width()) - left - right;
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    let name = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let width = if width.is_finite() {
        width
    } else {
        left + name.size().x + right
    };
    let sense = if menu { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, SWITCH), sense);
    let label = format!("Library: {}", libraries.name());
    let role = if menu {
        egui::Role::Button
    } else {
        egui::Role::Label
    };
    response.widget_info(|| egui::WidgetInfo::labeled(role, true, &label));
    let painter = ui.painter();
    let open = egui::Popup::is_id_open(ui.ctx(), response.id.with("menu"));
    if menu && (response.hovered() || open) {
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        painter.rect_filled(rect, radius, theme::wash_hover());
    }
    let icon = Pos2::new(rect.left() + PAD + ICON / 2.0, rect.center().y);
    let icon = Rect::from_center_size(icon, Vec2::splat(ICON));
    icons::paint(painter, icon, self::icon(libraries), theme::ink_2());
    let at = Pos2::new(rect.left() + left, rect.center().y - name.size().y / 2.0);
    painter.galley(at, name, theme::ink());
    if !menu {
        return response;
    }
    let chevron = Pos2::new(rect.right() - PAD - CHEVRON / 2.0, rect.center().y + 1.0);
    widgets::chevron(painter, chevron, theme::ink_3());
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Library")
}

/// Beside the player, over its flights: the way back to the library, with how many flights are
/// shown and what they are filtered by. Gives where it ends.
pub fn back(libraries: &Libraries, look: Look, ui: &mut Ui, actions: &mut Vec<Action>) -> f32 {
    let shelf = libraries.shelf();
    let filters = shelf.map(|shelf| super::list::filters(shelf, look, ui.painter()));
    let filters = filters.filter(|filters| !filters.is_empty());
    let tall = if filters.is_some() { 62.0 } else { 44.0 };
    let size = Vec2::new(ui.available_width(), tall);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let role = egui::Role::Button;
    response.widget_info(|| egui::WidgetInfo::labeled(role, true, "Back to the library"));
    let painter = ui.painter();
    if response.hovered() {
        // Up to the lines around it, and round as the inside of the panel's
        let radius = theme::PANEL_RADIUS - 1;
        let radius = CornerRadius {
            nw: radius,
            ne: radius,
            ..CornerRadius::ZERO
        };
        let place = rect.with_max_y(rect.bottom() - 0.5);
        painter.rect_filled(place, radius, theme::wash_hover());
    }
    let line = Stroke::new(1.0, theme::line());
    painter.hline(rect.x_range(), rect.bottom(), line);
    let y = rect.top() + 22.0;
    let icon = Pos2::new(rect.left() + 23.0, y);
    let icon = Rect::from_center_size(icon, Vec2::splat(14.0));
    icons::paint(painter, icon, Icon::Left, theme::ink_2());
    let left = icon.right() + 9.0;
    let right = rect.right() - 16.0;
    let mut end = right;
    let small = theme::body(12.0);
    if let Some(shelf) = shelf {
        let count = count(shelf.total, "flight");
        let align = egui::Align2::RIGHT_CENTER;
        let drawn = painter.text(
            Pos2::new(end, y),
            align,
            count,
            small.clone(),
            theme::ink_3(),
        );
        end = drawn.left() - 8.0;
    }
    let (name, font) = (libraries.name(), theme::semibold(13.5));
    let at = Pos2::new(left, y);
    super::nav::text(painter, at, end - left, name, font, theme::ink());
    let mut tip = back_tip(ui.ctx());
    if let Some(filters) = filters {
        let ink = theme::ink_3();
        let whole = painter.layout_no_wrap(filters.clone(), small.clone(), ink);
        let at = Pos2::new(left, y + 21.0);
        super::nav::text(painter, at, right - left, &filters, small, ink);
        if whole.size().x > right - left {
            tip = format!("{tip}\n{filters}");
        }
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.on_hover_text(tip).clicked() {
        actions.push(Action::ShowLibrary);
    }
    rect.bottom()
}

fn back_tip(ctx: &egui::Context) -> String {
    shortcut_tip(ctx, "Back to the library", &crate::app::LIBRARY)
}

/// The same way back when the flights are hidden, before the tabs of the player
pub fn back_button(ui: &mut Ui) -> Option<Action> {
    let tip = back_tip(ui.ctx());
    let back = widgets::compact_icon_button(ui, Icon::Left, &tip).clicked();
    let (line, _) = ui.allocate_exact_size(Vec2::new(9.0, 16.0), Sense::hover());
    let stroke = Stroke::new(1.0, theme::line());
    ui.painter().vline(line.center().x, line.y_range(), stroke);
    back.then_some(Action::ShowLibrary)
}

/// In the title bar of the player: shows or hides the flights beside it
pub fn sidebar_button(shown: bool, ui: &mut Ui) -> Option<Action> {
    let tip = match shown {
        true => "Hide the flights of the library",
        false => "Show the flights of the library",
    };
    let clicked = widgets::compact_icon_button(ui, Icon::Sidebar, tip).clicked();
    clicked.then_some(Action::ToggleSidebar)
}

/// The height of the name of the library in the settings
const SWITCH: f32 = 32.0;

/// The height of the library over its flights
pub const HEADER: f32 = 44.0;

/// Beside what is in it
const PAD: f32 = 8.0;

/// A path from the user's own folder on
pub fn short_path(path: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match home.and_then(|home| {
        path.strip_prefix(home)
            .ok()
            .map(|p| p.display().to_string())
    }) {
        Some(rest) => format!("~/{rest}"),
        None => path.display().to_string(),
    }
}

/// The search, in the top bar: at the middle of the window where there is room on both sides, else in
/// what is left. Before it, over the edge of the flights, how they are shown. None in an empty
/// library.
pub fn ui(libraries: &mut Libraries, ui: &mut Ui, center: Pos2) {
    const WIDTH: f32 = 420.0;
    const HEIGHT: f32 = theme::CONTROL_HEIGHT;
    const GAP: f32 = 12.0;
    let wanted = libraries.kept.view;
    let room = ui.max_rect();
    let (filters, _) = libraries.kept.widths.library(room.width());
    let Some(shelf) = libraries.shelf_mut() else {
        return;
    };
    if shelf.facts.info.is_none() || shelf.is_empty() {
        return;
    }
    let (mut left, right) = (ui.cursor().left(), room.right());
    let (search_it, views) = (shelf.has().search, shelf.views());
    if views.len() > 1 && !shelf.query.trash {
        let size = Vec2::new(views.len() as f32 * VIEW, HEIGHT);
        let at = (room.left() + filters + 8.0).max(left + GAP);
        let place = Rect::from_center_size(Pos2::new(at + size.x / 2.0, center.y), size);
        left = place.right();
        if let Some(chosen) = self::views(ui, place, &views, shelf.view(wanted)) {
            libraries.show(chosen);
        }
    }
    let Some(shelf) = libraries.shelf_mut().filter(|_| search_it) else {
        return;
    };
    let half = (center.x - left).min(right - center.x) - GAP;
    let place = if half * 2.0 >= 260.0 {
        Rect::from_center_size(center, Vec2::new(WIDTH.min(2.0 * half), HEIGHT))
    } else {
        let x = left + GAP..=(right - GAP).min(left + GAP + WIDTH);
        Rect::from_x_y_ranges(x, center.y - HEIGHT / 2.0..=center.y + HEIGHT / 2.0)
    };
    if place.width() > 80.0 {
        let mut child = ui.new_child(UiBuilder::new().max_rect(place));
        search(shelf, place.width(), &mut child);
    }
}

/// How wide each of the views is in their switch
const VIEW: f32 = 34.0;

/// The views of the library, the `current` one lit: which one was clicked
fn views(ui: &Ui, rect: Rect, views: &[LibraryView], current: LibraryView) -> Option<LibraryView> {
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    ui.painter()
        .rect_filled(rect, radius, theme::wash_selected());
    let mut chosen = None;
    for (index, view) in views.iter().enumerate() {
        let (icon, tip) = match view {
            LibraryView::List => (Icon::List, "List"),
            LibraryView::Overview => (Icon::Bars, "Overview"),
            LibraryView::Map => (Icon::Map, "Map"),
        };
        let cell = Rect::from_min_size(
            rect.min + Vec2::new(VIEW * index as f32, 0.0),
            Vec2::new(VIEW, rect.height()),
        );
        let on = *view == current;
        let response = ui.interact(cell, ui.scope_id().with(("view", tip)), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, tip));
        let lit = on || response.hovered() || response.has_focus();
        if on {
            let inside = CornerRadius::same(theme::CONTROL_RADIUS - 1);
            ui.painter()
                .rect_filled(cell.shrink(2.0), inside, theme::wash_selected());
        }
        let ink = if lit { theme::ink() } else { theme::ink_3() };
        let place = Rect::from_center_size(cell.center(), Vec2::splat(15.0));
        icons::paint(ui.painter(), place, icon, ink);
        let response = response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tip);
        if response.clicked() && !on {
            chosen = Some(*view);
        }
    }
    chosen
}

/// The import, at the bottom of the left panel
pub fn import(ui: &mut Ui, actions: &mut Vec<Action>) {
    let tip = shortcut_tip(ui.ctx(), "Add logs to the library", &crate::app::IMPORT);
    let import = widgets::wide_button(ui, Kind::Secondary, Some(Icon::Import), "Import");
    if import.on_hover_text(tip).clicked() {
        actions.push(Action::PickLogs);
    }
}

/// The field of the search
fn search(shelf: &mut Shelf, width: f32, ui: &mut Ui) {
    const HEIGHT: f32 = theme::CONTROL_HEIGHT;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), Sense::hover());
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    // Without a line around it: a fill that stands out on the bar in both themes
    ui.painter()
        .rect_filled(rect, radius, theme::wash_selected());
    let hint = match width < 260.0 {
        true => "Search",
        false => "Search names, notes, tags, places",
    };
    let icon = Rect::from_center_size(rect.left_center() + Vec2::new(16.0, 0.0), Vec2::splat(14.0));
    icons::paint(ui.painter(), icon, Icon::Search, theme::ink_3());
    let typed = !shelf.query.text.is_empty();
    let end = if typed { 28.0 } else { 6.0 };
    let field = Rect::from_min_max(
        rect.min + Vec2::new(28.0, 0.0),
        rect.max - Vec2::new(end, 0.0),
    );
    let input = ui.put(
        field,
        egui::TextEdit::singleline(&mut shelf.query.text)
            .align(egui::Align2::LEFT_CENTER)
            .id_salt("library search")
            .hint_text(hint)
            .font(theme::body(13.0))
            .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(2, 6)))
            .desired_width(field.width()),
    );
    if std::mem::take(&mut shelf.search) {
        input.request_focus();
    }
    if input.has_focus() {
        let line = Stroke::new(1.0, theme::accent());
        ui.painter()
            .rect_stroke(rect, radius, line, egui::StrokeKind::Inside);
    }
    let escaped = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
    let mut cleared = escaped && typed;
    if typed {
        let close = Rect::from_center_size(
            rect.right_center() - Vec2::new(14.0, 0.0),
            Vec2::splat(20.0),
        );
        let mut ui = ui.new_child(UiBuilder::new().max_rect(close));
        cleared |= icon_button(&mut ui, Icon::Close, "Clear the search").clicked();
    }
    if cleared {
        shelf.query.text.clear();
    }
    if input.changed() || cleared {
        shelf.filter();
    }
}

/// An icon button smaller than those of the bars
pub fn icon_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    if response.hovered() || response.has_focus() {
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        ui.painter().rect_filled(rect, radius, theme::wash_hover());
    }
    icons::paint(ui.painter(), rect.shrink(4.0), icon, theme::ink_3());
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}
