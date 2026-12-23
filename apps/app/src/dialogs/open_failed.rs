//! The dialog of a log that couldn't be opened: why, until the user has read it

use egui::{Align, Layout, RichText};

use dronerefly_viewer::theme;
use dronerefly_viewer::ui::widgets::{self, Kind};

/// Shows the dialog of `why` the log didn't open; true once closed, by its button, Esc or a
/// click outside
pub fn ui(why: &str, ctx: &egui::Context) -> bool {
    let mut closed = false;
    let response = egui::Modal::new(egui::Id::unique("open_failed"))
        .frame(widgets::dialog_frame())
        .show(ctx, |ui| {
            ui.set_width(crate::dialogs::width(ctx, 400.0));
            ui.label(
                RichText::new("The flight didn't open")
                    .font(theme::semibold(15.0))
                    .color(theme::ink()),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new(why)
                    .font(theme::body(13.5))
                    .color(theme::ink_2()),
            );
            ui.add_space(18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                closed = widgets::button(ui, Kind::Primary, None, "OK").clicked();
            });
        });
    closed || response.should_close()
}
