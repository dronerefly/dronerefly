//! The controls only the app has, made of those it shares with the views

use dronerefly_flight_views::internal::{icons::Icon, theme, widgets};
use egui::{Response, Ui, Vec2};

/// A menu on a secondary click on `response`, in the frame and spacing of the app's other menus
pub fn context_menu(response: &Response, width: f32, add_contents: impl FnOnce(&mut Ui)) {
    egui::Popup::context_menu(response)
        .frame(widgets::popup_frame())
        .show(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
            add_contents(ui);
        });
}

/// A row of a menu with its shortcut's keys on the right
pub fn menu_shortcut_row(ui: &mut Ui, icon: Option<Icon>, label: &str, keys: &str) -> Response {
    let response = widgets::menu_row(ui, icon, label, None, false);
    ui.painter().text(
        response.rect.right_center() - Vec2::new(8.0, 0.0),
        egui::Align2::RIGHT_CENTER,
        keys,
        theme::body(12.0),
        theme::ink_3(),
    );
    response
}
