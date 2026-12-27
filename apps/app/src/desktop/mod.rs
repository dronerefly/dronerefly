//! The app in a window wide enough for panels side by side, on a computer: the top bar with the
//! app's menu, the flight's title and the menu of the workspaces, the bar of the tabs under it, the
//! panels of the open one, and the timeline at the bottom. [`crate::phone`] is its counterpart.

mod catalog;
mod docking;
mod tabs;
mod workspace_menu;

use dronerefly_flight_log::Format;
use dronerefly_flight_views::internal::{icons::Icon, theme, widgets};
use dronerefly_model::Flight;
use egui::{Align, CornerRadius, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, Vec2};

use crate::app::ViewerApp;
use crate::controls;

/// Points between the panels, and from the edges of the window
const PANEL_GAP: i8 = 8;

/// What goes on in it, between frames
#[derive(Default)]
pub struct Desktop {
    /// In the bar of the tabs
    tabs: tabs::Bar,
    /// An edge between panels is being dragged
    resizing: bool,
}

/// The app in a window wide enough for panels side by side
pub fn ui(app: &mut ViewerApp, ui: &mut Ui) {
    let chrome = Frame::new().fill(theme::chrome());
    let top = egui::Panel::top("top_bar")
        .frame(chrome.inner_margin(Margin::symmetric(PANEL_GAP, 0)))
        .show_separator_line(false)
        .show(ui, |ui| top_bar(app, ui));
    #[cfg(not(target_arch = "wasm32"))]
    if app.shows_library() {
        return library(app, chrome, ui);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let mut beside = None;
    #[cfg(not(target_arch = "wasm32"))]
    if app.libraries.any() && app.libraries.kept.sidebar {
        let room = ui.available_width();
        let margins = Margin {
            left: PANEL_GAP,
            right: 0,
            // As far down as the tabs beside it
            top: match app.content.viewer.flight() {
                Some(_) => tabs::MARGIN,
                None => 0,
            },
            bottom: PANEL_GAP,
        };
        let shown = egui::Panel::left("library_sidebar")
            .frame(chrome.inner_margin(margins))
            .exact_size(app.libraries.kept.widths.beside(room))
            .show_separator_line(false)
            .show(ui, |ui| {
                let (look, open) = (look(app), app.beside().map(|origin| origin.id.clone()));
                let open = open.as_deref();
                let actions = crate::library::sidebar(&mut app.libraries, look, open, ui);
                app.library_actions(actions);
            });
        beside = Some(shown.response.rect);
    }
    // The timeline once a flight is open: before, it would play nothing
    let open = app.content.viewer.flight().is_some();
    if open {
        egui::Panel::bottom("timeline")
            .frame(chrome.inner_margin(Margin::symmetric(PANEL_GAP, 8)))
            .show_separator_line(false)
            .show(ui, |ui| app.content.viewer.timeline(ui));
    }
    let gap = PANEL_GAP;
    if open {
        // The tabs are the workspace's, apart from the window's bar over them
        let bar = top.response.rect;
        let line = Stroke::new(1.0, theme::line());
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, line);
        egui::Panel::top("tabs")
            .frame(chrome.inner_margin(Margin::symmetric(gap, 0)))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(tabs::BAR_HEIGHT);
                    #[cfg(not(target_arch = "wasm32"))]
                    if app.libraries.any() && !app.libraries.kept.sidebar {
                        let action = crate::library::back_button(ui);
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
                .stroke(Stroke::new(1.0, theme::line()))
                .corner_radius(CornerRadius::same(theme::PANEL_RADIUS))
                .inner_margin(0)
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    if app.content.viewer.flight().is_some() {
                        docking::ui(ui, &mut app.content, &mut app.desktop.resizing);
                        // The next flight being opened, over the open one's panels
                        if let Some(loading) = &app.loading {
                            let opacity = crate::loading::opacity(ui.ctx(), loading);
                            if opacity > 0.0 {
                                crate::loading::top_line(ui.ctx(), ui.min_rect(), opacity);
                            }
                        }
                    } else {
                        crate::home::ui(app, ui);
                    }
                });
        });
    // In the gap between the two, over what was drawn
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(beside) = beside {
        let caught = beside.right()..=beside.right() + f32::from(PANEL_GAP);
        let caught = egui::Rect::from_x_y_ranges(caught, beside.y_range());
        let half = f32::from(PANEL_GAP) / 2.0;
        let width = |x: f32| x - half - beside.left();
        let widths = &mut app.libraries.kept.widths;
        if widths.edge(crate::library::Part::Beside, caught, width, ui) {
            app.library_actions(vec![crate::library::Action::KeepWidths]);
        }
    }
}

/// The library, in the place of the flight
#[cfg(not(target_arch = "wasm32"))]
fn library(app: &mut ViewerApp, chrome: Frame, ui: &mut Ui) {
    let margins = Margin {
        left: PANEL_GAP,
        right: PANEL_GAP,
        top: 0,
        bottom: PANEL_GAP,
    };
    let look = look(app);
    egui::CentralPanel::no_frame()
        .frame(chrome.inner_margin(margins))
        .show(ui, |ui| {
            Frame::new()
                .fill(theme::bg())
                .stroke(Stroke::new(1.0, theme::line()))
                .corner_radius(CornerRadius::same(theme::PANEL_RADIUS))
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    let actions = crate::library::ui(&mut app.libraries, look, ui);
                    app.library_actions(actions);
                });
        });
}

/// How the values of the flights are written
#[cfg(not(target_arch = "wasm32"))]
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

/// The height of the top bar
pub const BAR_HEIGHT: f32 = 40.0;

/// Between the groups of the top bar
const BAR_GAP: f32 = 12.0;

fn top_bar(app: &mut ViewerApp, ui: &mut Ui) {
    let flight = app.content.viewer.flight().cloned();
    // The whole bar, its margins included, is the window's title bar
    let bar = ui.max_rect().expand2(Vec2::new(f32::from(PANEL_GAP), 0.0));
    let empty = crate::platform::window::title_bar(ui, bar);
    app.title_bar.over_control = crate::platform::window::over_control(ui, &empty);
    ui.horizontal(|ui| {
        ui.set_height(BAR_HEIGHT);
        // After the system's window buttons, the app's menu: its mark and its name. On macOS
        // the menu bar names the app and has its menu
        let buttons = app.title_bar.buttons;
        if buttons > 0.0 {
            ui.add_space(buttons - f32::from(PANEL_GAP));
        }
        if !cfg!(target_os = "macos") {
            app_menu(app, ui, flight.as_deref());
        }
        #[cfg(not(target_arch = "wasm32"))]
        if app.shows_library() {
            return app.libraries.bar(ui, bar.center());
        }
        #[cfg(not(target_arch = "wasm32"))]
        if app.libraries.any() {
            let shown = app.libraries.kept.sidebar;
            let action = crate::library::sidebar_button(shown, ui);
            app.library_actions(action.into_iter().collect());
        }
        let left = ui.cursor().left();
        // How the flight is shown, on the right, and what runs now beside it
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
        // What the content is about, at the middle of the window, in what room is left there
        let Some(flight) = &flight else {
            return;
        };
        let center = bar.center();
        let room = (center.x - left).min(right.inner - center.x) - BAR_GAP;
        if room <= 0.0 {
            return;
        }
        let middle = Rect::from_center_size(center, Vec2::new(2.0 * room, widgets::COMPACT_HEIGHT));
        // The next flight being opened, in the place of the open one's title
        let loading = app
            .loading
            .clone()
            .map(|loading| (crate::loading::opacity(ui.ctx(), &loading), loading))
            .filter(|(opacity, _)| *opacity > 0.0);
        match loading {
            Some((opacity, loading)) => {
                let layout = Layout::top_down(Align::Center);
                let builder = egui::UiBuilder::new().max_rect(middle).layout(layout);
                let mut child = ui.new_child(builder);
                if crate::loading::pill(&mut child, &loading, opacity) {
                    app.cancel_loading();
                }
            }
            None => {
                let name = app.title(flight);
                flight_title(ui, middle, name, flight);
            }
        }
    });
}

/// The app's mark and its name, and under them its menu: open a log, export the open one, the
/// settings, about the app. Not on macOS, where the menu bar has them.
fn app_menu(app: &mut ViewerApp, ui: &mut Ui, flight: Option<&Flight>) {
    const PAD: f32 = 6.0;
    const MARK: f32 = 22.0;
    const CHEVRON: f32 = 7.0;
    let name =
        ui.painter()
            .layout_no_wrap(crate::NAME.to_owned(), theme::semibold(13.0), theme::ink());
    let size = Vec2::new(
        PAD + MARK + 6.0 + name.size().x + 7.0 + CHEVRON + PAD,
        widgets::COMPACT_HEIGHT,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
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
            if controls::menu_shortcut_row(ui, Some(Icon::Open), "Open…", &open_keys).clicked() {
                action = Some(MenuAction::Open);
            }
            #[cfg(target_arch = "wasm32")]
            {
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
                    // On the web, the user has just given it
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        if row(ui, "Original log", "As it was imported") {
                            return Some(MenuAction::ExportLog);
                        }
                        widgets::menu_separator(ui);
                    }
                    let mut formats = Format::ALL.into_iter();
                    let format = formats.find(|format| row(ui, format.title(), format.detail()));
                    format.map(MenuAction::Export)
                });
                if let Some(chosen) = chosen.flatten() {
                    action = Some(chosen);
                }
            }
            widgets::menu_separator(ui);
            if controls::menu_shortcut_row(ui, Some(Icon::Settings), "Settings…", &settings_keys)
                .clicked()
            {
                action = Some(MenuAction::Settings);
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
        #[cfg(not(target_arch = "wasm32"))]
        Some(MenuAction::ExportLog) => app.export_log(),
        Some(MenuAction::Export(format)) => app.export(format),
        Some(MenuAction::Settings) => app.open_settings(),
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
    #[cfg(not(target_arch = "wasm32"))]
    ExportLog,
    Export(Format),
    Settings,
}

/// The open flight's name, then its date, at the middle of `rect`: the date goes first where they
/// don't fit, then the name
fn flight_title(ui: &mut Ui, rect: Rect, name: String, flight: &Flight) {
    const GAP: f32 = 10.0;
    let size = |text: &str, font: egui::FontId| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font, theme::ink())
            .size()
    };
    let (name_font, date_font) = (theme::semibold(14.0), theme::body(13.0));
    let name_size = size(&name, name_font.clone());
    if name_size.x > rect.width() {
        return;
    }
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
    let width = name_size.x + date.as_ref().map_or(0.0, |(_, size)| GAP + size.x);
    let left = rect.center().x - width / 2.0;
    let mut label = |x: f32, size: egui::Vec2, text: String, font: egui::FontId, color| {
        let at = egui::pos2(x, rect.center().y - size.y / 2.0);
        // A little wider than its text, which would wrap for a fraction of a point
        let place = Rect::from_min_size(at, size + egui::vec2(1.0, 0.0));
        let text = egui::RichText::new(text).font(font).color(color);
        ui.put(place, egui::Label::new(text).selectable(false).extend());
    };
    label(left, name_size, name, name_font, theme::ink());
    if let Some((date, size)) = date {
        let x = left + name_size.x + GAP;
        label(x, size, date, date_font, theme::ink_3());
    }
}
