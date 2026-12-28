//! In the place of the flights, a library that didn't open: why, and what can be done. Over them, a
//! server that can't be reached.

use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    theme,
    widgets::{self, Kind},
};
use dronerefly_library::LibraryError;
use dronerefly_library_remote::Away;
use egui::{Align, CornerRadius, Layout, Rect, Stroke, Ui, UiBuilder, Vec2};
use jiff::ZonedDateTime;

#[cfg(not(target_arch = "wasm32"))]
use super::on_disk::computer;
use super::screen::{buttons, day, message, title, words};
#[cfg(not(target_arch = "wasm32"))]
use super::FolderAction;
use super::{nav, Action, Libraries, ServerAction, State};

/// The height of what is said while the server can't be reached
pub const AWAY: f32 = 40.0;

/// The server can't be reached: how old what is shown is
pub fn away(ui: &mut Ui, away: Away, host: &str, actions: &mut Vec<Action>) {
    let rect = ui.max_rect();
    let line = Stroke::new(1.0, theme::line());
    // Round as the corner of the panel it is in
    let radius = CornerRadius {
        ne: theme::PANEL_RADIUS - 1,
        ..CornerRadius::ZERO
    };
    ui.painter().rect_filled(rect, radius, theme::wash_hover());
    ui.painter().hline(rect.x_range(), rect.bottom(), line);
    let icon = Rect::from_center_size(rect.left_center() + Vec2::new(23.0, 0.0), Vec2::splat(15.0));
    icons::paint(ui.painter(), icon, Icon::CloudOff, theme::warning());
    let button = "Try again";
    let mut right = rect.shrink2(Vec2::new(8.0, 0.0));
    right.min.x = right.max.x - 100.0;
    let builder = UiBuilder::new().max_rect(right);
    let builder = builder.layout(Layout::right_to_left(Align::Center));
    if widgets::button(&mut ui.new_child(builder), Kind::Quiet, None, button).clicked() {
        actions.push(ServerAction::TryAgain.into());
    }
    let seen = away.seen.map_or(String::new(), |seen| {
        format!(" This is the library as of {}.", when(seen))
    });
    let said = format!("Can't reach {host}.{seen} Nothing can be changed for now.");
    let at = egui::pos2(icon.right() + 9.0, rect.center().y);
    let room = right.left() - 8.0 - at.x;
    nav::text(
        ui.painter(),
        at,
        room,
        &said,
        theme::body(13.0),
        theme::ink(),
    );
}

/// "today, 14:32", "Dec 24, 2026, 09:10"
fn when(at: jiff::Timestamp) -> String {
    let now = ZonedDateTime::now();
    let at = at.to_zoned_datetime(now.time_zone().clone());
    let time = at.strftime("%H:%M");
    match at.date() == now.date() {
        true => format!("today, {time}"),
        false => format!("{}, {time}", day(&at, true)),
    }
}

/// A library of a server that didn't open
pub fn lost(
    ui: &mut Ui,
    error: &LibraryError,
    host: &str,
    kept: &super::Kept,
    actions: &mut Vec<Action>,
) {
    let place = kept.places.get(kept.current).cloned().unwrap_or_default();
    let name = &place.name;
    let (icon, said, why, button, action) = match error {
        LibraryError::SignedOut => (
            Icon::Cloud,
            format!("You are signed out of {host}"),
            format!("Sign in again to open “{name}” and your other libraries there."),
            "Sign in again",
            ServerAction::Connect(place.on.map(|on| on.server)).into(),
        ),
        LibraryError::NoAccess => (
            Icon::Warning,
            format!("You no longer have access to “{name}”"),
            format!("Someone who manages it on {host} can let you in again."),
            "Remove from the list",
            ServerAction::Forget.into(),
        ),
        LibraryError::Unavailable(_) => (
            Icon::CloudOff,
            format!("Can't reach {host}"),
            match cfg!(target_arch = "wasm32") {
                true => format!("“{name}” can't be opened without it. Check your network."),
                false => {
                    format!("“{name}” wasn't opened on this computer before. Check your network.")
                }
            },
            "Try again",
            Action::Retry,
        ),
        error => (
            Icon::Warning,
            format!("“{name}” can't be opened"),
            super::sentence(error),
            "Try again",
            Action::Retry,
        ),
    };
    message(ui, 260.0, |ui| {
        let (mark, _) = ui.allocate_exact_size(Vec2::splat(44.0), egui::Sense::hover());
        icons::paint(ui.painter(), mark, icon, theme::warning());
        ui.add_space(12.0);
        title(ui, &said);
        ui.add_space(4.0);
        words(ui, &why);
        ui.add_space(18.0);
        if buttons(ui, &[(Kind::Primary, None, button)]).is_some() {
            actions.push(action);
        }
    });
}

/// On the page of a server, without any library of it: why, and what can be done
pub fn nothing(libraries: &Libraries, ui: &mut Ui) -> Option<Action> {
    let host = libraries.served_by()?;
    let server = libraries.own_server();
    let page = |page: &Option<String>| Some(ServerAction::Page(page.clone()?).into());
    let account = server.and_then(|server| page(&server.page));
    let make = server.and_then(|server| page(&server.manage));
    let (icon, said, why, button, action) = match &libraries.state {
        State::Opening => return None,
        State::Closed(LibraryError::SignedOut, _) => {
            let own = libraries.servers.own.as_ref();
            let address = own.map(|own| own.remote.address().to_owned());
            (
                Icon::Cloud,
                format!("You are signed out of {host}"),
                "Sign in again to open its libraries.".to_owned(),
                "Sign in again",
                Some(ServerAction::Connect(address).into()),
            )
        }
        State::Closed(error, _) => (
            Icon::CloudOff,
            format!("Can't open the libraries of {host}"),
            super::sentence(error),
            "Try again",
            Some(Action::Retry),
        ),
        // It opens once one comes back from the page
        _ if make.is_some() => (
            Icon::Cloud,
            "No library yet".to_owned(),
            format!("The flights of {host} go in libraries, shared with those you choose."),
            "Make a library…",
            make,
        ),
        _ => (
            Icon::Cloud,
            "No library is shared with you yet".to_owned(),
            format!("Someone who manages {host} can let you in one."),
            "My account…",
            account,
        ),
    };
    let mut clicked = false;
    message(ui, 260.0, |ui| {
        let (mark, _) = ui.allocate_exact_size(Vec2::splat(44.0), egui::Sense::hover());
        icons::paint(ui.painter(), mark, icon, theme::ink_2());
        ui.add_space(12.0);
        title(ui, &said);
        ui.add_space(4.0);
        words(ui, &why);
        ui.add_space(18.0);
        clicked = action.is_some() && buttons(ui, &[(Kind::Primary, None, button)]).is_some();
    });
    action.filter(|_| clicked)
}

/// On a phone, the page of a server doesn't show its flights yet
pub fn on_a_computer(host: &str, ui: &mut Ui) {
    message(ui, 160.0, |ui| {
        title(ui, "Open it on a computer");
        ui.add_space(4.0);
        words(
            ui,
            &format!("The flights of {host} can't be shown on a phone yet."),
        );
    });
}

/// A library that didn't open: why, and what can be done
#[cfg(not(target_arch = "wasm32"))]
pub fn closed(
    ui: &mut Ui,
    error: &LibraryError,
    backups: &[jiff::civil::Date],
    kept: &super::Kept,
    actions: &mut Vec<Action>,
) {
    let place = kept.places.get(kept.current).cloned().unwrap_or_default();
    let folder = place.path.display().to_string();
    message(ui, 320.0, |ui| {
        let (mark, _) = ui.allocate_exact_size(Vec2::splat(44.0), egui::Sense::hover());
        icons::paint(ui.painter(), mark, Icon::Warning, theme::warning());
        ui.add_space(12.0);
        let show = (Kind::Secondary, None, crate::platform::files::SHOW_FOLDER);
        match error {
            LibraryError::Damaged(_) => {
                title(ui, &format!("“{}” can't be opened", place.name));
                ui.add_space(4.0);
                words(
                    ui,
                    "Its database is damaged. The logs are files of their own, beside it.",
                );
                ui.add_space(14.0);
                let text = match backups.first() {
                    Some(day) => format!(
                        "It can be made again from its backup of {}, and from the logs added \
                         since. Names, tags and notes written after that day may be lost.",
                        day.strftime("%B %-d, %Y")
                    ),
                    None => "It has no backup: it can be made again from the logs alone, \
                             without the names, tags nor notes."
                        .to_owned(),
                };
                words(ui, &text);
                ui.add_space(18.0);
                match buttons(ui, &[(Kind::Primary, None, "Repair the library"), show]) {
                    Some(0) => actions.push(FolderAction::Repair.into()),
                    Some(_) => actions.push(FolderAction::ShowFolder(place.path).into()),
                    None => {}
                }
                ui.add_space(12.0);
                let kept = "The damaged database is kept beside: nothing is erased.";
                let kept = egui::RichText::new(kept).font(theme::body(12.5));
                ui.label(kept.color(theme::ink_3()));
            }
            LibraryError::InUse(by) if by == computer() => {
                title(ui, &format!("“{}” is already open", place.name));
                ui.add_space(4.0);
                words(
                    ui,
                    "Another window of the app has it. Close that one first.",
                );
                ui.add_space(18.0);
                if buttons(ui, &[(Kind::Primary, None, "Try again")]).is_some() {
                    actions.push(Action::Retry);
                }
            }
            LibraryError::InUse(by) => {
                title(ui, &format!("“{}” is open on another computer", place.name));
                ui.add_space(4.0);
                words(
                    ui,
                    &format!(
                        "{by} has it open, or left it so. Changing it from two computers at once \
                         can damage it."
                    ),
                );
                ui.add_space(18.0);
                let choices = [
                    (Kind::Primary, None, "Try again"),
                    (Kind::Secondary, None, "Open anyway"),
                ];
                match buttons(ui, &choices) {
                    Some(0) => actions.push(Action::Retry),
                    Some(_) => actions.push(FolderAction::TakeOver.into()),
                    None => {}
                }
            }
            error => {
                title(ui, &format!("“{}” can't be opened", place.name));
                ui.add_space(4.0);
                let why = match error {
                    LibraryError::Unavailable(_) => {
                        "Its folder isn't there. If it is on another disk, connect it.".to_owned()
                    }
                    error => super::sentence(error),
                };
                words(ui, &why);
                words(ui, &folder);
                ui.add_space(18.0);
                if buttons(ui, &[(Kind::Primary, None, "Try again")]).is_some() {
                    actions.push(Action::Retry);
                }
            }
        }
    });
}
