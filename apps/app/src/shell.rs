//! The frame of the app around the viewer: the top bar with the app's menu, the flight's title and
//! the menu of the workspaces, the bar of the tabs under it, the inset content
//! with the viewer's panels or the empty state, the viewer's timeline at the bottom, and what
//! floats over them (the settings, the about window, the drop target).

use dronerefly_convert::Format;
use dronerefly_model::FlightLog;
use dronerefly_viewer::theme;
use dronerefly_viewer::ui::icons::Icon;
use dronerefly_viewer::ui::widgets::{self, Kind};
use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Order, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};

use crate::app::ViewerApp;
use crate::settings::Page;

pub fn ui(app: &mut ViewerApp, ui: &mut Ui) {
    let chrome = Frame::new().fill(theme::chrome());
    let top = egui::Panel::top("top_bar")
        .frame(chrome.inner_margin(Margin::symmetric(theme::PANEL_GAP, 0)))
        .show_separator_line(false)
        .show(ui, |ui| top_bar(app, ui));
    // The timeline once a flight is open: before, it would play nothing
    let open = app.content.viewer.session.flight().is_some();
    if open {
        egui::Panel::bottom("timeline")
            .frame(chrome.inner_margin(Margin::symmetric(theme::PANEL_GAP, 8)))
            .show_separator_line(false)
            .show(ui, |ui| app.content.viewer.timeline(ui));
    }
    let gap = theme::PANEL_GAP;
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
                    ui.set_height(crate::tabs::BAR_HEIGHT);
                    app.content.tab_bar(ui);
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
                    if app.content.viewer.session.flight().is_some() {
                        app.content.panels(ui);
                        // The next flight being opened, over the open one's panels
                        if let Some(loading) = &app.loading {
                            let opacity = crate::loading::opacity(ui.ctx(), loading);
                            if opacity > 0.0 {
                                crate::loading::top_line(ui.ctx(), ui.min_rect(), opacity);
                            }
                        }
                    } else {
                        empty_state(app, ui);
                    }
                });
        });
    let busy = app.is_busy();
    let before = app.content.viewer.settings().clone();
    let (mut units, mut choice) = (before.units, before.theme);
    let mut projection = before.map.projection;
    let (mut hints, mut hide_serials) = (before.hints, before.hide_serials);
    let mut stick_mode = before.stick_mode;
    let values = crate::settings::Values {
        key: &app.key,
        units: &mut units,
        theme: &mut choice,
        projection: &mut projection,
        hints: &mut hints,
        hide_serials: &mut hide_serials,
        stick_mode: &mut stick_mode,
        busy,
    };
    let action = crate::settings::ui(&mut app.settings, values, ui.ctx());
    let viewer = &mut app.content.viewer;
    if units != before.units {
        viewer.set_units(units);
    }
    if choice != before.theme {
        viewer.set_theme(choice);
    }
    if projection != before.map.projection {
        viewer.set_map_projection(projection);
    }
    if hints != before.hints {
        viewer.set_hints(hints);
    }
    if hide_serials != before.hide_serials {
        viewer.set_hide_serials(hide_serials);
    }
    if stick_mode != before.stick_mode {
        viewer.set_stick_mode(stick_mode);
    }
    if let Some(action) = action {
        app.settings_action(action);
    }
    crate::about::ui(&mut app.about, &app.renderer, ui.ctx());
    if let Some(reason) = &app.key_needed {
        match crate::key_needed::ui(reason.as_deref(), ui.ctx()) {
            Some(crate::key_needed::Answer::Settings) => {
                app.key_needed = None;
                app.settings.page = Page::Key;
                app.open_settings();
            }
            Some(crate::key_needed::Answer::Cancel) => app.cancel_waiting(),
            None => {}
        }
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(link) = app.open_url.ui(ui.ctx()) {
        app.open_link(link);
    }
    if let Some(why) = &app.open_failed {
        if crate::open_failed::ui(why, ui.ctx()) {
            app.open_failed = None;
        }
    }
    app.content.name_workspace(ui.ctx());
    drop_target(ui);
    app.content.toasts(ui);
}

/// The height of the top bar
pub const BAR_HEIGHT: f32 = 40.0;

/// Between the groups of the top bar
const BAR_GAP: f32 = 12.0;

fn top_bar(app: &mut ViewerApp, ui: &mut Ui) {
    let flight = app.content.viewer.session.flight().cloned();
    // The whole bar, its margins included, is the window's title bar
    let bar = ui
        .max_rect()
        .expand2(Vec2::new(f32::from(theme::PANEL_GAP), 0.0));
    let empty = crate::window::title_bar(ui, bar);
    app.title_bar.over_control = crate::window::over_control(ui, &empty);
    ui.horizontal(|ui| {
        ui.set_height(BAR_HEIGHT);
        // After the system's window buttons, the app's menu: its mark and its name. On macOS
        // the menu bar names the app and has its menu
        let buttons = app.title_bar.buttons;
        if buttons > 0.0 {
            ui.add_space(buttons - f32::from(theme::PANEL_GAP));
        }
        if !cfg!(target_os = "macos") {
            app_menu(app, ui, flight.as_deref());
        }
        let left = ui.cursor().left();
        // How the flight is shown, on the right, and what runs now beside it
        let right = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if flight.is_some() {
                let action = crate::workspace_menu::button(ui, &app.content.workspaces);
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
            None => crate::content::flight_title(ui, middle, flight),
        }
    });
}

/// The app's mark and its name, and under them its menu: open a log, export the open one, the
/// settings, about the app. Not on macOS, where the menu bar has them.
fn app_menu(app: &mut ViewerApp, ui: &mut Ui, flight: Option<&FlightLog>) {
    const PAD: f32 = 6.0;
    const MARK: f32 = 22.0;
    const CHEVRON: f32 = 7.0;
    /// On the web, the whole name, as on the site it is opened from
    const NAME: &str = if cfg!(target_arch = "wasm32") {
        "DroneRefly"
    } else {
        crate::TITLE
    };
    let name = ui
        .painter()
        .layout_no_wrap(NAME.to_owned(), theme::semibold(13.0), theme::ink());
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

    let open_keys = dronerefly_viewer::shortcut_keys(ui.ctx(), &crate::app::OPEN);
    let settings_keys = dronerefly_viewer::shortcut_keys(ui.ctx(), &crate::app::SETTINGS);
    let mut action = None;
    egui::Popup::menu(&response)
        .id(popup)
        .gap(2.0)
        .width(200.0)
        .align(egui::RectAlign::BOTTOM_START)
        .frame(widgets::popup_frame())
        .show(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
            if widgets::menu_shortcut_row(ui, Some(Icon::Open), "Open…", &open_keys).clicked() {
                action = Some(MenuAction::Open);
            }
            #[cfg(target_arch = "wasm32")]
            {
                let keys = dronerefly_viewer::shortcut_keys(ui.ctx(), &crate::app::OPEN_URL);
                if widgets::menu_shortcut_row(ui, Some(Icon::Globe), "Open from URL…", &keys)
                    .clicked()
                {
                    action = Some(MenuAction::OpenUrl);
                }
            }
            if flight.is_some() {
                let chosen = widgets::submenu_row(ui, Some(Icon::Export), "Export", |ui| {
                    ui.set_width(280.0);
                    Format::ALL.into_iter().find(|format| {
                        widgets::menu_row(ui, None, format.title(), Some(format.detail()), false)
                            .clicked()
                    })
                });
                if let Some(format) = chosen.flatten() {
                    action = Some(MenuAction::Export(format));
                }
            }
            widgets::menu_separator(ui);
            if widgets::menu_shortcut_row(ui, Some(Icon::Settings), "Settings…", &settings_keys)
                .clicked()
            {
                action = Some(MenuAction::Settings);
            }
            widgets::menu_separator(ui);
            let about = format!("About {}", crate::TITLE);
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
        Some(MenuAction::Export(format)) => app.export(format),
        Some(MenuAction::Settings) => app.open_settings(),
        Some(MenuAction::About) => app.about = true,
        None => {}
    }
}

/// What the app's menu was asked
enum MenuAction {
    About,
    Open,
    #[cfg(target_arch = "wasm32")]
    OpenUrl,
    Export(Format),
    Settings,
}

/// The logs the app opens, as pilots know them: the maker or the app, and the extensions of its
/// files
const OPENS: [(&str, &str); 10] = [
    ("DJI", ".txt"),
    ("Litchi", ".csv"),
    ("Airdata", ".csv"),
    ("DroneDeploy", ".log"),
    ("Parrot", ".pud .json"),
    ("ArduPilot", ".bin .log"),
    ("Betaflight", ".bbl .bfl"),
    ("INAV", ".bbl .txt"),
    ("GUTMA", ".gutma .json"),
    ("DroneRefly", ".refly"),
];

/// The width of a column of the logs the app opens, and the room between two
const OPENS_COLUMN: f32 = 220.0;
const OPENS_GAP: f32 = 40.0;
/// The height of a row of them
const OPENS_ROW: f32 = 24.0;

/// Before a flight is open: the logo, the logs the app opens, and the button to choose one, then on
/// the web the example flights. Scrolled where the window is too short for them.
fn empty_state(app: &mut ViewerApp, ui: &mut Ui) {
    // A log being opened: in the place of what the app opens
    if let Some(loading) = app.loading.clone() {
        let opacity = crate::loading::opacity(ui.ctx(), &loading);
        if opacity > 0.0 {
            if crate::loading::first_load(ui, &loading, opacity) {
                app.cancel_loading();
            }
            return;
        }
    }
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| welcome(app, ui));
}

/// What [`empty_state`] shows, at the middle of the room there is, or as tall as it needs
fn welcome(app: &mut ViewerApp, ui: &mut Ui) {
    /// Over and under it all, where it is scrolled
    const MARGIN: f32 = 24.0;
    /// Between the button and the examples
    #[cfg(target_arch = "wasm32")]
    const EXAMPLES_GAP: f32 = 44.0;
    let room = ui.available_size();
    // Two columns where they fit, else one
    let columns = if room.x >= 2.0 * OPENS_COLUMN + OPENS_GAP + 64.0 {
        2
    } else {
        1
    };
    let rows = OPENS.len().div_ceil(columns);
    let grid = Vec2::new(
        columns as f32 * OPENS_COLUMN + (columns - 1) as f32 * OPENS_GAP,
        rows as f32 * OPENS_ROW,
    );
    let (logo, title, subtitle, button) = (64.0, 26.0, 20.0, theme::CONTROL_HEIGHT);
    let height = logo + 18.0 + title + 4.0 + subtitle + 28.0 + grid.y + 28.0 + button;
    #[cfg(target_arch = "wasm32")]
    let height = height + EXAMPLES_GAP + crate::examples::height(room.x);
    let size = Vec2::new(room.x, room.y.max(height + 2.0 * MARGIN));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter().clone();
    let center_x = rect.center().x;
    let mut y = rect.center().y - height / 2.0;

    crate::logo::paint(
        &painter,
        Rect::from_min_size(egui::pos2(center_x - logo / 2.0, y), Vec2::splat(logo)),
        theme::ink(),
    );
    y += logo + 18.0;
    painter.text(
        egui::pos2(center_x, y + title / 2.0),
        Align2::CENTER_CENTER,
        "Open a flight log",
        theme::semibold(20.0),
        theme::ink(),
    );
    y += title + 4.0;
    painter.text(
        egui::pos2(center_x, y + subtitle / 2.0),
        Align2::CENTER_CENTER,
        "Drop a file anywhere, or choose one",
        theme::body(14.0),
        theme::ink_3(),
    );
    y += subtitle + 28.0;

    let left = center_x - grid.x / 2.0;
    for (i, (maker, extensions)) in OPENS.into_iter().enumerate() {
        let (column, row) = (i / rows, i % rows);
        let x = left + column as f32 * (OPENS_COLUMN + OPENS_GAP);
        let row = Rect::from_min_size(
            egui::pos2(x, y + row as f32 * OPENS_ROW),
            Vec2::new(OPENS_COLUMN, OPENS_ROW),
        );
        painter.text(
            row.left_center(),
            Align2::LEFT_CENTER,
            maker,
            theme::body(13.5),
            theme::ink_2(),
        );
        painter.text(
            row.right_center(),
            Align2::RIGHT_CENTER,
            extensions,
            theme::mono(12.5),
            theme::ink_3(),
        );
    }
    y += grid.y + 28.0;

    let button = Rect::from_center_size(
        egui::pos2(center_x, y + button / 2.0),
        Vec2::new(160.0, button),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(button)
            .layout(Layout::top_down(Align::Center)),
    );
    child.add_enabled_ui(app.loading.is_none(), |ui| {
        if widgets::button(ui, Kind::Primary, Some(Icon::Open), "Choose a file").clicked() {
            app.pick();
        }
    });

    #[cfg(target_arch = "wasm32")]
    if app.loading.is_none() {
        let top = button.bottom() + EXAMPLES_GAP;
        let rect = rect.with_min_y(top);
        let units = app.content.viewer.settings().units;
        let link = app.examples.ui(ui, rect, units).and_then(|example| {
            crate::files::Link::beside(&format!("examples/{}.refly", example.id))
        });
        if let Some(link) = link {
            app.open_link(link);
        }
    }
}

/// While files are dragged over the window
fn drop_target(ui: &Ui) {
    let ctx = ui.ctx();
    if ctx.input(|i| i.raw.hovered_files.is_empty()) {
        return;
    }
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        Order::Foreground,
        egui::Id::unique("drop_target"),
    ));
    painter.rect_filled(screen, 0, Color32::from_black_alpha(170));
    painter.rect_stroke(
        screen.shrink(16.0),
        CornerRadius::same(theme::PANEL_RADIUS),
        Stroke::new(2.0, theme::accent()),
        StrokeKind::Inside,
    );
    painter.text(
        screen.center(),
        Align2::CENTER_CENTER,
        "Drop to open the flight",
        theme::body(20.0),
        theme::ink(),
    );
}
