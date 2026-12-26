//! What floats over the app for the libraries: the work going on, what an import did, and the
//! dialogs

use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    theme,
    widgets::{self, Kind},
};
use egui::{
    Align, Align2, CornerRadius, Frame, Layout, Margin, Order, RichText, Sense, Stroke, Ui, Vec2,
};

use super::bar::{icon_button, short_path};
use super::work::Report;
use super::{count, thousands, Action, Libraries};

const WIDTH: f32 = 360.0;
/// How tall the files of a report may be, before they scroll
const FILES: f32 = 160.0;

pub fn ui(libraries: &mut Libraries, ctx: &egui::Context) -> Vec<Action> {
    let mut actions = Vec::new();
    libraries.card = 0.0;
    if libraries.work.is_some() || libraries.report.is_some() {
        libraries.card = card(ctx, |ui| {
            if let Some(work) = &libraries.work {
                going_on(work, ui);
            } else if let Some(report) = &mut libraries.report {
                if ended(report, ui, &mut actions) {
                    libraries.report = None;
                }
            }
        });
    }
    confirm(libraries, ctx);
    new(libraries, ctx);
    actions
}

/// At the bottom right, under the toasts: how high they start
fn card(ctx: &egui::Context, content: impl FnOnce(&mut Ui)) -> f32 {
    let shown = egui::Area::new(egui::Id::unique("library work"))
        .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-24.0, -24.0))
        .order(Order::Middle)
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme::panel())
                .stroke(Stroke::new(1.0, theme::line()))
                .corner_radius(CornerRadius::same(theme::CONTROL_RADIUS + 3))
                .shadow(theme::shadow())
                .inner_margin(Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    ui.set_width(WIDTH);
                    content(ui);
                });
        });
    shown.response.rect.height() + 24.0 + 12.0
}

fn title(ui: &mut Ui, text: &str) {
    let text = RichText::new(text).font(theme::semibold(14.0));
    ui.label(text.color(theme::ink()));
}

fn text(text: impl Into<String>, ink: egui::Color32) -> RichText {
    RichText::new(text).font(theme::body(13.0)).color(ink)
}

/// What is going on, how far, and the button that stops it
fn going_on(work: &super::Work, ui: &mut Ui) {
    let (done, total, file) = work.progress.shown();
    let stopping = work.progress.is_stopping();
    ui.horizontal(|ui| {
        title(ui, &work.what);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let label = if stopping { "Stopping…" } else { "Stop" };
            let stop = ui.add_enabled_ui(!stopping, |ui| {
                widgets::button(ui, Kind::Quiet, None, label)
            });
            if stop.inner.clicked() {
                work.progress.stop();
            }
        });
    });
    ui.add_space(4.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(WIDTH, 4.0), Sense::hover());
    let part = done as f32 / total.max(1) as f32;
    let told = format!("{}: {:.0} %", work.what, part * 100.0);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, &told));
    ui.painter().rect_filled(rect, 2, theme::wash_hover());
    let full = rect.with_max_x(rect.left() + rect.width() * part);
    ui.painter().rect_filled(full, 2, theme::accent());
    ui.add_space(6.0);
    let mut under = match total {
        0 => "Starting…".to_owned(),
        // The one it is at
        total => format!(
            "{} of {}",
            thousands((done + 1).min(total) as u64),
            thousands(total as u64)
        ),
    };
    if !file.is_empty() {
        under = format!("{under} · {file}");
    }
    ui.add(egui::Label::new(text(under, theme::ink_3())).truncate());
}

/// What an import did: true once closed
fn ended(report: &mut Report, ui: &mut Ui, actions: &mut Vec<Action>) -> bool {
    let mut closed = false;
    ui.horizontal(|ui| {
        title(
            ui,
            if report.stopped {
                "Import stopped"
            } else {
                "Import finished"
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            closed = icon_button(ui, Icon::Close, "Dismiss").clicked();
        });
    });
    ui.add_space(4.0);
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.spacing_mut().interact_size.y = 18.0;
    let line = |ui: &mut Ui, icon: Icon, ink: egui::Color32, said: String, more: Option<&str>| {
        ui.horizontal(|ui| {
            let (place, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            icons::paint(ui.painter(), place, icon, ink);
            ui.label(text(said, theme::ink()));
            let more = more?;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let link = egui::Link::new(text(more, theme::accent()));
                ui.add(link).clicked().then_some(())
            })
            .inner
        })
        .inner
        .is_some()
    };
    let name = &report.library;
    let nothing = report.added + report.restored + report.already_there == 0
        && report.waiting.is_empty()
        && report.failed.is_empty();
    if report.added > 0 {
        let said = format!("{} added to {name}", count(report.added, "flight"));
        line(ui, Icon::Check, theme::success(), said, None);
    }
    if report.restored > 0 {
        let said = format!(
            "{} taken out of the trash",
            count(report.restored, "flight")
        );
        line(ui, Icon::Check, theme::success(), said, None);
    }
    if report.already_there > 0 {
        let were = if report.already_there == 1 {
            "was"
        } else {
            "were"
        };
        let there = thousands(report.already_there as u64);
        let said = format!("{there} {were} already there");
        line(ui, Icon::List, theme::ink_3(), said, None);
    }
    if !report.waiting.is_empty() {
        let said = format!(
            "{} kept, waiting for a DJI key",
            count(report.waiting.len(), "log")
        );
        if line(ui, Icon::Key, theme::warning(), said, Some("Set the key")) {
            actions.push(Action::SetKey);
        }
    }
    if !report.failed.is_empty() {
        let said = format!(
            "{} kept, but can't be read",
            count(report.failed.len(), "log")
        );
        line(ui, Icon::Warning, theme::warning(), said, None);
    }
    if !report.refused.is_empty() {
        let said = format!("{} not added", count(report.refused.len(), "file"));
        line(ui, Icon::Warning, theme::error(), said, None);
    }
    if nothing && report.refused.is_empty() && !report.stopped && report.ended.is_none() {
        line(
            ui,
            Icon::Info,
            theme::ink_3(),
            "No flight log was found there".into(),
            None,
        );
    }
    if let Some(why) = &report.ended {
        let why = format!("It ended before the last file: {why}.");
        ui.add(egui::Label::new(text(why, theme::error())).wrap());
    }
    let files: Vec<(&str, &str)> = (report.failed.iter().chain(&report.refused))
        .map(|(file, why)| (&**file, &**why))
        .chain(
            report
                .waiting
                .iter()
                .map(|file| (&**file, "waits for a DJI key")),
        )
        .collect();
    if files.is_empty() {
        return closed;
    }
    let label = if report.unfolded {
        "Hide the files"
    } else {
        "Show the files"
    };
    let link = egui::Link::new(text(label, theme::accent()));
    let clicked = ui.add(link).clicked();
    if report.unfolded {
        egui::ScrollArea::vertical()
            .max_height(FILES)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (file, why) in files {
                    ui.add(egui::Label::new(text(file, theme::ink_2())).truncate());
                    let why = RichText::new(why).font(theme::body(12.0));
                    ui.add(egui::Label::new(why.color(theme::ink_3())).wrap());
                }
            });
    }
    if clicked {
        report.unfolded = !report.unfolded;
    }
    closed
}

/// A dialog, with its title: whether it is to be closed
fn dialog<R>(
    ctx: &egui::Context,
    name: &str,
    said: &str,
    content: impl FnOnce(&mut Ui) -> R,
) -> (bool, R) {
    let response = egui::Modal::new(egui::Id::unique(name))
        .frame(widgets::dialog_frame())
        .show(ctx, |ui| {
            ui.set_width(crate::dialogs::width(ctx, 400.0));
            let said = RichText::new(said).font(theme::semibold(15.0));
            ui.label(said.color(theme::ink()));
            ui.add_space(8.0);
            content(ui)
        });
    (response.should_close(), response.inner)
}

fn confirm(libraries: &mut Libraries, ctx: &egui::Context) {
    let Some(confirm) = &libraries.confirm else {
        return;
    };
    let (closed, answer) = dialog(ctx, "library confirm", &confirm.title, |ui| {
        ui.add(egui::Label::new(text(&confirm.text, theme::ink_2())).wrap());
        ui.add_space(18.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // In red, what can't be undone
            let kind = match confirm.yes {
                super::Confirmed::Unlink(_) => Kind::Primary,
                _ => Kind::Danger,
            };
            if widgets::button(ui, kind, None, confirm.button).clicked() {
                return Some(true);
            }
            let cancel = widgets::button(ui, Kind::Quiet, None, "Cancel").clicked();
            cancel.then_some(false)
        })
        .inner
    });
    if closed || answer.is_some() {
        let confirm = libraries.confirm.take();
        if let (Some(confirm), Some(true)) = (confirm, answer) {
            libraries.confirmed(confirm.yes);
        }
    }
}

fn new(libraries: &mut Libraries, ctx: &egui::Context) {
    let Some(new) = &mut libraries.new else {
        return;
    };
    let mut elsewhere = false;
    let (closed, answer) = dialog(ctx, "new library", "New library", |ui| {
        let input = ui.add(
            egui::TextEdit::singleline(&mut new.name)
                .align(egui::Align2::LEFT_CENTER)
                .hint_text("Its name")
                .font(theme::body(13.0))
                .margin(Margin::symmetric(10, 7))
                .desired_width(f32::INFINITY),
        );
        if std::mem::take(&mut new.focus) {
            input.request_focus();
        }
        let entered = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let place = match &new.folder {
                Some(folder) => format!("In {}", short_path(folder)),
                None => "Kept with the app, on this computer".to_owned(),
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let other = widgets::button(ui, Kind::Quiet, None, "Another place…");
                elsewhere = other.clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(text(place, theme::ink_3())).truncate());
                });
            });
        });
        ui.add_space(18.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let named = !new.name.trim().is_empty();
            let create = ui.add_enabled_ui(named, |ui| {
                widgets::button(ui, Kind::Primary, None, "Create").clicked()
            });
            if named && (create.inner || entered) {
                return Some(true);
            }
            let cancel = widgets::button(ui, Kind::Quiet, None, "Cancel").clicked();
            cancel.then_some(false)
        })
        .inner
    });
    if elsewhere {
        libraries.pick_folder(super::For::NewPlace, "Where to make the library");
    } else if closed || answer.is_some() {
        let new = libraries.new.take();
        if let (Some(new), Some(true)) = (new, answer) {
            libraries.create(new.name.trim(), new.folder);
        }
    }
}
