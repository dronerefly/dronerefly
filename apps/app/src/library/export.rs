//! Files made of the chosen flights: their logs as they were imported, or a format a flight exports
//! to. One is saved where the user says, several go in a folder.

use std::path::PathBuf;
use std::sync::Arc;

use dronerefly_flight_log::{Export, Format, NoKeychains};
use dronerefly_flight_views::internal::{icons::Icon, widgets};
use dronerefly_library::{FlightRow, FlightState, Form};
use egui::Ui;

use super::panel::size;
use super::shelf::{title, Handle};
use super::work::Progress;
use super::{content, count, sentence};
use crate::flights::{self, Failed, Opened};
use crate::platform::files;

/// What a flight becomes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// The file that was imported, as it was
    Log,
    Format(Format),
}

/// What the settings leave out of the files that are made: a log stays as it was
#[derive(Debug, Clone, Copy)]
pub struct Kept {
    pub serials: bool,
    pub images: bool,
}

impl Default for Kept {
    fn default() -> Self {
        Kept {
            serials: true,
            images: true,
        }
    }
}

/// How the export of several flights ended
#[derive(Debug, Default)]
pub struct Exported {
    pub folder: PathBuf,
    pub done: usize,
    /// The flights that gave no file, and why
    pub failed: Vec<(String, String)>,
    pub stopped: bool,
}

impl Exported {
    /// What is told of it, and whether all went well
    pub fn told(&self) -> (String, bool) {
        let folder = super::bar::short_path(&self.folder);
        let mut told = format!("{} exported to {folder}.", count(self.done, "flight"));
        if let Some((name, why)) = self.failed.first() {
            let why = why.trim_end_matches('.');
            told = match self.failed.len() {
                1 => format!("{told} {name} was not: {why}."),
                more => format!("{told} {more} were not, the first one being {name}: {why}."),
            };
        }
        if self.stopped {
            told = format!("Stopped. {told}");
        }
        (told, self.failed.is_empty())
    }
}

fn log(row: &FlightRow) -> Option<&dronerefly_library::FlightFile> {
    row.files.iter().find(|file| file.form == Form::Log)
}

/// What these flights can become, in a menu: the one that was clicked
pub fn menu<'a>(rows: impl Iterator<Item = &'a FlightRow>, ui: &mut Ui) -> Option<What> {
    ui.set_width(280.0);
    let (mut flights, mut logs, mut bytes, mut ready) = (0, 0, 0, false);
    for row in rows {
        flights += 1;
        if let Some(file) = log(row) {
            logs += 1;
            bytes += file.size.unwrap_or_default();
        }
        ready |= row.state == FlightState::Ready;
    }
    let mut chosen = None;
    let mut item = |ui: &mut Ui, label: &str, detail: &str, what: What| {
        if widgets::menu_row(ui, None, label, Some(detail), false).clicked() {
            chosen = Some(what);
        }
    };
    if logs > 0 {
        let (label, mut detail) = match flights {
            1 => ("Original log", "As it was imported".to_owned()),
            _ => ("Original logs", "As they were imported".to_owned()),
        };
        if bytes > 0 {
            detail = format!("{detail}, {}", size(bytes));
        }
        item(ui, label, &detail, What::Log);
    }
    if logs > 0 && ready {
        widgets::menu_separator(ui);
    }
    // One that couldn't be read has only its log
    if ready {
        for format in Format::ALL {
            item(ui, format.title(), format.detail(), What::Format(format));
        }
    }
    if chosen.is_some() {
        ui.close();
    }
    chosen
}

/// The button that opens this menu, as wide as the panel it is in
pub fn button<'a>(rows: impl Iterator<Item = &'a FlightRow>, ui: &mut Ui) -> Option<What> {
    let icon = Some(Icon::Export);
    let response = widgets::wide_button(ui, widgets::Kind::Secondary, icon, "Export");
    let popup = egui::Popup::menu(&response).id(response.id.with("menu"));
    widgets::fitted_menu(popup, &response, true, |ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::new(0.0, 2.0);
        menu(rows, ui)
    })
    .flatten()
}

/// The file of a flight: its name and what it holds
pub async fn file(
    handle: &Handle,
    row: &FlightRow,
    what: What,
    kept: Kept,
) -> Result<(String, Vec<u8>), String> {
    let name = log(row).and_then(|file| file.name.clone());
    match what {
        What::Log => {
            if log(row).is_none() {
                return Err("the library has no log of it".to_owned());
            }
            let source = handle.library.content(&row.id, Form::Log).await;
            let source = source.map_err(|error| sentence(&error))?;
            let name = name.unwrap_or(source.name);
            Ok((files::safe_name(&name, "flight"), source.bytes))
        }
        What::Format(format) => {
            // Named after the log, as from the player
            let name = name.unwrap_or_else(|| format!("{}.log", title(row)));
            let name = files::safe_name(&format.file_name(&name), "flight");
            let (source, keychains) = content(handle, row).await?;
            let flight = match flights::open(&source, keychains, &NoKeychains).await {
                Ok(Opened::Flight(flight)) => flight,
                Ok(Opened::Waiting(_)) => return Err("its log is encrypted".to_owned()),
                Err(Failed::UnknownFormat(_)) => {
                    return Err("its log can't be read by this version".to_owned())
                }
                Err(Failed::Other(why)) => return Err(why),
            };
            let export = Export {
                serials: kept.serials,
                images: kept.images,
                ..Export::new(format)
            };
            Ok((name, flights::export(&export, &flight, None)?))
        }
    }
}

/// The files of several flights in a folder, where nothing is replaced
pub async fn all(
    handle: Handle,
    rows: Vec<FlightRow>,
    what: What,
    kept: Kept,
    folder: PathBuf,
    progress: Arc<Progress>,
) -> Exported {
    let mut exported = Exported {
        folder,
        ..Exported::default()
    };
    for (index, row) in rows.iter().enumerate() {
        let title = title(row);
        progress.at(&title);
        if !progress.tell(index, rows.len()) {
            exported.stopped = true;
            break;
        }
        let made = file(&handle, row, what, kept).await;
        let written = match made {
            Ok((name, bytes)) => files::write_new(&exported.folder, &name, &bytes).await,
            Err(why) => Err(why),
        };
        match written {
            Ok(_) => exported.done += 1,
            Err(why) => exported.failed.push((title, why)),
        }
    }
    exported
}
