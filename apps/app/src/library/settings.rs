//! The page of the libraries in the settings: where each is, and what can be done with it

use dronerefly_flight_views::internal::widgets::{self, Kind};
use dronerefly_library::{LibraryError, Rights};
use egui::Ui;
#[cfg(not(target_arch = "wasm32"))]
use egui::{Align, Layout, Margin, RichText, Vec2};

#[cfg(not(target_arch = "wasm32"))]
use super::bar::short_path;
#[cfg(not(target_arch = "wasm32"))]
use super::panel::size;
use super::places::OnServer;
#[cfg(not(target_arch = "wasm32"))]
use super::FolderAction;
use super::{count, sentence, Action, Libraries, ServerAction, State};
use crate::dialogs::settings::{card, failed_row, gap, line, row};
#[cfg(not(target_arch = "wasm32"))]
use crate::platform::files::SHOW_FOLDER;
#[cfg(not(target_arch = "wasm32"))]
use dronerefly_flight_views::internal::theme;

#[cfg(not(target_arch = "wasm32"))]
fn text(ui: &mut Ui, text: &str, ink: egui::Color32) {
    let text = RichText::new(text).font(theme::body(12.5)).color(ink);
    ui.add(egui::Label::new(text).wrap());
}

/// One library at a time, the one that is open: another is chosen over it, as in the left
/// panel
pub fn ui(libraries: &mut Libraries, ui: &mut Ui) -> Vec<Action> {
    let mut actions = Vec::new();
    let current = libraries.kept.current;
    if let Some(place) = libraries.kept.places.get(current).cloned() {
        actions.extend(super::bar::chosen(libraries, ui));
        ui.add_space(8.0);
        if let Some(on) = &place.on {
            on_server(libraries, on, ui, &mut actions);
            return actions;
        }
        #[cfg(target_arch = "wasm32")]
        session(libraries, ui, &mut actions);
        #[cfg(not(target_arch = "wasm32"))]
        card(ui, |ui| {
            // What is typed in one isn't the next one's
            ui.push_id(&place.path, |ui| open(libraries, ui, &mut actions));
            line(ui);
            // As the rows over it, with the whole width for the path
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                let title = RichText::new("Path").font(theme::medium(13.0));
                ui.label(title.color(theme::ink()));
                let path = RichText::new(short_path(&place.path)).font(theme::body(12.0));
                ui.add(egui::Label::new(path.color(theme::ink_3())).wrap());
            });
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                let button = |ui: &mut Ui, label: &str| {
                    widgets::button(ui, Kind::Secondary, None, label).clicked()
                };
                if button(ui, SHOW_FOLDER) {
                    actions.push(FolderAction::ShowFolder(place.path.clone()).into());
                }
                if libraries.shelf().is_some() {
                    let free = libraries.work.is_none();
                    ui.add_enabled_ui(free, |ui| {
                        if button(ui, "Save a copy…") {
                            actions.push(FolderAction::SaveCopy.into());
                        }
                        if button(ui, "Move…") {
                            actions.push(FolderAction::Move.into());
                        }
                    });
                }
            });
            if libraries.can_remove() {
                line(ui);
                remove(libraries, ui, &mut actions);
            }
        });
    }
    actions
}

/// The library of the page: nothing to set, but where flights can be kept
#[cfg(target_arch = "wasm32")]
fn session(libraries: &Libraries, ui: &mut Ui, actions: &mut Vec<Action>) {
    let info = libraries
        .shelf()
        .and_then(|shelf| shelf.facts.info.as_ref());
    let flights = info.and_then(|info| info.count).unwrap_or_default();
    card(ui, |ui| {
        let detail = "Nothing is saved. Flights are cleared when you close or reload this page.";
        row(ui, &count(flights as usize, "flight"), detail, |_| {});
        line(ui);
        let detail = "Its libraries keep your flights, with their names, tags and notes.";
        row(ui, "DroneRefly server", detail, |ui| {
            if widgets::button(ui, Kind::Secondary, None, "Connect…").clicked() {
                actions.push(ServerAction::Connect(None).into());
            }
        });
    });
}

/// A library of a server: what the user is there, and what is kept of it here
fn on_server(libraries: &mut Libraries, on: &OnServer, ui: &mut Ui, actions: &mut Vec<Action>) {
    let server = libraries.server().cloned().unwrap_or_default();
    let button =
        |ui: &mut Ui, label: &str| widgets::button(ui, Kind::Secondary, None, label).clicked();
    card(ui, |ui| {
        let shelf = match &libraries.state {
            State::Open(shelf) => Some(shelf),
            _ => None,
        };
        let info = shelf.and_then(|shelf| shelf.facts.info.as_ref());
        let flights = info.and_then(|info| info.count);
        let flights = flights.map_or(libraries.name().to_owned(), |n| count(n as usize, "flight"));
        let role = match (&libraries.state, info) {
            (State::Closed(error, _), _) => sentence(error),
            (_, None) => "Opening…".to_owned(),
            (_, Some(info)) => rights(info.can).to_owned(),
        };
        let control = |ui: &mut Ui| {
            if let Some(manage) = &on.manage {
                if button(ui, "Manage…") {
                    actions.push(ServerAction::Page(manage.clone()).into());
                }
            }
        };
        // To be signed out is no failure
        match &libraries.state {
            State::Closed(error, _) if !matches!(error, LibraryError::SignedOut) => {
                failed_row(ui, &flights, &role, control);
            }
            _ => row(ui, &flights, &role, control),
        }
        if info.is_some_and(|info| !info.can.add) {
            gap(ui);
            instead(libraries, ui, actions);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if libraries.shelf().is_some() {
            let shown = &mut libraries.settings;
            if !shown.measured && !shown.measuring {
                actions.push(FolderAction::Measure.into());
            }
            gap(ui);
            let kept = match shown.size {
                Some(bytes) => format!(
                    "{} on this computer, to open it faster and offline.",
                    size(bytes)
                ),
                None => "To open it faster and offline.".to_owned(),
            };
            row(ui, "Local cache", &kept, |ui| {
                if button(ui, "Clear") {
                    actions.push(ServerAction::ClearKept.into());
                }
            });
        }
    });
    card(ui, |ui| {
        let signed_out = matches!(libraries.state, State::Closed(LibraryError::SignedOut, _));
        let who = match &server.account {
            _ if signed_out => "Signed out".to_owned(),
            Some(account) => format!("Signed in as {account}"),
            None => "Signed in".to_owned(),
        };
        row(ui, &server.host, &who, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if signed_out {
                if button(ui, "Sign in…") {
                    actions.push(ServerAction::Connect(Some(server.address.clone())).into());
                }
                return;
            }
            if button(ui, "Sign out") {
                actions.push(ServerAction::SignOut.into());
            }
            if let Some(page) = &server.page {
                if button(ui, "Account…") {
                    actions.push(ServerAction::Page(page.clone()).into());
                }
            }
        });
        line(ui);
        let detail = "Signs out, and takes its libraries off the list. They stay on the server.";
        row(ui, "Remove the server", detail, |ui| {
            if button(ui, "Remove…") {
                actions.push(ServerAction::RemoveServer.into());
            }
        });
    });
}

/// What the user may do in a library
fn rights(can: Rights) -> &'static str {
    match (can.edit, can.add) {
        (true, _) => "You can add flights, and change them all.",
        (false, true) => "You can add flights, and change your own.",
        (false, false) => "You can look at the flights.",
    }
}

/// Where the logs go that this library doesn't take
fn instead(libraries: &Libraries, ui: &mut Ui, actions: &mut Vec<Action>) {
    let places = &libraries.kept.places;
    let to = libraries.destinations();
    let mut names = vec!["Ask each time"];
    names.extend(to.iter().map(|index| &*places[*index].name));
    let place = &places[libraries.kept.current];
    let chosen = to
        .iter()
        .position(|index| Some(&places[*index].path) == place.instead.as_ref());
    let chosen = chosen.map_or(0, |at| at + 1);
    let detail = "This library takes none from you.";
    row(ui, "Logs you open go to", detail, |ui| {
        if let Some(at) = widgets::dropdown(ui, "library instead", &names, chosen) {
            let to = at.checked_sub(1).map(|at| places[to[at]].path.clone());
            actions.push(ServerAction::Instead(to).into());
        }
    });
}

/// The ways to be rid of a library, each confirmed
#[cfg(not(target_arch = "wasm32"))]
fn remove(libraries: &Libraries, ui: &mut Ui, actions: &mut Vec<Action>) {
    let detail = "Unlink it and keep its folder, or delete all of it from the disk.";
    row(ui, "Remove the library", detail, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_enabled_ui(libraries.work.is_none(), |ui| {
            // One that doesn't open is only unlinked: nobody knows who has it, nor what is in it
            if libraries.shelf().is_some()
                && widgets::button(ui, Kind::Danger, None, "Delete…").clicked()
            {
                actions.push(FolderAction::DeleteLibrary.into());
            }
            if widgets::button(ui, Kind::Secondary, None, "Unlink…").clicked() {
                actions.push(FolderAction::Unlink(libraries.kept.current).into());
            }
        });
    });
}

/// The library that is open: its name, its size, and the check of its files
#[cfg(not(target_arch = "wasm32"))]
fn open(libraries: &mut Libraries, ui: &mut Ui, actions: &mut Vec<Action>) {
    let name = libraries.name().to_owned();
    let free = libraries.work.is_none();
    let shelf = match &libraries.state {
        State::Open(shelf) => shelf,
        State::Closed(error, _) => return text(ui, &sentence(error), theme::error()),
        State::Opening | State::Away => return text(ui, "Opening…", theme::ink_3()),
    };
    let flights = shelf.facts.info.as_ref().and_then(|info| info.count);
    let backup = shelf
        .handle
        .on_disk
        .as_ref()
        .map(|on_disk| on_disk.backups());
    let shown = &mut libraries.settings;
    if !shown.measured && !shown.measuring {
        actions.push(FolderAction::Measure.into());
    }

    row(
        ui,
        "Name",
        "Of the library, on all the computers that open it.",
        |ui| {
            let typed = shown.name.get_or_insert_with(|| name.clone());
            let input = ui.add(
                egui::TextEdit::singleline(typed)
                    .align(egui::Align2::LEFT_CENTER)
                    .font(theme::body(13.0))
                    .margin(Margin::symmetric(10, 6))
                    .desired_width(170.0),
            );
            if input.lost_focus() {
                let typed = shown.name.take().unwrap_or_default();
                if !typed.trim().is_empty() && typed.trim() != name {
                    actions.push(FolderAction::Rename(typed.trim().to_owned()).into());
                }
            } else if !input.has_focus() {
                shown.name = None;
            }
        },
    );
    gap(ui);
    let mut detail = flights.map_or(String::new(), |n| count(n as usize, "flight"));
    if let Some(bytes) = shown.size {
        detail = format!("{detail}, {}", size(bytes));
    }
    let backed = match backup {
        Some(Ok(days)) => match days.first() {
            Some(day) => format!("Last backup on {}.", day.strftime("%B %-d, %Y")),
            None => "Backed up before the first change of each day.".to_owned(),
        },
        _ => String::new(),
    };
    row(ui, &detail, &backed, |_| {});
    gap(ui);
    row(
        ui,
        "Check the files",
        "Reads every log, and tells which are missing or damaged. It changes nothing.",
        |ui| {
            ui.add_enabled_ui(free, |ui| {
                if widgets::button(ui, Kind::Secondary, None, "Check").clicked() {
                    actions.push(FolderAction::Check.into());
                }
            });
        },
    );
    let Some(check) = &shown.check else {
        return;
    };
    ui.add_space(10.0);
    if check.missing.is_empty() && check.damaged.is_empty() && check.unknown.is_empty() {
        return text(ui, "All the files are there, and whole.", theme::success());
    }
    for (paths, what) in [(&check.missing, "missing"), (&check.damaged, "damaged")] {
        if paths.is_empty() {
            continue;
        }
        let said = format!(
            "{} {what}. Import the log again to bring it back:",
            count(paths.len(), "file")
        );
        text(ui, &said, theme::warning());
        for file in paths.iter().take(8) {
            text(ui, &file.path, theme::ink_3());
        }
        if paths.len() > 8 {
            text(ui, &format!("and {} more", paths.len() - 8), theme::ink_3());
        }
    }
    if !check.unknown.is_empty() {
        let files = count(check.unknown.len(), "file");
        text(
            ui,
            &format!("{files} of no flight in the library"),
            theme::ink_2(),
        );
        ui.add_space(6.0);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            if widgets::button(ui, Kind::Secondary, None, "Add their flights").clicked() {
                actions.push(FolderAction::Adopt(check.unknown.clone()).into());
            }
        });
    }
}
