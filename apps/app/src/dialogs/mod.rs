//! The windows and the dialogs over the app. Here, what they share: the width of a dialog, and the
//! top of the windows that have a title bar, the settings and the about window, with the same
//! height, margins and title, and the button that closes them

pub mod about;
pub mod key_needed;
pub mod name_workspace;
pub mod open_failed;
#[cfg(target_arch = "wasm32")]
pub mod open_url;
pub mod settings;

use egui::{Align2, Id, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};

use dronerefly_flight_views::theme;
use dronerefly_flight_views::ui::icons::Icon;
use dronerefly_flight_views::ui::widgets;

/// Around the content, and before the title
pub const MARGIN: f32 = 24.0;
pub const HEADER_HEIGHT: f32 = 56.0;

/// The width of the content of a [`widgets::dialog_frame`], `width` where the app's window has the
/// room, less on a phone
pub fn width(ctx: &egui::Context, width: f32) -> f32 {
    let margins = widgets::dialog_frame().total_margin().sum().x;
    width.min(ctx.content_rect().width() - margins - 2.0 * 12.0)
}

/// What a drag of `top`, the window's title bar, moves it by. Before the controls over it, which
/// keep their clicks.
pub fn drag(ui: &Ui, top: Rect, id: Id) -> Vec2 {
    ui.interact(top, id.with("top"), Sense::drag()).drag_delta()
}

/// The title and the close button in `bar`, over a line. Returns whether the button was clicked.
pub fn header(ui: &mut Ui, bar: Rect, title: &str) -> bool {
    ui.painter()
        .hline(bar.x_range(), bar.bottom(), Stroke::new(1.0, theme::line()));
    ui.painter().text(
        bar.left_center() + Vec2::new(MARGIN, 0.0),
        Align2::LEFT_CENTER,
        title,
        theme::semibold(16.0),
        theme::ink(),
    );
    // As far from the right as from the top and the line, which ends its cross at the margin
    let side = widgets::COMPACT_HEIGHT;
    let inset = (HEADER_HEIGHT - side) / 2.0;
    let button = Rect::from_min_size(
        bar.right_top() + Vec2::new(-inset - side, inset),
        Vec2::splat(side),
    );
    let mut ui = ui.new_child(UiBuilder::new().max_rect(button));
    widgets::compact_icon_button(&mut ui, Icon::Close, "Close (Esc)").clicked()
}
