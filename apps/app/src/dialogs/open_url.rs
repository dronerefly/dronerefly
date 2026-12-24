//! The dialog that opens a log by its web address

use egui::{Align, Layout, Margin, RichText};

use dronerefly_flight_views::theme;
use dronerefly_flight_views::ui::widgets::{self, Kind};

use crate::platform::files::Link;

/// The dialog, closed at first
#[derive(Default)]
pub struct OpenUrl {
    open: bool,
    /// The address as typed
    typed: String,
    /// It was asked to open, and isn't an address
    wrong: bool,
    /// The field takes the keyboard once shown
    focus: bool,
}

impl OpenUrl {
    /// Opens the dialog, its field empty
    pub fn show(&mut self) {
        *self = OpenUrl {
            open: true,
            focus: true,
            ..Self::default()
        };
    }

    /// Shows the dialog while it is open; the log to open once its address is given. Esc or a
    /// click outside closes it.
    pub fn ui(&mut self, ctx: &egui::Context) -> Option<Link> {
        if !self.open {
            return None;
        }
        let mut link = None;
        let mut cancelled = false;
        let response = egui::Modal::new(egui::Id::unique("open_url"))
            .frame(widgets::dialog_frame())
            .show(ctx, |ui| {
                ui.set_width(460.0);
                ui.label(
                    RichText::new("Open from URL")
                        .font(theme::semibold(15.0))
                        .color(theme::ink()),
                );
                ui.add_space(12.0);
                let input = ui.add(
                    egui::TextEdit::singleline(&mut self.typed)
                        .hint_text("https://example.com/flight.txt")
                        .font(theme::mono(13.0))
                        .margin(Margin::symmetric(10, 7))
                        .desired_width(f32::INFINITY),
                );
                if std::mem::take(&mut self.focus) {
                    input.request_focus();
                }
                if input.changed() {
                    self.wrong = false;
                }
                let entered = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_space(8.0);
                let (text, color) = if self.wrong {
                    (
                        "Enter a full address, starting with https://",
                        theme::error(),
                    )
                } else {
                    (
                        "The file goes straight from its site to your browser.",
                        theme::ink_3(),
                    )
                };
                ui.label(RichText::new(text).font(theme::body(12.5)).color(color));
                ui.add_space(18.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ready = !self.typed.trim().is_empty();
                    let clicked = ui
                        .add_enabled_ui(ready, |ui| {
                            widgets::button(ui, Kind::Primary, None, "Open").clicked()
                        })
                        .inner;
                    if ready && (clicked || entered) {
                        link = Link::typed(&self.typed);
                        self.wrong = link.is_none();
                        self.focus = self.wrong;
                    }
                    cancelled = widgets::button(ui, Kind::Quiet, None, "Cancel").clicked();
                });
            });
        if link.is_some() || cancelled || response.should_close() {
            self.open = false;
        }
        link
    }
}
