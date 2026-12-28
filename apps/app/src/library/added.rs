//! The dialogs that add a library: a new one on this computer, or those of a server, which are the
//! only ones on the web

use dronerefly_flight_views::internal::{
    icons::Icon,
    theme,
    widgets::{self, Kind},
};
use egui::{Align, Align2, Layout, Margin};

#[cfg(not(target_arch = "wasm32"))]
use super::bar::short_path;
use super::cards::{dialog, text};
#[cfg(not(target_arch = "wasm32"))]
use super::on_disk::For;
use super::servers::{open_page, Step};
use super::Libraries;

pub fn ui(libraries: &mut Libraries, ctx: &egui::Context) {
    #[cfg(not(target_arch = "wasm32"))]
    new(libraries, ctx);
    connect(libraries, ctx);
}

#[cfg(not(target_arch = "wasm32"))]
fn new(libraries: &mut Libraries, ctx: &egui::Context) {
    let Some(new) = &mut libraries.new else {
        return;
    };
    let mut elsewhere = false;
    let (closed, answer) = dialog(ctx, "new library", "New local library", |ui| {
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
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            let label = egui::RichText::new("Location").font(theme::medium(13.0));
            ui.label(label.color(theme::ink()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let other = widgets::button(ui, Kind::Secondary, None, "Another location…");
                elsewhere = other.clicked();
            });
        });
        ui.add_space(6.0);
        // Whole, on several lines if need be
        if let Some(folder) = new.folder.as_ref().or(libraries.disk.folder.as_ref()) {
            let path = egui::RichText::new(short_path(folder)).font(theme::body(12.0));
            ui.add(egui::Label::new(path.color(theme::ink_3())).wrap());
        }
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
        libraries.pick_folder(For::NewPlace, "Where to make the library");
    } else if closed || answer.is_some() {
        let new = libraries.new.take();
        if let (Some(new), Some(true)) = (new, answer) {
            libraries.create(new.name.trim(), new.folder);
        }
    }
}

/// Signs in to a server: its address, then the wait for the browser
fn connect(libraries: &mut Libraries, ctx: &egui::Context) {
    let Some(connect) = &mut libraries.servers.connect else {
        return;
    };
    let (mut find, mut again, mut cancel) = (false, None, false);
    let title = match &connect.step {
        Step::Browser { host, .. } => format!("Sign in to {host}"),
        _ => "Connect to a server".to_owned(),
    };
    let (closed, ()) =
        dialog(ctx, "library server", &title, |ui| {
            if let Step::Browser { page, opened, .. } = &connect.step {
                let said = match opened {
                false => "Your browser kept its page from opening. Open it to sign in, and come \
                          back: the libraries will be here.",
                true if cfg!(target_arch = "wasm32") => {
                    "Its page is open in another tab. Sign in there, and come back: the libraries \
                     will be here."
                }
                true => "Its page is open in your browser. Sign in there, and come back: the \
                         libraries will be here.",
            };
                ui.add(egui::Label::new(text(said, theme::ink_2())).wrap());
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0).color(theme::ink_3()));
                    ui.label(text("Waiting for the browser…", theme::ink_3()));
                });
                ui.add_space(18.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let open = Some(Icon::External);
                    let (kind, label) = match opened {
                        true => (Kind::Secondary, "Open the page again"),
                        false => (Kind::Primary, "Open the page"),
                    };
                    if widgets::button(ui, kind, open, label).clicked() {
                        again = Some(page.clone());
                    }
                    cancel = widgets::button(ui, Kind::Quiet, None, "Cancel").clicked();
                });
                return;
            }
            let looking = matches!(connect.step, Step::Looking);
            let said = "Its address, or the invitation you were given.";
            ui.label(text(said, theme::ink_2()));
            ui.add_space(8.0);
            let input = ui.add_enabled(
                !looking,
                egui::TextEdit::singleline(&mut connect.typed)
                    .align(Align2::LEFT_CENTER)
                    .hint_text("flights.example.com")
                    .font(theme::body(13.0))
                    .margin(Margin::symmetric(10, 7))
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut connect.focus) {
                input.request_focus();
            }
            if input.changed() {
                connect.error = None;
            }
            let entered = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if let Some(error) = &connect.error {
                ui.add_space(8.0);
                ui.add(egui::Label::new(text(error, theme::error())).wrap());
            }
            ui.add_space(18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let typed = !looking && !connect.typed.trim().is_empty();
                let label = if looking { "Connecting…" } else { "Connect" };
                let go = ui.add_enabled_ui(typed, |ui| {
                    widgets::button(ui, Kind::Primary, None, label).clicked()
                });
                find = typed && (go.inner || entered);
                cancel = widgets::button(ui, Kind::Quiet, None, "Cancel").clicked();
            });
        });
    if let Some(page) = again {
        let there = open_page(ctx, &page);
        if let Step::Browser { opened, .. } = &mut connect.step {
            *opened = there;
        }
    }
    if find {
        libraries.find_server();
    } else if closed || cancel {
        libraries.servers.connect = None;
    }
}
