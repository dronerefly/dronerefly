//! The page of the libraries in the settings: where each is, and what can be done with it

use dronerefly_flight_views::internal::{
    theme,
    widgets::{self, Kind},
};
use egui::{Align, Layout, Margin, RichText, Ui, Vec2};

use super::bar::short_path;
use super::panel::size;
use super::{count, sentence, Action, Libraries, State};
use crate::dialogs::settings::{card, gap, line, row};
use crate::platform::files::SHOW_FOLDER;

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
                    actions.push(Action::ShowFolder(place.path.clone()));
                }
                if libraries.shelf().is_some() {
                    let free = libraries.work.is_none();
                    ui.add_enabled_ui(free, |ui| {
                        if button(ui, "Save a copy…") {
                            actions.push(Action::SaveCopy);
                        }
                        if button(ui, "Move…") {
                            actions.push(Action::Move);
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

/// The ways to be rid of a library, each confirmed
fn remove(libraries: &Libraries, ui: &mut Ui, actions: &mut Vec<Action>) {
    let detail = "Unlink it and keep its folder, or delete all of it from the disk.";
    row(ui, "Remove the library", detail, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_enabled_ui(libraries.work.is_none(), |ui| {
            // One that doesn't open is only unlinked: nobody knows who has it, nor what is in it
            if libraries.shelf().is_some()
                && widgets::button(ui, Kind::Danger, None, "Delete…").clicked()
            {
                actions.push(Action::DeleteLibrary);
            }
            if widgets::button(ui, Kind::Secondary, None, "Unlink…").clicked() {
                actions.push(Action::Unlink(libraries.kept.current));
            }
        });
    });
}

/// The library that is open: its name, its size, and the check of its files
fn open(libraries: &mut Libraries, ui: &mut Ui, actions: &mut Vec<Action>) {
    let name = libraries.name().to_owned();
    let free = libraries.work.is_none();
    let shelf = match &libraries.state {
        State::Open(shelf) => shelf,
        State::Closed(error, _) => return text(ui, &sentence(error), theme::warning()),
        State::Opening | State::Away => return text(ui, "Opening…", theme::ink_3()),
    };
    let flights = shelf.facts.info.as_ref().and_then(|info| info.count);
    let backup = shelf.handle.local.as_ref().map(|local| local.backups());
    let shown = &mut libraries.settings;
    if shown.size.is_none() && !shown.measuring {
        actions.push(Action::Measure);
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
                    actions.push(Action::Rename(typed.trim().to_owned()));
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
                    actions.push(Action::Check);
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
                actions.push(Action::Adopt(check.unknown.clone()));
            }
        });
    }
}
