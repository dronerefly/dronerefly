//! The app's window: the flight laid out for a computer or for a phone, and what floats over either
//! (the settings, the about window, the messages, the drop target)

use dronerefly_flight_views::internal::theme;
use egui::{Align2, Color32, CornerRadius, Order, Stroke, StrokeKind, Ui};

use crate::app::ViewerApp;
use crate::dialogs::settings::Page;

pub fn ui(app: &mut ViewerApp, ui: &mut Ui) {
    let phone = crate::phone::fits(ui.ctx());
    app.content.viewer.set_export(!phone);
    app.content.viewer.keep_maps_simple(phone);
    if phone {
        crate::phone::ui(app, ui);
    } else {
        crate::desktop::ui(app, ui);
    }
    over(app, ui);
}

/// What floats over the content: the windows, the drop target and the toasts
fn over(app: &mut ViewerApp, ui: &Ui) {
    let busy = app.is_busy();
    let before = app.content.viewer.settings().clone();
    let (mut units, mut choice) = (before.units, before.theme);
    let mut projection = before.map.projection;
    let (mut shadows, mut trees) = (before.map.shadows, before.map.trees);
    let mut windows = before.map.windows;
    let (mut hints, mut hide_serials) = (before.hints, before.hide_serials);
    let mut stick_mode = before.stick_mode;
    let values = crate::dialogs::settings::Values {
        key: &app.key,
        units: &mut units,
        theme: &mut choice,
        projection: &mut projection,
        windows: &mut windows,
        shadows: &mut shadows,
        trees: &mut trees,
        hints: &mut hints,
        hide_serials: &mut hide_serials,
        export_images: &mut app.content.export_images,
        stick_mode: &mut stick_mode,
        busy,
        #[cfg(not(target_arch = "wasm32"))]
        libraries: &mut app.libraries,
    };
    let action = crate::dialogs::settings::ui(&mut app.settings, values, ui.ctx());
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
    if windows != before.map.windows {
        viewer.set_map_windows(windows);
    }
    if shadows != before.map.shadows {
        viewer.set_map_shadows(shadows);
    }
    if trees != before.map.trees {
        viewer.set_map_trees(trees);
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
    crate::dialogs::about::ui(&mut app.about, &app.renderer, ui.ctx());
    if let Some(reason) = &app.key_needed {
        match crate::dialogs::key_needed::ui(reason.as_deref(), ui.ctx()) {
            Some(crate::dialogs::key_needed::Answer::Settings) => {
                app.key_needed = None;
                app.settings.page = Page::Key;
                app.open_settings();
            }
            Some(crate::dialogs::key_needed::Answer::Cancel) => app.cancel_waiting(),
            None => {}
        }
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(link) = app.open_url.ui(ui.ctx()) {
        app.open_link(link);
    }
    if let Some(why) = &app.open_failed {
        if crate::dialogs::open_failed::ui(why, ui.ctx()) {
            app.open_failed = None;
        }
    }
    app.content.name_workspace(ui.ctx());
    #[cfg(not(target_arch = "wasm32"))]
    {
        let actions = app.libraries.over(ui.ctx());
        app.library_actions(actions);
        match app.libraries.any() {
            true => drop_target(ui, &format!("Drop to add to {}", app.libraries.name())),
            false => drop_target(ui, OPEN),
        }
        let restored = app.content.toasts(ui, app.libraries.card.max(64.0));
        if !restored.is_empty() {
            app.libraries.act(crate::library::Action::Restore(restored));
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        drop_target(ui, OPEN);
        app.content.toasts(ui, 64.0);
    }
}

/// Said while files are dragged over the window, without a library to add them to
const OPEN: &str = "Drop to open the flight";

/// While files are dragged over the window
fn drop_target(ui: &Ui, said: &str) {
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
        said,
        theme::body(20.0),
        theme::ink(),
    );
}
