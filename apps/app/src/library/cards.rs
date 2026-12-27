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
use super::servers::{Step, Why};
use super::work::Report;
use super::{count, thousands, Action, Keep, Libraries};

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
    clash(libraries, ctx);
    elsewhere(libraries, ctx);
    connect(libraries, ctx);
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
        under = format!("{under}: {file}");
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
        let large = !report.too_large.is_empty();
        let more = large.then_some("Add elsewhere…");
        if line(ui, Icon::Warning, theme::error(), said, more) {
            let files = std::mem::take(&mut report.too_large);
            let what = match files.len() {
                1 => "This log is".to_owned(),
                n => format!("These {} are", count(n, "log")),
            };
            let why = format!("{what} over the size that {name} takes.");
            actions.push(Action::Elsewhere(files, why));
        }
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
            let label = RichText::new("Location").font(theme::medium(13.0));
            ui.label(label.color(theme::ink()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let other = widgets::button(ui, Kind::Secondary, None, "Another location…");
                elsewhere = other.clicked();
            });
        });
        ui.add_space(6.0);
        // Whole, on several lines if need be
        if let Some(folder) = new.folder.as_ref().or(libraries.disk.folder.as_ref()) {
            let path = RichText::new(short_path(folder)).font(theme::body(12.0));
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
        libraries.pick_folder(super::For::NewPlace, "Where to make the library");
    } else if closed || answer.is_some() {
        let new = libraries.new.take();
        if let (Some(new), Some(true)) = (new, answer) {
            libraries.create(new.name.trim(), new.folder);
        }
    }
}

/// A line to choose, with its round mark: whether it was clicked
fn choice(ui: &mut Ui, on: bool, label: &str, detail: &str) -> bool {
    let size = Vec2::new(ui.available_width(), 34.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let role = egui::Role::RadioButton;
    response.widget_info(|| egui::WidgetInfo::selected(role, true, on, label));
    let painter = ui.painter();
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    if on {
        painter.rect_filled(rect, radius, theme::wash_selected());
    } else if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, radius, theme::wash_hover());
    }
    let mark = rect.left_center() + Vec2::new(17.0, 0.0);
    let ink = if on { theme::accent() } else { theme::ink_3() };
    painter.circle_stroke(mark, 6.5, Stroke::new(1.5, ink));
    if on {
        painter.circle_filled(mark, 3.5, ink);
    }
    let at = rect.right_center() - Vec2::new(10.0, 0.0);
    let small = theme::body(12.0);
    let detail = painter.text(at, Align2::RIGHT_CENTER, detail, small, theme::ink_3());
    let at = rect.left_center() + Vec2::new(33.0, 0.0);
    let room = detail.left() - 8.0 - at.x;
    super::nav::text(painter, at, room, label, theme::body(13.0), theme::ink());
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Notes changed here and by someone else: which are kept
fn clash(libraries: &mut Libraries, ctx: &egui::Context) {
    /// How tall each text may be, before it scrolls
    const NOTES: f32 = 110.0;
    let shelf = match &libraries.state {
        super::State::Open(shelf) => Some(shelf),
        _ => None,
    };
    let Some(clash) = libraries.clashes.first_mut() else {
        return;
    };
    let flight = shelf.and_then(|shelf| shelf.row(&clash.id));
    let name = flight.map_or("This flight".to_owned(), super::shelf::Row::title);
    let yours = clash.edit.set.notes.clone().unwrap_or_default();
    let title = "Someone changed these notes too";
    let (closed, kept) = dialog(ctx, "library notes", title, |ui| {
        let said = format!("{name}: both of you wrote its notes at the same time.");
        ui.add(egui::Label::new(text(said, theme::ink_2())).wrap());
        for (label, notes) in [("Yours", &yours), ("Theirs", &clash.theirs)] {
            ui.add_space(12.0);
            let said = RichText::new(label).font(theme::medium(12.0));
            ui.label(said.color(theme::ink_3()));
            ui.add_space(4.0);
            Frame::new()
                .fill(theme::chrome())
                .corner_radius(CornerRadius::same(theme::CONTROL_RADIUS))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt(label)
                        .max_height(NOTES)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let empty = notes.trim().is_empty();
                            let (said, ink) = match empty {
                                true => ("Empty", theme::ink_4()),
                                false => (&**notes, theme::ink()),
                            };
                            ui.add(egui::Label::new(text(said, ink)).wrap());
                        });
                });
        }
        ui.add_space(14.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        for (keep, label, detail) in [
            (Keep::Both, "Keep both", "One under the other"),
            (Keep::Yours, "Keep yours", ""),
            (Keep::Theirs, "Keep theirs", ""),
        ] {
            if choice(ui, clash.keep == keep, label, detail) {
                clash.keep = keep;
            }
        }
        ui.add_space(16.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            widgets::button(ui, Kind::Primary, None, "Keep").clicked()
        })
        .inner
    });
    // Closed without a choice, nothing is lost
    let keep = if kept { clash.keep } else { Keep::Both };
    if closed || kept {
        libraries.settle_clash(keep);
    }
}

/// Where the logs go that the current library doesn't take
fn elsewhere(libraries: &mut Libraries, ctx: &egui::Context) {
    let destinations: Vec<(usize, String, String)> = (libraries.destinations().into_iter())
        .map(|index| {
            let place = &libraries.kept.places[index];
            let server = libraries.server_of(place);
            let on = server.map_or("This computer".to_owned(), |server| server.host.clone());
            (index, place.name.clone(), on)
        })
        .collect();
    let name = libraries.name().to_owned();
    let Some(elsewhere) = &mut libraries.elsewhere else {
        return;
    };
    let (closed, answer) = dialog(ctx, "library elsewhere", "Where should it go?", |ui| {
        let why = match &elsewhere.why {
            Why::ReadOnly => format!("You can look at {name}, but not add flights to it."),
            Why::NotOpen => format!("{name} can't take flights for now: it can't be reached."),
            Why::Refused(why) => why.clone(),
        };
        ui.add(egui::Label::new(text(why, theme::ink_2())).wrap());
        ui.add_space(12.0);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            egui::ScrollArea::vertical()
                .max_height(220.0)
                .show(ui, |ui| {
                    for (index, name, on) in &destinations {
                        if choice(ui, elsewhere.to == Some(*index), name, on) {
                            elsewhere.to = Some(*index);
                        }
                    }
                    let new = "A new library";
                    if destinations.is_empty() && choice(ui, true, new, "This computer") {
                        elsewhere.to = None;
                    }
                });
        });
        if elsewhere.why == Why::ReadOnly && !destinations.is_empty() {
            ui.add_space(10.0);
            let label = format!("Do the same each time in {name}");
            tick(ui, &mut elsewhere.same, &label);
        }
        ui.add_space(16.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, Kind::Primary, None, "Add it there").clicked() {
                return Some(true);
            }
            let cancel = widgets::button(ui, Kind::Quiet, None, "Cancel").clicked();
            cancel.then_some(false)
        })
        .inner
    });
    match answer {
        Some(true) => libraries.chosen_where(),
        Some(false) => libraries.nowhere(),
        None if closed => libraries.nowhere(),
        None => {}
    }
}

/// A box to tick, with its text
fn tick(ui: &mut Ui, on: &mut bool, label: &str) {
    let size = Vec2::new(ui.available_width(), 24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let role = egui::Role::CheckBox;
    response.widget_info(|| egui::WidgetInfo::selected(role, true, *on, label));
    let place = rect.left_center() + Vec2::new(17.0, 0.0);
    let place = egui::Rect::from_center_size(place, Vec2::splat(14.0));
    super::list::check_box(ui.painter(), place, *on);
    let at = rect.left_center() + Vec2::new(33.0, 0.0);
    let room = rect.right() - at.x;
    super::nav::text(
        ui.painter(),
        at,
        room,
        label,
        theme::body(13.0),
        theme::ink_2(),
    );
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        *on = !*on;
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
    let (closed, ()) = dialog(ctx, "library server", &title, |ui| {
        if let Step::Browser { page, .. } = &connect.step {
            let said = "Its page is open in your browser. Sign in there, and come back: the \
                        libraries will be here.";
            ui.add(egui::Label::new(text(said, theme::ink_2())).wrap());
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(theme::ink_3()));
                ui.label(text("Waiting for the browser…", theme::ink_3()));
            });
            ui.add_space(18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let open = Some(Icon::External);
                if widgets::button(ui, Kind::Secondary, open, "Open the page again").clicked() {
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
        ctx.open_url(egui::OpenUrl::new_tab(page));
    }
    if find {
        libraries.find_server();
    } else if closed || cancel {
        libraries.servers.connect = None;
    }
}
