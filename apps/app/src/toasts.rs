//! The toasts: short messages over the app, which go away by themselves

use dronerefly_flight_views::internal::{
    icons::Icon,
    theme,
    widgets::{self, Kind, Tone},
};
use egui::{Align2, CornerRadius, Frame, Margin, Order, Sense, Stroke, Ui, Vec2};

pub struct Toast {
    pub message: String,
    pub tone: Tone,
    /// `egui` time when it goes away
    pub until: f64,
    /// The change its Undo button undoes, if it has one
    pub undo: Option<Undo>,
}

/// What an Undo button goes back on
pub enum Undo {
    /// The step of the workspaces
    Workspaces(u64),
    /// Flights put in the trash
    #[cfg(not(target_arch = "wasm32"))]
    Trash(Vec<String>),
}

/// What the user did to a toast, by its index
pub enum Action {
    Undo(usize),
    Close(usize),
}

/// Gives each new toast its time, and drops those whose time is over
pub fn expire(toasts: &mut Vec<Toast>, ctx: &egui::Context) {
    let now = ctx.input(|i| i.time);
    for toast in toasts.iter_mut() {
        if toast.until.is_nan() {
            let seconds = if toast.tone == Tone::Error { 10.0 } else { 5.0 };
            toast.until = now + seconds;
        }
    }
    toasts.retain(|toast| toast.until > now);
    if let Some(next) = toasts.iter().map(|t| t.until).reduce(f64::min) {
        ctx.request_repaint_after_secs((next - now) as f32);
    }
}

/// Draws the toasts over the app, `lift` over its bottom, and gives what the user did to one
pub fn ui(toasts: &[Toast], ui: &Ui, lift: f32) -> Option<Action> {
    if toasts.is_empty() {
        return None;
    }
    // A new one waits for the next frame to have its time
    if toasts.iter().any(|toast| toast.until.is_nan()) {
        ui.ctx().request_repaint();
    }
    let mut closed = None;
    let mut undone = None;
    egui::Area::new(egui::Id::unique("toasts"))
        .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -lift))
        .order(Order::Foreground)
        .show(ui.ctx(), |ui| {
            for (index, toast) in toasts.iter().enumerate() {
                Frame::new()
                    .fill(theme::panel())
                    .stroke(Stroke::new(1.0, theme::line()))
                    .corner_radius(CornerRadius::same(theme::CONTROL_RADIUS))
                    .shadow(theme::shadow())
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_max_width(crate::dialogs::width(ui.ctx(), 360.0));
                        ui.horizontal(|ui| {
                            let color = match toast.tone {
                                Tone::Error => theme::error(),
                                Tone::Warning => theme::warning(),
                                Tone::Accent => theme::accent(),
                                Tone::Neutral => theme::ink_3(),
                            };
                            let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 4.0, color);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&toast.message).color(theme::ink()),
                                )
                                .wrap(),
                            );
                            if toast.undo.is_some()
                                && widgets::button(ui, Kind::Quiet, None, "Undo").clicked()
                            {
                                undone = Some(index);
                            }
                            if widgets::icon_button(ui, Icon::Close, "Dismiss").clicked() {
                                closed = Some(index);
                            }
                        });
                    });
                ui.add_space(8.0);
            }
        });
    undone.map(Action::Undo).or(closed.map(Action::Close))
}
