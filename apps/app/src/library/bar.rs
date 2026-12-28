//! What is over the flights: the name of the library, that switches to another one, the way back to
//! it from the player, and the search

use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    shortcut_tip, theme,
    widgets::{self, Kind},
};
use dronerefly_library::making::fold;
use egui::{CornerRadius, Margin, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};

use super::places::{Place, Server};
use super::shelf::Shelf;
#[cfg(not(target_arch = "wasm32"))]
use super::FolderAction;
use super::{Action, Libraries, LibraryView, ServerAction};

/// The name of the current library, as wide as the column it is at the top of, and under it the
/// menu of the others. `part` of the way beside the player, from 0 to 1.
pub fn switch(libraries: &Libraries, part: f32, ui: &mut Ui) -> Option<Action> {
    let one = libraries.served_by().is_some() && libraries.kept.places.len() == 1;
    if one && managed(libraries).is_none() {
        // Nothing else to choose
        header(libraries, Sign::None, part, ui);
        return None;
    }
    let response = header(libraries, Sign::Menu, part, ui);
    let mut action = None;
    let menu = egui::Popup::menu(&response).id(response.id.with("menu"));
    widgets::fitted_menu(menu, &response, false, |ui| {
        action = places(libraries, ui);
        action = action.take().or_else(|| more(libraries, ui));
        if action.is_some() {
            ui.close();
        }
    });
    action
}

/// Under the libraries: the ways to add one, and what can be done with the current one
fn more(libraries: &Libraries, ui: &mut Ui) -> Option<Action> {
    // The page of a server has its libraries alone, which are set on its own pages
    if libraries.served_by().is_some() {
        let page = managed(libraries)?;
        separator(ui);
        let label = "Manage this library…";
        let manage = widgets::roomy_menu_row(ui, Some(Icon::External), label, false);
        let page = manage.clicked().then(|| ServerAction::Page(page.clone()));
        return page.map(Into::into);
    }
    separator(ui);
    let settings = Some(Icon::Settings);
    // Those of servers are the only ones to add
    #[cfg(target_arch = "wasm32")]
    let mut action = {
        let label = "Connect to a server…";
        let connect = widgets::roomy_menu_row(ui, Some(Icon::Cloud), label, false);
        (connect.clicked()).then(|| ServerAction::Connect(None).into())
    };
    #[cfg(not(target_arch = "wasm32"))]
    let mut action = widgets::roomy_submenu_row(ui, Some(Icon::Add), "Add a library", |ui| {
        ui.set_width(210.0);
        let ways = [
            (Icon::Add, "New local library…", FolderAction::New.into()),
            (
                Icon::Open,
                "Open a library's folder…",
                FolderAction::OpenFolder.into(),
            ),
            (
                Icon::Cloud,
                "Connect to a server…",
                ServerAction::Connect(None).into(),
            ),
        ];
        let mut chosen = None;
        for (icon, label, way) in ways {
            if widgets::roomy_menu_row(ui, Some(icon), label, false).clicked() {
                chosen = Some(way);
            }
        }
        chosen
    })
    .flatten();
    if widgets::roomy_menu_row(ui, settings, "Library settings…", false).clicked() {
        action = Some(Action::Settings);
    }
    action
}

/// The page of the members of the current library, on that of its server, for those who manage it
fn managed(libraries: &Libraries) -> Option<&String> {
    libraries.served_by()?;
    let place = libraries.kept.places.get(libraries.kept.current)?;
    place.on.as_ref()?.manage.as_ref()
}

/// What a click on the name of the library does
#[derive(Clone, Copy, PartialEq)]
enum Sign {
    None,
    /// The menu of the others
    Menu,
    /// Unfolds it over the flight
    Back,
}

/// The name of the library over its flights beside the player: the way back to the whole of it
pub fn back(libraries: &Libraries, part: f32, ui: &mut Ui) -> Option<Action> {
    let response = header(libraries, Sign::Back, part, ui);
    response.clicked().then_some(Action::ShowLibrary)
}

/// The current library over its flights: its name, where it is, and the sign of what a click does.
/// That of the way back is before it, and comes with `part`.
fn header(libraries: &Libraries, sign: Sign, part: f32, ui: &mut Ui) -> egui::Response {
    const TILE: f32 = 32.0;
    /// The room of the way back
    const BACK: f32 = 18.0;
    const CHEVRON: f32 = 7.0;
    let size = Vec2::new(ui.available_width(), HEADER);
    let clicks = sign != Sign::None;
    let sense = if clicks {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let current = libraries.kept.places.get(libraries.kept.current);
    let adds = current.and_then(|place| Some(place.on.as_ref()?.adds));
    let place = match libraries.server() {
        // The name of the server is at the top of its page
        Some(_) if libraries.served_by().is_some() => match adds {
            Some(false) => "Read only",
            _ => "",
        },
        Some(server) => &*server.host,
        None if libraries.is_in_memory() => "Cleared on close",
        None => "This computer",
    };
    // Not to be missed
    let ink = match libraries.is_in_memory() {
        true => theme::warning(),
        false => theme::ink_3(),
    };
    let label = match place {
        "" => format!("Library: {}", libraries.name()),
        place => format!("Library: {}, {place}", libraries.name()),
    };
    let role = if clicks {
        egui::Role::Button
    } else {
        egui::Role::Label
    };
    response.widget_info(|| egui::WidgetInfo::labeled(role, true, &label));
    let painter = ui.painter();
    let open = egui::Popup::is_id_open(ui.ctx(), response.id.with("menu"));
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    if clicks && (response.hovered() || open) {
        painter.rect_filled(rect, radius, theme::wash_hover());
    }
    let y = rect.center().y;
    let tile = Pos2::new(rect.left() + 6.0 + BACK * part + TILE / 2.0, y);
    let tile = Rect::from_center_size(tile, Vec2::splat(TILE));
    painter.rect_filled(tile, radius, theme::controls());
    let icon = Rect::from_center_size(tile.center(), Vec2::splat(16.0));
    icons::paint(painter, icon, self::icon(libraries), theme::ink());
    let chevron = Pos2::new(rect.right() - PAD - CHEVRON / 2.0, y + 1.0);
    if sign == Sign::Menu {
        widgets::chevron(painter, chevron, theme::ink_3());
    }
    if part > 0.0 {
        let at = Pos2::new(rect.left() + 4.0 + BACK / 2.0, y);
        let mut painter = painter.clone();
        painter.multiply_opacity(part);
        back_sign(&painter, at, response.hovered());
    }
    let left = tile.right() + 10.0;
    let end = if sign == Sign::Menu {
        chevron.x - CHEVRON
    } else {
        rect.right() - PAD
    };
    let room = end - left;
    let (name, font) = (libraries.name(), theme::semibold(14.0));
    // Alone, it is at the middle
    let at = Pos2::new(left, if place.is_empty() { y } else { y - 8.5 });
    super::nav::text(painter, at, room, name, font, theme::ink());
    let at = Pos2::new(left, y + 9.0);
    super::nav::text(painter, at, room, place, theme::body(11.5), ink);
    let tip = match sign {
        Sign::None => return response,
        Sign::Menu => "Library".to_owned(),
        Sign::Back => back_tip(ui.ctx()),
    };
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip)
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
    let mut under = None;
    for (server, index, place) in in_order(libraries) {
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
            None if place.in_memory => Some("Cleared on close".to_owned()),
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

/// The libraries by their names, with their server and their place in the list: those of this
/// computer first, then those of each server
pub(super) fn in_order(libraries: &Libraries) -> Vec<(Option<&Server>, usize, &Place)> {
    let servers = &libraries.kept.servers;
    let mut all: Vec<_> = (libraries.kept.places.iter())
        .enumerate()
        .map(|(index, place)| (libraries.server_of(place), index, place))
        .collect();
    all.sort_by_cached_key(|(server, _, place)| {
        let server = server.map(|server| servers.iter().position(|one| one == server));
        (server, fold(&place.name))
    });
    all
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
    let here = match cfg!(target_arch = "wasm32") {
        true => "This browser",
        false => "This computer",
    };
    widgets::menu_heading(ui, server.map_or(here, |server| &server.host));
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
        _ if place.in_memory => Icon::Globe,
        Some(_) => Icon::Cloud,
        None => Icon::Disk,
    }
}

/// Of the current library
fn icon(libraries: &Libraries) -> Icon {
    let place = libraries.kept.places.get(libraries.kept.current);
    let away = libraries.shelf().is_some_and(|shelf| shelf.is_away());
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

/// What a button does, with its shortcut: not on the web, where the browser takes those of the
/// library
fn tip(ctx: &egui::Context, said: &str, shortcut: &egui::KeyboardShortcut) -> String {
    match cfg!(target_arch = "wasm32") {
        true => said.to_owned(),
        false => shortcut_tip(ctx, said, shortcut),
    }
}

fn back_tip(ctx: &egui::Context) -> String {
    tip(ctx, "Back to the library", &crate::app::LIBRARY)
}

/// Before the tabs of the player: shows or hides the flights beside it
pub fn column_button(libraries: &Libraries, ui: &mut Ui) -> Option<Action> {
    let tip = match libraries.has_column() {
        true => "Hide the flights",
        false => "Show the flights",
    };
    let clicked = widgets::compact_icon_button(ui, Icon::Sidebar, tip).clicked();
    let (line, _) = ui.allocate_exact_size(Vec2::new(9.0, 16.0), Sense::hover());
    let stroke = Stroke::new(1.0, theme::line());
    ui.painter().vline(line.center().x, line.y_range(), stroke);
    clicked.then_some(Action::ToggleColumn)
}

/// The way back to the library
fn back_sign(painter: &egui::Painter, center: Pos2, hovered: bool) {
    let ink = if hovered {
        theme::ink()
    } else {
        theme::ink_2()
    };
    let place = Rect::from_center_size(center, Vec2::splat(16.0));
    icons::paint(painter, place, Icon::Left, ink);
}

/// Before the title of the flight when the library isn't beside it: the way back to it, by its name.
/// It comes with `part`, from 0 to 1, and moves the title.
pub fn title_button(libraries: &Libraries, part: f32, ui: &mut Ui) -> Option<Action> {
    const SIGN: f32 = 20.0;
    const MOST: f32 = 180.0;
    const GAP: f32 = 9.0;
    if part <= 0.0 {
        return None;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(
        libraries.name().to_owned(),
        theme::medium(13.0),
        theme::ink(),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(MOST);
    let name = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let wide = SIGN + name.size().x + PAD;
    let size = Vec2::new((wide + GAP) * part, widgets::COMPACT_HEIGHT);
    let (room, _) = ui.allocate_exact_size(size, Sense::hover());
    // It comes from the left, as the library goes there
    let min = Pos2::new(room.right() - wide - GAP, room.top());
    let rect = Rect::from_min_size(min, Vec2::new(wide, room.height()));
    let sense = if part < 1.0 {
        Sense::hover()
    } else {
        Sense::click()
    };
    let response = ui.interact(rect, ui.scope_id().with("back to the library"), sense);
    let label = format!("Back to the library: {}", libraries.name());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let mut painter = ui.painter().with_clip_rect(room.intersect(ui.clip_rect()));
    painter.multiply_opacity(part);
    let lit = part >= 1.0 && (response.hovered() || response.has_focus());
    if lit {
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        painter.rect_filled(rect, radius, theme::wash_hover());
    }
    let y = rect.center().y;
    back_sign(&painter, Pos2::new(rect.left() + SIGN / 2.0, y), lit);
    let at = Pos2::new(rect.left() + SIGN, y - name.size().y / 2.0);
    painter.galley(at, name, theme::ink());
    let line = Stroke::new(1.0, theme::line());
    painter.vline(room.right() - 1.0, y - 8.0..=y + 8.0, line);
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(back_tip(ui.ctx()));
    response.clicked().then_some(Action::ShowLibrary)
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

/// Over the flights: how they are shown, from the edge of the filters on, then the search, as far as
/// the flight chosen goes. None in an empty library.
pub fn ui(libraries: &mut Libraries, ui: &mut Ui) {
    const WIDTH: f32 = 420.0;
    const HEIGHT: f32 = theme::CONTROL_HEIGHT;
    const GAP: f32 = 12.0;
    let wanted = libraries.kept.view;
    let room = ui.max_rect();
    let end = room.right() - libraries.card_width(room.width());
    let (filters, _) = libraries.kept.widths.library(room.width());
    let Some(shelf) = libraries.shelf_mut() else {
        return;
    };
    if shelf.facts.info.is_none() || shelf.is_empty() {
        return;
    }
    let y = room.center().y;
    let mut left = ui.cursor().left().max(room.left() + filters) + 8.0;
    let (search_it, views) = (shelf.has().search, shelf.views());
    if views.len() > 1 && !shelf.query.trash {
        let size = Vec2::new(views.len() as f32 * VIEW, HEIGHT);
        let place = Rect::from_min_size(Pos2::new(left, y - HEIGHT / 2.0), size);
        left = place.right() + GAP;
        if let Some(chosen) = self::views(ui, place, &views, shelf.view(wanted)) {
            libraries.show(chosen);
        }
    }
    let Some(shelf) = libraries.shelf_mut().filter(|_| search_it) else {
        return;
    };
    let size = Vec2::new((end - 8.0 - left).min(WIDTH), HEIGHT);
    let place = Rect::from_min_size(Pos2::new(left, y - HEIGHT / 2.0), size);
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
    let tip = tip(ui.ctx(), "Add logs to the library", &crate::app::IMPORT);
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
        false if !shelf.has().notes => "Search places and aircraft",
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
