//! What only the libraries of this computer have: a folder. Opening one, making one, moving, copying,
//! repairing, checking and erasing it, and its backups.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use dronerefly_flight_log::{Keychains, TimeZones};
use dronerefly_flight_views::internal::widgets::Tone;
use dronerefly_library::{FlightState, LibraryError, Readers, Zones};
use dronerefly_library_local::{
    backup_days, delete_library, move_library, recover, save_copy, Check, LocalLibrary, Opening,
};

pub(super) use dronerefly_library_local::is_library;

use super::bar::short_path;
use super::places::Place;
use super::servers::{Secrets, Servers};
use super::shelf::{Handle, Shelf};
use super::{
    count, limited, sentence, Action, Asked, Clash, Confirm, Confirmed, Done, Keep, Kept,
    Libraries, State,
};
use crate::platform::files;

/// The libraries of this computer, besides the list of them
#[derive(Default)]
pub(super) struct Disk {
    /// Where the app keeps the libraries it makes: not the user's own in a test nor a capture
    pub folder: Option<PathBuf>,
    /// The libraries that jobs may still hold: one is opened once
    held: Vec<(PathBuf, Weak<LocalLibrary>)>,
}

/// The library made at the first launch
pub(super) const FIRST: &str = "My flights";

/// What a screen asks of a library in a folder: the one that is open, but where it is said
#[derive(Debug, Clone)]
pub enum FolderAction {
    /// Though another computer has it open
    TakeOver,
    Repair,
    New,
    OpenFolder,
    Rename(String),
    ShowFolder(PathBuf),
    SaveCopy,
    Move,
    Check,
    Adopt(Vec<String>),
    Measure,
    /// Takes a library off the list, once confirmed: its folder stays
    Unlink(usize),
    /// The one that is open, off the list and off the disk, once confirmed
    DeleteLibrary,
}

impl From<FolderAction> for Action {
    fn from(action: FolderAction) -> Action {
        Action::Folder(action)
    }
}

/// A library being named, new or not
pub struct NewLibrary {
    pub name: String,
    /// The folder it goes in, the app's own when none
    pub folder: Option<PathBuf>,
    pub focus: bool,
}

/// What the settings show of the library that is open
#[derive(Default)]
pub struct Shown {
    pub serial: u64,
    pub size: Option<u64>,
    pub measuring: bool,
    /// Nothing changed since the size was asked
    pub measured: bool,
    pub check: Option<Check>,
    pub name: Option<String>,
    /// That it couldn't be backed up was told
    pub backup_told: bool,
}

/// What a library has more when it is in a folder of this computer
#[derive(Clone)]
pub struct OnDisk(Arc<LocalLibrary>);

impl OnDisk {
    pub fn keychains(&self, id: &str) -> Option<Keychains> {
        self.0.library().keychains(id).ok()?
    }

    pub fn size(&self) -> Result<u64, LibraryError> {
        self.0.size()
    }

    /// The days of its backups, the last first
    pub fn backups(&self) -> Result<Vec<jiff::civil::Date>, LibraryError> {
        self.0.backups()
    }

    /// Reads again the logs that waited or failed, for a key set since or a better reader. How many
    /// could be read.
    pub async fn read_again(&self) -> Result<usize, LibraryError> {
        let library = self.0.library();
        let mut read = 0;
        for id in library.to_read_again()? {
            match library.read_again(&id).await {
                Ok(row) => read += usize::from(row.state == FlightState::Ready),
                // Erased since, or its file is missing: the check of the library tells which
                Err(LibraryError::NotFound(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(read)
    }
}

impl Handle {
    pub fn on_disk(local: Arc<LocalLibrary>) -> Handle {
        Handle {
            on_disk: Some(OnDisk(local.clone())),
            ..Handle::new(local.library().clone())
        }
    }
}

/// What a folder is asked for
#[derive(Clone, Copy)]
pub(super) enum For {
    Opening,
    NewPlace,
    Copy,
    Move,
}

/// The ends of what was asked of a folder
pub(super) enum Told {
    Opened(
        u64,
        PathBuf,
        Result<Arc<LocalLibrary>, LibraryError>,
        Vec<jiff::civil::Date>,
    ),
    Folder(For, Option<PathBuf>),
    Size(u64, Result<u64, LibraryError>),
    Copied(Result<(PathBuf, usize), LibraryError>),
    Moved(
        u64,
        PathBuf,
        PathBuf,
        Result<Arc<LocalLibrary>, LibraryError>,
    ),
    Repaired(
        u64,
        PathBuf,
        Result<(Arc<LocalLibrary>, usize), LibraryError>,
    ),
    /// The library that was in this folder
    Deleted(PathBuf, Result<(), LibraryError>),
    Checked(u64, Result<Check, LibraryError>),
    Adopted(u64, Result<usize, LibraryError>),
}

impl Libraries {
    /// The libraries of the user, the last one being opened
    pub fn new(ctx: &egui::Context, kept: Kept) -> Libraries {
        let mut libraries = Libraries::closed(ctx, kept);
        let folder = libraries_folder();
        libraries.disk.folder.clone_from(&folder);
        let cache = files::cache_folder().or_else(files::data_folder);
        let cache = cache.map(|cache| cache.join("servers"));
        libraries.servers = Servers::new(Secrets::System, cache);
        libraries.trim_kept();
        if libraries.kept.places.is_empty() {
            // None at the first launch, or when what the app keeps was lost: those are still there
            if let Some(folder) = &folder {
                libraries.kept.places = found_in(folder);
                if libraries.kept.places.is_empty() {
                    libraries.kept.places = vec![Place {
                        name: FIRST.into(),
                        path: folder.join(FIRST),
                        ..Place::default()
                    }];
                }
            }
        }
        let own = folder.map(|folder| folder.join(FIRST));
        let last = libraries.kept.places.len().max(1) - 1;
        libraries.kept.current = libraries.kept.current.min(last);
        if let Some(place) = libraries.kept.places.get(libraries.kept.current) {
            let create = own.as_ref() == Some(&place.path) && !place.path.exists();
            libraries.open(false, create.then(|| place.name.clone()));
            libraries.asked.push(Asked::Save);
        }
        libraries
    }

    /// One library alone, in a folder where it is made if need be: for the captures
    pub fn only(ctx: &egui::Context, path: PathBuf) -> Libraries {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let place = Place {
            name: name.into_owned(),
            path: path.clone(),
            ..Place::default()
        };
        let kept = Kept {
            places: vec![place],
            ..Kept::default()
        };
        let mut libraries = Libraries::closed(ctx, kept);
        libraries.disk.folder = path.parent().map(Path::to_owned);
        let words = |name: &str| {
            let words = std::env::var(name).ok()?;
            Some(words.split(',').map(str::to_owned).collect::<Vec<_>>())
        };
        if let Some(has) = words("VIEWER_LIBRARY_HAS") {
            let can = words("VIEWER_LIBRARY_CAN").unwrap_or_default();
            libraries.limits = Some((has.into(), can.into()));
        }
        let create = (!is_library(&path)).then(|| FIRST.to_owned());
        libraries.open(false, create);
        libraries
    }

    /// The app ends: what was typed is kept before it does, and the library is closed
    pub fn end(&mut self) {
        if let Some(work) = &self.work {
            work.progress.stop();
        }
        let current = self.kept.places.get(self.kept.current);
        let current = current.map(|place| place.path.clone());
        let clashes = std::mem::take(&mut self.clashes);
        if let Some(shelf) = self.shelf_mut() {
            let library = shelf.handle.library.clone();
            let mut last = Vec::new();
            for clash in clashes {
                if Some(&clash.library) == current.as_ref() {
                    last.push((clash.id.clone(), clash.settled(Keep::Both)));
                }
            }
            if let Some(edit) = shelf.draft.take() {
                last.push((shelf.draft.id.clone(), edit));
            }
            for (id, edit) in last {
                let ids = [id];
                let changed = pollster::block_on(library.edit(&ids, &edit));
                // Nobody is there to choose
                if let Err(LibraryError::Conflict { notes: theirs }) = changed {
                    let [id] = ids;
                    let clash = Clash {
                        library: PathBuf::new(),
                        id: id.clone(),
                        edit,
                        theirs,
                        keep: Keep::Both,
                    };
                    let edit = clash.settled(Keep::Both);
                    let _ = pollster::block_on(library.edit(&[id], &edit));
                }
            }
        }
        self.servers.connect = None;
        self.state = State::Away;
    }

    /// Does what a screen asks of a library in a folder
    pub(super) fn act_on_folder(&mut self, action: FolderAction) {
        match action {
            FolderAction::TakeOver => self.open(true, None),
            FolderAction::Repair => self.repair(),
            FolderAction::New => {
                self.new = Some(NewLibrary {
                    name: String::new(),
                    folder: None,
                    focus: true,
                });
            }
            FolderAction::OpenFolder => self.pick_folder(For::Opening, "Open a library's folder"),
            FolderAction::Rename(name) => self.rename(name),
            FolderAction::ShowFolder(folder) => {
                if let Err(error) = files::show_folder(&folder) {
                    self.toast(error, Tone::Error);
                }
            }
            FolderAction::SaveCopy => self.pick_folder(For::Copy, "Where to save the copy"),
            FolderAction::Move => self.pick_folder(For::Move, "Where to move the library"),
            FolderAction::Check => self.check(),
            FolderAction::Adopt(files) => self.adopt(files),
            FolderAction::Measure => {
                self.settings.measuring = true;
                self.settings.measured = true;
                let place = self.kept.places.get(self.kept.current);
                let folder = place.map(|place| place.path.clone()).unwrap_or_default();
                self.ask(|handle, serial| async move {
                    let size = match handle.on_disk {
                        Some(on_disk) => on_disk.size(),
                        None => Ok(dronerefly_library_remote::cache::size(&folder)),
                    };
                    Done::Disk(Told::Size(serial, size))
                });
            }
            FolderAction::Unlink(index) => {
                let place = self.kept.places.get(index).filter(|_| self.can_remove());
                self.confirm = place.map(|place| Confirm::unlink(place, self.is_only()));
            }
            FolderAction::DeleteLibrary => {
                let Some(shelf) = self.shelf().filter(|_| self.can_remove()) else {
                    return;
                };
                let flights = shelf.facts.info.as_ref().and_then(|info| info.count);
                let Some(place) = self.kept.places.get(self.kept.current) else {
                    return;
                };
                self.confirm = Some(Confirm::library(place, flights, self.is_only()));
            }
        }
    }

    pub(super) fn is_only(&self) -> bool {
        self.kept.places.len() == 1
    }

    /// Whether a library can go: there is always one, so the last leaves its place to a new one
    pub(super) fn can_remove(&self) -> bool {
        !self.is_only() || self.disk.folder.is_some()
    }

    /// Takes a library off the list, and opens another one if it was the current one, new when there
    /// is no other. Gives its name.
    pub(super) fn take_off(&mut self, index: usize) -> String {
        let name = self.kept.places.remove(index).name;
        self.asked.push(Asked::Save);
        if self.kept.places.is_empty() {
            self.kept.current = 0;
            self.create(FIRST, None);
        } else if index == self.kept.current {
            self.kept.current = 0;
            self.open(false, None);
        } else if index < self.kept.current {
            self.kept.current -= 1;
        }
        name
    }

    /// Takes the library of this folder off the list
    pub(super) fn unlink(&mut self, path: &Path) {
        let index = self.kept.places.iter().position(|place| place.path == path);
        let Some(index) = index.filter(|_| self.can_remove()) else {
            return;
        };
        self.keep_typed();
        let name = self.take_off(index);
        let said = format!("{name} unlinked. Its folder is still on the disk.");
        self.toast(said, Tone::Neutral);
    }

    fn add_place(&mut self, name: String, path: PathBuf) {
        self.keep_typed();
        self.kept.places.push(Place {
            name,
            path,
            ..Place::default()
        });
        self.kept.current = self.kept.places.len() - 1;
        self.shown = true;
        self.asked.push(Asked::Save);
    }

    fn opening(&self, take: bool) -> impl FnOnce() -> Opening + Send + 'static {
        let key = self.key.clone();
        move || Opening {
            computer: computer().to_owned(),
            take,
            readers: Readers {
                keychains: key,
                time_zones: Zones::Here(TimeZones::bundled()),
            },
        }
    }

    /// Opens the library of a folder, made first with the name given
    pub(super) fn open_folder(&mut self, place: Place, take: bool, create: Option<String>) {
        let (serial, opening) = (self.serial, self.opening(take));
        let held = |path: &Path| {
            let held = self.disk.held.iter().find(|(held, _)| held == path);
            held.and_then(|(_, library)| library.upgrade())
        };
        let held = held(&place.path);
        self.jobs.spawn(async move {
            if let Some(library) = held {
                return Done::Disk(Told::Opened(serial, place.path, Ok(library), Vec::new()));
            }
            let opening = opening();
            let mut path = place.path;
            let mut opened = match create {
                Some(name) => LocalLibrary::create(&path, &name, &opening),
                None => LocalLibrary::open(&path, &opening),
            };
            // The app stopped while it was moved: it is whole in one place or the other
            if let (Err(LibraryError::Unavailable(_)), Some(to)) = (&opened, place.moving_to) {
                if let Ok(library) = LocalLibrary::open(&to, &opening) {
                    (path, opened) = (to, Ok(library));
                }
            }
            let backups = match &opened {
                Err(LibraryError::Damaged(_)) => backup_days(&path).unwrap_or_default(),
                _ => Vec::new(),
            };
            Done::Disk(Told::Opened(serial, path, opened.map(Arc::new), backups))
        });
    }

    fn opened(&mut self, path: PathBuf, library: Arc<LocalLibrary>) {
        self.disk
            .held
            .retain(|(_, library)| library.strong_count() > 0);
        if !self.disk.held.iter().any(|(held, _)| *held == path) {
            self.disk
                .held
                .push((path.clone(), Arc::downgrade(&library)));
        }
        if let Some(place) = self.kept.places.get_mut(self.kept.current) {
            place.path = path;
            place.moving_to = None;
        }
        let mut handle = Handle::on_disk(library);
        if let Some((has, can)) = self.limits {
            handle = Handle::new(limited::Limited {
                of: handle.library,
                has,
                can,
            });
        }
        self.state = State::Open(Box::new(Shelf::new(self.serial, handle)));
        self.read_again = true;
        self.asked.push(Asked::Save);
        self.refresh();
    }

    pub(super) fn told_by_disk(&mut self, told: Told) {
        match told {
            Told::Opened(serial, path, opened, backups) => {
                if serial != self.serial {
                    return;
                }
                match opened {
                    Ok(library) => self.opened(path, library),
                    Err(error) => self.state = State::Closed(error, backups),
                }
            }
            Told::Folder(what, Some(folder)) => self.folder(what, folder),
            Told::Size(serial, size) if serial == self.settings.serial => {
                self.settings.measuring = false;
                self.settings.size = size.ok();
            }
            Told::Copied(copied) => {
                self.work = None;
                match copied {
                    Ok((to, 0)) => {
                        self.toast(format!("Copied to {}.", to.display()), Tone::Neutral);
                    }
                    Ok((to, missing)) => {
                        let files = count(missing, "file");
                        let to = to.display();
                        self.toast(
                            format!("Copied to {to}, without {files} missing from the library."),
                            Tone::Warning,
                        );
                    }
                    Err(LibraryError::Stopped) => {}
                    Err(error) => self.failed(error),
                }
            }
            Told::Moved(serial, from, to, moved) => {
                self.work = None;
                let place = self.kept.places.iter_mut().find(|place| place.path == from);
                let is_moved = moved.is_ok();
                if let Some(place) = place {
                    place.moving_to = None;
                    if is_moved {
                        place.path.clone_from(&to);
                    }
                }
                self.asked.push(Asked::Save);
                if let Err(error) = &moved {
                    if *error != LibraryError::Stopped {
                        self.toast(sentence(error), Tone::Error);
                    }
                }
                if serial == self.serial {
                    match moved {
                        Ok(library) => self.opened(to, library),
                        Err(_) => self.open(false, None),
                    }
                }
            }
            Told::Deleted(path, deleted) => {
                self.work = None;
                let place = self.kept.places.iter().position(|place| place.path == path);
                let Some(index) = place else {
                    return;
                };
                match deleted {
                    Ok(()) => {
                        let name = self.take_off(index);
                        self.toast(format!("{name} deleted."), Tone::Neutral);
                    }
                    Err(error) => {
                        self.toast(sentence(&error), Tone::Error);
                        if index == self.kept.current {
                            self.open(false, None);
                        }
                    }
                }
            }
            Told::Repaired(serial, path, repaired) => {
                self.work = None;
                let current = serial == self.serial;
                match repaired {
                    Ok((library, added)) => {
                        let message = match added {
                            0 => "The library is repaired.".to_owned(),
                            added => format!(
                                "The library is repaired. {} came back from the logs, without \
                                 names, tags nor notes.",
                                count(added, "flight")
                            ),
                        };
                        self.toast(message, Tone::Neutral);
                        if current {
                            self.opened(path, library);
                        }
                    }
                    Err(error) => {
                        if error != LibraryError::Stopped {
                            self.toast(sentence(&error), Tone::Error);
                        }
                        if current {
                            self.open(false, None);
                        }
                    }
                }
            }
            Told::Checked(serial, check) => {
                self.work = None;
                match check {
                    Ok(check) if serial == self.settings.serial => {
                        self.settings.check = Some(check);
                    }
                    Ok(_) | Err(LibraryError::Stopped) => {}
                    Err(error) => self.failed(error),
                }
            }
            Told::Adopted(serial, added) => {
                self.work = None;
                if serial == self.settings.serial {
                    self.settings.check = None;
                }
                match added {
                    Ok(added) => {
                        self.toast(format!("{} added.", count(added, "flight")), Tone::Neutral);
                    }
                    Err(LibraryError::Stopped) => {}
                    Err(error) => self.failed(error),
                }
                self.refresh();
            }
            Told::Folder(_, None) | Told::Size(..) => {}
        }
    }

    /// The last change had no backup before it: it was made all the same, and that is told once
    pub(super) fn tell_backup(&mut self) {
        let error = self
            .shelf()
            .and_then(|shelf| shelf.handle.on_disk.as_ref()?.0.backup_error());
        if let Some(error) = error.filter(|_| !self.settings.backup_told) {
            self.settings.backup_told = true;
            let why = sentence(&error);
            self.toast(
                format!("The library couldn't be backed up today. {why}"),
                Tone::Warning,
            );
        }
    }

    pub(super) fn pick_folder(&mut self, what: For, title: &str) {
        let pick = files::pick_folder(title);
        self.jobs
            .spawn(async move { Done::Disk(Told::Folder(what, pick.await)) });
    }

    /// A folder was chosen
    pub(super) fn folder(&mut self, what: For, folder: PathBuf) {
        let name = self.name().to_owned();
        match what {
            For::NewPlace => {
                if let Some(new) = &mut self.new {
                    new.folder = Some(folder);
                }
            }
            For::Opening => {
                if let Some(there) = self.kept.places.iter().position(|p| p.path == folder) {
                    return self.act(Action::Switch(there));
                }
                if !is_library(&folder) {
                    let folder = folder.display();
                    let message = format!("There is no library in {folder}.");
                    return self.toast(message, Tone::Error);
                }
                let name = folder.file_name().unwrap_or_default().to_string_lossy();
                self.add_place(name.into_owned(), folder);
                self.open(false, None);
            }
            For::Copy => {
                let to = free_in(&folder, &name);
                let Some(local) = self.shelf().and_then(|shelf| shelf.handle.on_disk.clone())
                else {
                    return;
                };
                self.start(format!("Copying {name}"), |progress| async move {
                    let tell = |done, total| progress.tell(done, total);
                    let copied = save_copy(&local.0, &to, &tell).await;
                    Done::Disk(Told::Copied(
                        copied.map(|copied| (to, copied.missing.len())),
                    ))
                });
            }
            For::Move => {
                let to = free_in(&folder, &name);
                self.move_to(to);
            }
        }
    }

    /// Makes a library in a folder, the app's own when none is given
    pub(super) fn create(&mut self, name: &str, folder: Option<PathBuf>) {
        let Some(folder) = folder.or_else(|| self.disk.folder.clone()) else {
            return self.toast("This computer tells no folder for the app.", Tone::Error);
        };
        self.add_place(name.to_owned(), free_in(&folder, name));
        self.open(false, Some(name.to_owned()));
    }

    pub(super) fn move_to(&mut self, to: PathBuf) {
        let current = self.kept.current;
        let Some(from) = self.kept.places.get(current).map(|p| p.path.clone()) else {
            return;
        };
        let what = format!("Moving {}", self.name());
        let opening = self.opening(false);
        // Closed first: a library moves when nobody has it open
        let had = std::mem::replace(&mut self.state, State::Away);
        let (serial, target) = (self.serial + 1, to.clone());
        let source = from.clone();
        let started = self.start(what, |progress| async move {
            // For the place it goes to, being kept, to reach the disk first
            std::thread::sleep(Duration::from_millis(300));
            let opening = opening();
            let tell = |done, total| progress.tell(done, total);
            // What was asked before may still hold it, for a moment
            let mut moved = move_library(&source, &target, &opening, &tell).await;
            for _ in 0..20 {
                match &moved {
                    Err(LibraryError::InUse(by)) if *by == opening.computer => {
                        std::thread::sleep(Duration::from_millis(100));
                        moved = move_library(&source, &target, &opening, &tell).await;
                    }
                    _ => break,
                }
            }
            Done::Disk(Told::Moved(serial, source, target, moved.map(Arc::new)))
        });
        self.state = had;
        if started {
            self.close();
            if let Some(place) = self.kept.places.get_mut(current) {
                place.moving_to = Some(to);
            }
            self.asked.push(Asked::Save);
        }
    }

    pub(super) fn repair(&mut self) {
        let Some(place) = self.kept.places.get(self.kept.current).cloned() else {
            return;
        };
        let (opening, serial) = (self.opening(false), self.serial);
        let started = self.start(format!("Repairing {}", place.name), |progress| async move {
            let tell = |done, total| progress.tell(done, total);
            let repaired = recover(&place.path, &place.name, &opening(), &tell).await;
            let repaired = repaired.map(|done| (Arc::new(done.library), done.added));
            Done::Disk(Told::Repaired(serial, place.path, repaired))
        });
        if started {
            self.state = State::Away;
        }
    }

    /// Erases the current library, if it is still the one in this folder
    pub(super) fn delete_library(&mut self, path: PathBuf) {
        let current = self.kept.places.get(self.kept.current);
        if !self.can_remove() || current.is_none_or(|place| place.path != path) {
            return;
        }
        let what = format!("Deleting {}", self.name());
        let opening = self.opening(false);
        // Closed first: a library is deleted when nobody has it open
        let had = std::mem::replace(&mut self.state, State::Away);
        let started = self.start(what, |_| async move {
            let opening = opening();
            let mut deleted = delete_library(&path, &opening);
            // What was asked before may still hold it, for a moment
            for _ in 0..20 {
                match &deleted {
                    Err(LibraryError::InUse(by)) if *by == opening.computer => {
                        std::thread::sleep(Duration::from_millis(100));
                        deleted = delete_library(&path, &opening);
                    }
                    _ => break,
                }
            }
            Done::Disk(Told::Deleted(path, deleted))
        });
        self.state = had;
        if started {
            self.close();
        }
    }

    pub(super) fn rename(&mut self, name: String) {
        self.ask(|handle, serial| async move {
            let renamed = match &handle.on_disk {
                Some(on_disk) => on_disk.0.library().rename(&name),
                None => Err(LibraryError::Unsupported),
            };
            Done::Changed(serial, renamed)
        })
    }

    /// Reads every file, and tells which are missing or damaged
    pub(super) fn check(&mut self) {
        let serial = self.serial;
        let Some(local) = self.shelf().and_then(|shelf| shelf.handle.on_disk.clone()) else {
            return;
        };
        self.start(format!("Checking {}", self.name()), |progress| async move {
            let tell = |done, total| progress.tell(done, total);
            Done::Disk(Told::Checked(serial, local.0.library().check(&tell).await))
        });
    }

    /// Adds the flights of files found in the folder
    pub(super) fn adopt(&mut self, files: Vec<String>) {
        let serial = self.serial;
        let Some(local) = self.shelf().and_then(|shelf| shelf.handle.on_disk.clone()) else {
            return;
        };
        self.start(
            format!("Adding to {}", self.name()),
            |progress| async move {
                let tell = |done, total| progress.tell(done, total);
                let added = local.0.library().adopt_all(&files, &tell).await;
                let added = added.map(|all| all.iter().filter(|(_, r)| r.is_ok()).count());
                Done::Disk(Told::Adopted(serial, added))
            },
        );
    }
}

/// The name of this computer, asked once
pub(super) fn computer() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(files::computer_name)
}

impl Confirm {
    /// Said of the only library
    const NEXT: &str = " A new empty library takes its place.";

    fn unlink(place: &Place, only: bool) -> Confirm {
        let path = short_path(&place.path);
        let next = if only { Self::NEXT } else { "" };
        Confirm {
            title: format!("Unlink {} from DroneRefly?", place.name),
            text: format!(
                "Its folder and flights stay on the disk. You can open it again at any \
                 time.{next}\n\n{path}"
            ),
            button: "Unlink",
            yes: Confirmed::Unlink(place.path.clone()),
        }
    }

    fn library(place: &Place, flights: Option<u64>, only: bool) -> Confirm {
        let next = if only { Self::NEXT } else { "" };
        let flights = match flights {
            Some(0) | None => "It is".to_owned(),
            Some(1) => "Its flight, with its log, its tags and its notes, is".to_owned(),
            Some(n) => format!(
                "Its {}, with their logs, their tags and their notes, are",
                count(n as usize, "flight")
            ),
        };
        let path = short_path(&place.path);
        Confirm {
            title: format!("Delete {} for good?", place.name),
            text: format!(
                "{flights} erased from the disk, with its trash and its backups. This can't be \
                 undone.{next}\n\n{path}"
            ),
            button: "Delete for good",
            yes: Confirmed::Library(place.path.clone()),
        }
    }
}

/// Where the app keeps the libraries it makes
pub(super) fn libraries_folder() -> Option<PathBuf> {
    Some(files::data_folder()?.join("libraries"))
}

/// The libraries in a folder
pub(super) fn found_in(folder: &Path) -> Vec<Place> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    paths.retain(|path| is_library(path));
    paths.sort();
    let place = |path: PathBuf| Place {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        path,
        ..Place::default()
    };
    paths.into_iter().map(place).collect()
}

/// A folder of this name that isn't there yet, in another one
pub(super) fn free_in(folder: &Path, name: &str) -> PathBuf {
    let name = files::safe_name(name, "Library");
    let mut path = folder.join(&name);
    let mut number = 2;
    while path.exists() {
        path = folder.join(format!("{name} {number}"));
        number += 1;
    }
    path
}
