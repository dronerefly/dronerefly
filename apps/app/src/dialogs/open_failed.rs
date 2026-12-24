//! The dialog of a log that couldn't be opened: why, until the user has read it

use egui::{Align, Layout, RichText, Sense, Vec2};

use dronerefly_flight_views::theme;
use dronerefly_flight_views::ui::widgets::{self, Kind};

use crate::flights::Failed;

/// Between the two columns of the logs the app opens
const GAP: f32 = 36.0;

/// Shows the dialog of `why` the log didn't open; true once closed, by its button, Esc or a
/// click outside
pub fn ui(why: &Failed, ctx: &egui::Context) -> bool {
    let mut closed = false;
    let title = match why {
        Failed::UnknownFormat(_) => "This file isn't a flight log Refly can open",
        Failed::Other(_) => "The flight didn't open",
    };
    let text = |text: &str| {
        RichText::new(text)
            .font(theme::body(13.5))
            .color(theme::ink_2())
    };
    let response = egui::Modal::new(egui::Id::unique("open_failed"))
        .frame(widgets::dialog_frame())
        .show(ctx, |ui| {
            ui.set_width(crate::dialogs::width(ctx, 420.0));
            ui.label(
                RichText::new(title)
                    .font(theme::semibold(15.0))
                    .color(theme::ink()),
            );
            ui.add_space(8.0);
            match why {
                Failed::UnknownFormat(name) => {
                    // Its end tells its kind: a long name on several lines rather than cut
                    ui.label(text(name));
                    ui.add_space(20.0);
                    widgets::section_label(ui, "What it opens");
                    ui.add_space(6.0);
                    let width = ui.available_width();
                    let columns = if width >= 380.0 { 2 } else { 1 };
                    let size = Vec2::new(width, crate::home::formats_height(columns));
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    crate::home::formats(ui.painter(), rect, columns, GAP);
                }
                Failed::Other(why) => {
                    ui.label(text(why));
                }
            }
            ui.add_space(18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                closed = widgets::button(ui, Kind::Primary, None, "OK").clicked();
            });
        });
    closed || response.should_close()
}
