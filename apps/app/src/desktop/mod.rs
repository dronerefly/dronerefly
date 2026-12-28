//! The app in a window wide enough for panels side by side, on a computer: the library, and at its
//! right the flight, with its title and the menu of the workspaces, the bar of the tabs under it, the
//! panels of the open one, and the timeline at the bottom. [`crate::phone`] is its counterpart.

mod catalog;
mod docking;
pub mod slide;
mod tabs;
mod workspace_menu;

use dronerefly_flight_log::Format;
use dronerefly_flight_views::internal::{icons::Icon, theme, widgets};
use dronerefly_model::Flight;
use egui::{Align, CornerRadius, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, Vec2};

use crate::app::ViewerApp;
use crate::controls;
use crate::library::{Action, ServerAction};
use slide::{faded, Place, Shape, Slide};

/// Points between the panels, and from the edges of the window
const PANEL_GAP: i8 = 8;

/// What goes on in it, between frames
#[derive(Default)]
pub struct Desktop {
    /// In the bar of the tabs
    tabs: tabs::Bar,
    /// An edge between panels is being dragged
    resizing: bool,
    escape: Escape,
    pub slide: Slide,
    /// The widths when the pointer was pressed
    widths: crate::library::Widths,
}

/// The app in a window wide enough for panels side by side: the library whole, or folded in a
/// column with the flight at its right, or the flight alone. Each has its own bar, up to the top of
/// the window.
pub fn ui(app: &mut ViewerApp, ui: &mut Ui) {
    let window = ui.max_rect();
    // The whole width is the window's title bar
    let bar = window.with_max_y(window.top() + BAR_HEIGHT);
    let empty = crate::platform::window::title_bar(ui, bar);
    app.title_bar.over_control = crate::platform::window::over_control(ui, &empty);
    let widths = app.libraries.kept.widths;
    let (place, edge) = match (app.shows_library(), app.has_library()) {
        (true, _) => {
            let card = app.libraries.card_width(window.width());
            (Place::Library, window.right() - card)
        }
        (_, true) if app.libraries.has_column() => {
            let column = widths.beside(window.width());
            (Place::Column, window.left() + column)
        }
        _ => (Place::Flight, window.left()),
    };
    let home = app.content.viewer.flight().is_none() && app.loading.is_none();
    let slide = &mut app.desktop.slide;
    let shape = slide.follow(place, edge, window.left(), ui.ctx());
    if home && place != Place::Library {
        slide.forget();
    }
    if slide.is_moving() {
        between(app, window, shape, ui);
    } else {
        there(app, window, place, edge, ui);
    }
    // Over both, which slide under it
    if !cfg!(target_os = "macos") {
        let mut bar = self::bar(window.left() + f32::from(PANEL_GAP), window, ui);
        let flight = app.content.viewer.flight().cloned();
        app_menu(app, &mut bar, flight.as_deref());
    }
    let beside = app.has_library() && !app.shows_library();
    if app.desktop.escape.pressed(ui.ctx()) && beside {
        app.library_actions(vec![Action::ShowLibrary]);
    }
}

/// Once nothing slides
fn there(app: &mut ViewerApp, window: Rect, place: Place, edge: f32, ui: &mut Ui) {
    match place {
        Place::Library => library(app, window, None, ui),
        Place::Column => {
            let (left, right) = window.split_left_right_at_x(edge);
            library(app, left, Some(app.beside_id().as_deref()), ui);
            flight(app, right, window, 0.0, ui);
            self::edge(app, window, edge, ui);
        }
        Place::Flight => flight(app, window, window, 1.0, ui),
    }
}

/// The flight coming over the library, or going, while the library folds or unfolds under it
fn between(app: &mut ViewerApp, window: Rect, shape: Shape, ui: &mut Ui) {
    let (edge, look) = (shape.edge, look(app));
    let open = app.beside_id();
    if shape.open < 1.0 {
        ui.painter().rect_filled(window, 0, theme::bg());
        let ui = &mut pane(ui, window.with_max_x(edge), "library");
        let mut bar = self::bar(menu_end(app, window, ui), window, ui);
        // The search is only over the whole library
        let (gone, _) = faded(shape.fold);
        if gone > 0.0 {
            bar.multiply_opacity(gone);
            app.libraries.bar(&mut bar);
        }
        let under = window.with_min_y(window.top() + BAR_HEIGHT);
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("under").max_rect(under));
        let at = (shape.fold, edge);
        let actions =
            crate::library::folding(&mut app.libraries, look, at, open.as_deref(), &mut ui);
        app.library_actions(actions);
    } else {
        // In its column, out of the window with the edge
        let column = app.libraries.kept.widths.beside(window.width());
        let place = window.with_max_x(edge).with_min_x(edge - column);
        library(app, place, Some(open.as_deref()), ui);
    }
    // As wide on its way as it is when it is there
    let width = match shape.open < 1.0 {
        true => window.right() - app.desktop.slide.opened(),
        false => window.right() - edge,
    };
    let place = Rect::from_min_size(
        egui::pos2(edge, window.top()),
        Vec2::new(width, window.height()),
    );
    // The way back in the flight's bar, that comes as the library goes out
    let column = app.libraries.kept.widths.beside(window.width());
    let back = match shape.open < 1.0 {
        true => f32::from(u8::from(app.desktop.slide.is_alone(window.left()))),
        false => (1.0 - (edge - window.left()) / column).clamp(0.0, 1.0),
    };
    flight(app, place, window, back, ui);
    let seen = place.intersect(window);
    let card = match shape.open < 1.0 {
        true => app.libraries.card_width(window.width()),
        false => 0.0,
    };
    let (gone, _) = faded(shape.open);
    if card > 0.0 && gone > 0.0 {
        let place = place.with_max_x(edge + card);
        let builder = egui::UiBuilder::new().id_salt("card").max_rect(place);
        let mut ui = ui.new_child(builder);
        ui.set_clip_rect(seen);
        crate::library::card(&mut app.libraries, look, gone, &mut ui);
    }
}

/// Escape, that closes the flight when it has nothing else to end
#[derive(Default)]
struct Escape {
    /// Something was open, dragged or typed in at the end of the last frame: it ends first
    held: bool,
}

impl Escape {
    /// Called at the end of each frame
    fn pressed(&mut self, ctx: &egui::Context) -> bool {
        let pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let held = ctx.memory(|m| m.focused().is_some() || m.top_modal_layer().is_some())
            || egui::Popup::is_any_open(ctx)
            || ctx.dragged_id().is_some();
        let before = std::mem::replace(&mut self.held, held);
        pressed && !before
    }
}

/// A place of the window, that nothing in it goes out of
fn pane(ui: &mut Ui, rect: Rect, name: &str) -> Ui {
    let mut pane = ui.new_child(egui::UiBuilder::new().id_salt(name).max_rect(rect));
    pane.set_clip_rect(rect.intersect(ui.clip_rect()));
    pane
}

/// The bar at the top of a pane, what is in it from `left` on
fn bar(left: f32, pane: Rect, ui: &mut Ui) -> Ui {
    let bar = pane.with_max_y(pane.top() + BAR_HEIGHT);
    let bar = bar.shrink2(Vec2::new(f32::from(PANEL_GAP), 0.0));
    let layout = Layout::left_to_right(Align::Center);
    let builder = egui::UiBuilder::new().id_salt("bar").layout(layout);
    let mut ui = ui.new_child(builder.max_rect(bar));
    ui.add_space((left - bar.left()).max(0.0));
    ui
}

/// Where the app's menu ends at the left of the window, or the system's window buttons on macOS,
/// where the menu bar names the app and has its menu
fn menu_end(app: &ViewerApp, window: Rect, ui: &Ui) -> f32 {
    let gap = f32::from(PANEL_GAP);
    let width = match cfg!(target_os = "macos") {
        true => app.title_bar.buttons.max(gap),
        false => gap + app_menu_size(app, ui).x,
    };
    window.left() + width
}

/// The library, whole, or folded beside the flight `open`
fn library(app: &mut ViewerApp, rect: Rect, folded: Option<Option<&str>>, ui: &mut Ui) {
    ui.painter().rect_filled(rect, 0, theme::bg());
    let look = look(app);
    let ui = &mut pane(ui, rect, "library");
    if folded.is_none() {
        let mut bar = bar(menu_end(app, rect, ui), rect, ui);
        app.libraries.bar(&mut bar);
    }
    let under = rect.with_min_y(rect.top() + BAR_HEIGHT);
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("under").max_rect(under));
    let actions = match folded {
        None => crate::library::ui(&mut app.libraries, look, &mut ui),
        Some(open) => crate::library::folded(&mut app.libraries, look, open, &mut ui),
    };
    app.library_actions(actions);
}

/// The edge between the library folded and the flight: far to the right, it closes the flight
fn edge(app: &mut ViewerApp, window: Rect, x: f32, ui: &mut Ui) {
    use crate::library::{Part, Widths};

    let (pressed, pointer) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.latest_pos()));
    if pressed {
        app.desktop.widths = app.libraries.kept.widths;
    }
    let caught = Rect::from_x_y_ranges(x - 3.0..=x + 3.0, window.y_range());
    let width = |x: f32| x - window.left();
    if !(app.libraries.kept.widths).edge(Part::Beside, caught, width, ui) {
        return;
    }
    let past = window.left() + Widths::unfolds_at(window.width());
    let action = match pointer.is_some_and(|at| at.x > past) {
        true => {
            app.libraries.kept.widths = app.desktop.widths;
            Action::ShowLibrary
        }
        false => Action::KeepWidths,
    };
    app.library_actions(vec![action]);
}

/// The flight: its bar, its tabs, their panels, and the timeline. `back` is how much of the way back
/// to the library is in its bar, from 0 to 1.
fn flight(app: &mut ViewerApp, rect: Rect, window: Rect, back: f32, ui: &mut Ui) {
    let chrome = Frame::new().fill(theme::chrome());
    let line = Stroke::new(1.0, theme::line());
    // Not the one before, when another comes from the library
    let open = app.content.viewer.flight().is_some() && !app.comes_from_library();
    let gap = PANEL_GAP;
    ui.painter().rect_filled(rect, 0, theme::chrome());
    let ui = &mut pane(ui, rect, "flight");
    flight_bar(app, rect, window, back, ui);
    let under = rect.with_min_y(rect.top() + BAR_HEIGHT);
    let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("under").max_rect(under));
    // The timeline once a flight is open: before, it would play nothing
    if open {
        egui::Panel::bottom("timeline")
            .frame(chrome.inner_margin(Margin::symmetric(gap, 8)))
            .show_separator_line(false)
            .show(ui, |ui| app.content.viewer.timeline(ui));
        // The tabs are the workspace's, apart from the flight's bar over them
        ui.painter().hline(rect.x_range(), under.top() - 0.5, line);
        egui::Panel::top("tabs")
            .frame(chrome.inner_margin(Margin::symmetric(gap, 0)))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(tabs::BAR_HEIGHT);
                    if app.has_library() {
                        let action = crate::library::column_button(&app.libraries, ui);
                        app.library_actions(action.into_iter().collect());
                    }
                    tab_bar(app, ui);
                });
            });
    }
    let bottom = if open { 0 } else { gap };
    egui::CentralPanel::no_frame()
        .frame(chrome.inner_margin(Margin {
            left: gap,
            right: gap,
            top: 0,
            bottom,
        }))
        .show(ui, |ui| {
            Frame::new()
                .fill(theme::bg())
                .stroke(line)
                .corner_radius(CornerRadius::same(theme::PANEL_RADIUS))
                .inner_margin(0)
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    if open {
                        docking::ui(ui, &mut app.content, &mut app.desktop.resizing);
                        // The next flight being opened, over the open one's panels
                        if let Some(loading) = &app.loading {
                            let opacity = crate::loading::opacity(ui.ctx(), loading);
                            if opacity > 0.0 {
                                crate::loading::top_line(ui.ctx(), ui.min_rect(), opacity);
                            }
                        }
                    } else if app.comes_from_library() {
                        crate::home::first_loading(app, ui);
                    } else if app.libraries.served_by().is_some() {
                        let action = crate::library::nothing(&app.libraries, ui);
                        app.library_actions(action.into_iter().collect());
                    } else {
                        crate::home::ui(app, ui);
                    }
                });
        });
    if rect.left() > window.left() {
        ui.painter().vline(rect.left(), rect.y_range(), line);
    }
}

/// How the values of the flights are written
fn look(app: &ViewerApp) -> crate::library::Look {
    let settings = app.content.viewer.settings();
    crate::library::Look {
        units: settings.units,
        hide_serials: settings.hide_serials,
    }
}

/// The tabs of the open workspace: the main navigation
fn tab_bar(app: &mut ViewerApp, ui: &mut Ui) {
    let max_width = ui.available_width();
    let content = &mut app.content;
    let closed = tabs::bar(
        ui,
        &mut content.workspaces,
        &mut app.desktop.tabs,
        max_width,
    );
    if let Some(closed) = closed {
        let message = format!("The tab {} was closed.", closed.name);
        content.toast_undo(message, closed.step);
    }
}

/// The height of the bar at the top of the window
pub const BAR_HEIGHT: f32 = 40.0;

/// Between the groups of that of the flight
const BAR_GAP: f32 = 12.0;

/// Over the flight: what it is, then at the right how it is shown and what runs now
fn flight_bar(app: &mut ViewerApp, rect: Rect, window: Rect, back: f32, ui: &mut Ui) {
    let flight = app.content.viewer.flight().cloned();
    let flight = flight.filter(|_| !app.comes_from_library());
    let left = menu_end(app, window, ui).max(rect.left());
    let ui = &mut bar(left, rect, ui);
    if app.has_library() {
        // Apart from the app's menu
        if !cfg!(target_os = "macos") {
            ui.add_space(BAR_GAP * back);
        }
        let action = crate::library::title_button(&app.libraries, back, ui);
        app.library_actions(action.into_iter().collect());
    }
    let left = ui.cursor().left() + 8.0;
    let right = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if flight.is_some() {
            let action = workspace_menu::button(ui, &app.content.workspaces);
            if let Some(action) = action {
                app.workspace_action(action);
            }
        }
        if let Some(activity) = &app.activity {
            ui.add_space(BAR_GAP);
            // A throttled indicator: egui's spinner would repaint every frame
            let time = ui.input(|i| i.time);
            let dots = ".".repeat((time * 3.0) as usize % 3 + 1);
            ui.label(
                egui::RichText::new(format!("{activity}{dots:<3}"))
                    .font(theme::mono(12.0))
                    .color(theme::ink_3()),
            );
            ui.ctx().request_repaint_after_secs(1.0 / 3.0);
        }
        ui.cursor().right()
    });
    let Some(flight) = &flight else {
        return;
    };
    let room = right.inner - BAR_GAP - left;
    if room <= 0.0 {
        return;
    }
    let y = rect.top() + (BAR_HEIGHT - widgets::COMPACT_HEIGHT) / 2.0;
    let size = Vec2::new(room, widgets::COMPACT_HEIGHT);
    let place = Rect::from_min_size(egui::pos2(left, y), size);
    // The next flight being opened, in the place of the open one's title
    let loading = app
        .loading
        .clone()
        .map(|loading| (crate::loading::opacity(ui.ctx(), &loading), loading))
        .filter(|(opacity, _)| *opacity > 0.0);
    match loading {
        Some((opacity, loading)) => {
            let layout = Layout::top_down(Align::Min);
            let builder = egui::UiBuilder::new().max_rect(place).layout(layout);
            let mut child = ui.new_child(builder);
            if crate::loading::pill(&mut child, &loading, opacity) {
                app.cancel_loading();
            }
        }
        None => {
            let name = app.title(flight);
            flight_title(ui, place, name, flight);
        }
    }
}

// The parts of the app's menu
const PAD: f32 = 6.0;
const MARK: f32 = 22.0;
const CHEVRON: f32 = 7.0;

fn app_name(app: &ViewerApp, ui: &Ui) -> std::sync::Arc<egui::Galley> {
    /// Longer, the name of a server is cut
    const MOST: f32 = 220.0;
    let (name, font) = (app.called().to_owned(), theme::semibold(13.0));
    let mut job = egui::text::LayoutJob::simple_singleline(name, font, theme::ink());
    job.wrap = egui::text::TextWrapping::truncate_at_width(MOST);
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

fn app_menu_size(app: &ViewerApp, ui: &Ui) -> Vec2 {
    let width = PAD + MARK + 6.0 + app_name(app, ui).size().x + 7.0 + CHEVRON + PAD;
    Vec2::new(width, widgets::COMPACT_HEIGHT)
}

/// The app's mark and its name, or that of its server, and under them its menu: open a log, export the open one, the
/// settings, about the app. Not on macOS, where the menu bar has them.
fn app_menu(app: &mut ViewerApp, ui: &mut Ui, flight: Option<&Flight>) {
    let name = app_name(app, ui);
    let (rect, response) = ui.allocate_exact_size(app_menu_size(app, ui), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Menu"));
    let popup = ui.make_persistent_id("app_menu");
    let open = egui::Popup::is_id_open(ui.ctx(), popup);
    let painter = ui.painter();
    if response.hovered() || open {
        painter.rect_filled(
            rect,
            CornerRadius::same(theme::CONTROL_RADIUS),
            theme::wash_hover(),
        );
    }
    let mark = Rect::from_center_size(
        egui::pos2(rect.left() + PAD + MARK / 2.0, rect.center().y),
        Vec2::splat(MARK),
    );
    crate::logo::paint(painter, mark, theme::ink());
    let mut x = mark.right() + 6.0;
    let top = rect.center().y - name.size().y / 2.0;
    let width = name.size().x;
    painter.galley(egui::pos2(x, top), name, theme::ink());
    x += width + 7.0;
    widgets::chevron(
        painter,
        egui::pos2(x + CHEVRON / 2.0, rect.center().y + 1.0),
        theme::ink_3(),
    );
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Menu");

    let open_keys = dronerefly_flight_views::internal::shortcut_keys(ui.ctx(), &crate::app::OPEN);
    let settings_keys =
        dronerefly_flight_views::internal::shortcut_keys(ui.ctx(), &crate::app::SETTINGS);
    let mut action = None;
    egui::Popup::menu(&response)
        .id(popup)
        .gap(2.0)
        .width(200.0)
        .align(egui::RectAlign::BOTTOM_START)
        .frame(widgets::popup_frame())
        .show(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
            let opens = app.libraries.refuses_logs().is_none();
            let (icon, label) = match app.libraries.served_by() {
                Some(_) => (Icon::Import, "Import…"),
                None => (Icon::Open, "Open…"),
            };
            if opens && controls::menu_shortcut_row(ui, Some(icon), label, &open_keys).clicked() {
                action = Some(MenuAction::Open);
            }
            #[cfg(target_arch = "wasm32")]
            if app.libraries.served_by().is_none() {
                let keys = dronerefly_flight_views::internal::shortcut_keys(
                    ui.ctx(),
                    &crate::app::OPEN_URL,
                );
                if controls::menu_shortcut_row(ui, Some(Icon::Globe), "Open from URL…", &keys)
                    .clicked()
                {
                    action = Some(MenuAction::OpenUrl);
                }
            }
            if flight.is_some() {
                let chosen = widgets::submenu_row(ui, Some(Icon::Export), "Export", |ui| {
                    ui.set_width(280.0);
                    let row = |ui: &mut Ui, label: &str, detail: &str| {
                        widgets::menu_row(ui, None, label, Some(detail), false).clicked()
                    };
                    if row(ui, "Original log", "As it was imported") {
                        return Some(MenuAction::ExportLog);
                    }
                    widgets::menu_separator(ui);
                    let mut formats = Format::ALL.into_iter();
                    let format = formats.find(|format| row(ui, format.title(), format.detail()));
                    format.map(MenuAction::Export)
                });
                if let Some(chosen) = chosen.flatten() {
                    action = Some(chosen);
                }
            }
            if opens || flight.is_some() {
                widgets::menu_separator(ui);
            }
            if controls::menu_shortcut_row(ui, Some(Icon::Settings), "Settings…", &settings_keys)
                .clicked()
            {
                action = Some(MenuAction::Settings);
            }
            // The server the page came from, which the menu is named after
            if let Some(own) = app.libraries.own_server() {
                widgets::menu_separator(ui);
                let pages = [
                    ("Manage the server…", &own.manage),
                    ("My account…", &own.page),
                ];
                for (label, page) in pages {
                    let Some(page) = page else {
                        continue;
                    };
                    if widgets::menu_row(ui, Some(Icon::External), label, None, false).clicked() {
                        action = Some(MenuAction::Server(ServerAction::Page(page.clone())));
                    }
                }
                if widgets::menu_row(ui, Some(Icon::Close), "Sign out", None, false).clicked() {
                    action = Some(MenuAction::Server(ServerAction::SignOutOfOwn));
                }
            }
            widgets::menu_separator(ui);
            let about = format!("About {}", crate::NAME);
            if widgets::menu_row(ui, Some(Icon::Info), &about, None, false).clicked() {
                action = Some(MenuAction::About);
            }
            if action.is_some() {
                ui.close();
            }
        });
    match action {
        Some(MenuAction::Open) => app.pick(),
        #[cfg(target_arch = "wasm32")]
        Some(MenuAction::OpenUrl) => app.open_url.show(),
        Some(MenuAction::ExportLog) => app.export_log(),
        Some(MenuAction::Export(format)) => app.export(format),
        Some(MenuAction::Settings) => app.open_settings(),
        Some(MenuAction::Server(action)) => app.library_actions(vec![action.into()]),
        Some(MenuAction::About) => app.about.open = true,
        None => {}
    }
}

/// What the app's menu was asked
enum MenuAction {
    About,
    Open,
    #[cfg(target_arch = "wasm32")]
    OpenUrl,
    ExportLog,
    Export(Format),
    Settings,
    /// Of the server the app came from
    Server(ServerAction),
}

/// The open flight's name, then its date, from the left of `rect` on: the date goes first where they
/// don't fit, then the name is cut
fn flight_title(ui: &mut Ui, rect: Rect, name: String, flight: &Flight) {
    const GAP: f32 = 10.0;
    let size = |text: &str, font: egui::FontId| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font, theme::ink())
            .size()
    };
    let (name_font, date_font) = (theme::semibold(14.0), theme::body(13.0));
    let name_size = size(&name, name_font.clone());
    let date = flight
        .summary
        .start
        .map(|start| {
            let start = flight.meta.local_time(start).strftime("%Y-%m-%d %H:%M");
            let date = format!("{start} {}", flight.meta.zone());
            let size = size(&date, date_font.clone());
            (date, size)
        })
        .filter(|(_, size)| name_size.x + GAP + size.x <= rect.width());
    let mut label = |x: f32, size: Vec2, text: String, font: egui::FontId, color| {
        let at = egui::pos2(x, rect.center().y - size.y / 2.0);
        // A little wider than its text, which would be cut for a fraction of a point
        let width = (size.x + 1.0).min(rect.right() - x);
        let place = Rect::from_min_size(at, Vec2::new(width, size.y));
        let text = egui::RichText::new(text).font(font).color(color);
        ui.put(place, egui::Label::new(text).selectable(false).truncate());
    };
    label(rect.left(), name_size, name, name_font, theme::ink());
    if let Some((date, size)) = date {
        let x = rect.left() + name_size.x + GAP;
        label(x, size, date, date_font, theme::ink_3());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_ends_what_is_typed_before_it_closes_the_flight() {
        let ctx = egui::Context::default();
        let mut escape = Escape::default();
        let mut text = String::new();
        let mut frame = |focus: bool, press: bool| {
            let mut events = Vec::new();
            if press {
                events.push(egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut pressed = false;
            let mut output = ctx.run_ui(input, |ui| {
                let field = ui.text_edit_singleline(&mut text);
                if focus {
                    field.request_focus();
                }
                pressed = escape.pressed(ui.ctx());
            });
            output.textures_delta.clear();
            pressed
        };
        frame(true, false);
        assert!(!frame(false, true));
        assert!(!frame(false, false));
        assert!(frame(false, true));
    }
}
