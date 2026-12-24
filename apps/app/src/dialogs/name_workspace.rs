//! The dialog that names a workspace

use dronerefly_flight_views::theme;
use dronerefly_flight_views::ui::widgets::{self, Kind};
use egui::{Align, Layout, Margin, RichText};

/// The dialog that names a new workspace, or renames the open one
pub struct Naming {
    pub new: bool,
    name: String,
    /// The field takes the keyboard once shown, its text selected
    focus: bool,
}

/// How the dialog ended
pub enum Named {
    As(String),
    Cancelled,
}

impl Naming {
    pub fn new(new: bool, name: String) -> Self {
        Naming {
            new,
            name,
            focus: true,
        }
    }

    /// Shows the dialog, until it is answered. Esc or a click outside cancels it.
    pub fn ui(&mut self, ctx: &egui::Context) -> Option<Named> {
        let mut named = None;
        let (title, confirm) = match self.new {
            true => ("New workspace", "Create"),
            false => ("Rename workspace", "Rename"),
        };
        let response = egui::Modal::new(egui::Id::unique("name_workspace"))
            .frame(widgets::dialog_frame())
            .show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(
                    RichText::new(title)
                        .font(theme::semibold(15.0))
                        .color(theme::ink()),
                );
                ui.add_space(12.0);
                let mut output = egui::TextEdit::singleline(&mut self.name)
                    .font(theme::body(13.0))
                    .margin(Margin::symmetric(10, 7))
                    .desired_width(f32::INFINITY)
                    .show(ui);
                let input = output.response.response.clone();
                if std::mem::take(&mut self.focus) {
                    input.request_focus();
                    let all = egui::text::CCursorRange::select_all(&output.galley);
                    output.state.cursor.set_char_range(Some(all));
                    output.state.store(ui.ctx(), input.id);
                }
                let entered = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if self.new {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("A copy of the open one, for you to change.")
                            .font(theme::body(12.5))
                            .color(theme::ink_3()),
                    );
                }
                ui.add_space(18.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let name = self.name.trim();
                    let clicked = ui
                        .add_enabled_ui(!name.is_empty(), |ui| {
                            widgets::button(ui, Kind::Primary, None, confirm).clicked()
                        })
                        .inner;
                    if !name.is_empty() && (clicked || entered) {
                        named = Some(Named::As(name.to_owned()));
                    }
                    if widgets::button(ui, Kind::Quiet, None, "Cancel").clicked() {
                        named = Some(Named::Cancelled);
                    }
                });
            });
        if named.is_none() && response.should_close() {
            named = Some(Named::Cancelled);
        }
        named
    }
}
