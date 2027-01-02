//! Our server: libraries of flights shared between several people.
//!
//! - `api`: the remote interface of [`dronerefly_library::wire`], for the apps
//! - pages, for people: the first start, signing in, their account, the members of a library
//! - `app`: the web app, already on the libraries of the server
//! - OAuth between the two: an app signs in through the browser and never sees a password
//!
//! SQLite, the reading of a log and the hash of a password hold their thread: they run apart from the
//! network.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use axum::Router;
use dronerefly_library::making::fold;
use dronerefly_library::{Library, LibraryError, LibraryInfo};
use dronerefly_library_local::{is_library, LocalLibrary, Opening, StoredLibrary};

pub mod accounts;
mod answer;
mod api;
mod app;
mod attempts;
pub mod backup;
mod caller;
pub mod control;
mod oauth;
mod pages;
mod receiving;
pub mod secret;
mod settings;

use accounts::{Accounts, Refusal};
use attempts::Attempts;
use oauth::Grants;
use pages::Notes;
use receiving::Turns;
use settings::{Chosen, Current};

pub use settings::Settings;

/// Where the interface is, on the address of the server
pub const BASE: &str = "/api";

pub struct Server {
    settings: Arc<Chosen>,
    pub accounts: Accounts,
    /// Where the libraries are, each in its folder
    folder: PathBuf,
    opening: Opening,
    libraries: RwLock<BTreeMap<String, LocalLibrary>>,
    readings: Turns,
    /// Where the logs are received
    incoming: PathBuf,
    /// Asked to the one who makes the first account
    setup_code: String,
    attempts: Attempts,
    grants: Grants,
    notes: Notes,
    /// Held while a backup is made
    backing_up: Mutex<()>,
    /// What takes long ends early
    stopping: AtomicBool,
    /// The web app, as it was built
    app: Option<PathBuf>,
    dji_api: String,
}

/// The accounts of a server, that runs or not
pub fn accounts(data: &Path) -> Result<Accounts, Refusal> {
    Accounts::open(&data.join("server.db"))
}

impl Server {
    /// Opens the accounts and the libraries of a folder. A library that doesn't open is told, and the
    /// others are shared all the same.
    /// The keychains are asked for with the key of the settings.
    pub fn open(
        data: &Path,
        mut opening: Opening,
        settings: Settings,
    ) -> Result<Arc<Server>, Refusal> {
        let folder = data.join("libraries");
        let failed =
            |error: std::io::Error| Refusal::Failed(format!("{}: {error}", folder.display()));
        std::fs::create_dir_all(&folder).map_err(failed)?;
        let incoming = receiving::folder(data).map_err(failed)?;
        if let Some(app) = settings
            .app
            .as_ref()
            .filter(|app| !app.join("index.html").is_file())
        {
            let why = format!(
                "no web app found in {}: index.html is missing",
                app.display()
            );
            return Err(Refusal::Failed(why));
        }
        backup::put_back(data);
        let (app, dji_api) = (settings.app.clone(), settings.dji_api.clone());
        let accounts = accounts(data)?;
        let settings = Chosen::open(settings, &accounts)?;
        opening.readers.keychains = settings.clone();

        let mut libraries: BTreeMap<String, LocalLibrary> = BTreeMap::new();
        let mut paths = Vec::new();
        for entry in std::fs::read_dir(&folder).map_err(failed)? {
            paths.push(entry.map_err(failed)?.path());
        }
        paths.sort();
        for path in paths.iter().filter(|path| is_library(path)) {
            let opened = LocalLibrary::open(path, &opening).and_then(|library| {
                let info = pollster::block_on(library.library().info())?;
                Ok((info.id, library))
            });
            let (id, library) = match opened {
                Ok(opened) => opened,
                Err(error) => {
                    eprintln!("couldn't open the library in {}: {error}", path.display());
                    continue;
                }
            };
            if let Some(first) = libraries.get(&id) {
                let (path, first) = (path.display(), first.root().display());
                eprintln!("skipped the library in {path}: duplicate of {first}");
                continue;
            }
            accounts.add_library(&id, &name_of(path))?;
            libraries.insert(id, library);
        }

        Ok(Arc::new(Server {
            readings: Turns::new(receiving::memory()),
            incoming,
            settings,
            accounts,
            folder,
            opening,
            libraries: RwLock::new(libraries),
            setup_code: secret::code(),
            attempts: Attempts::default(),
            grants: Grants::default(),
            notes: Notes::default(),
            backing_up: Mutex::default(),
            stopping: AtomicBool::new(false),
            app,
            dji_api,
        }))
    }

    /// Told before it stops: a backup doesn't hold it
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
    }

    /// The code that makes the first account, while there is none
    pub fn setup_code(&self) -> Result<Option<&str>, Refusal> {
        let empty = self.accounts.is_empty()?;
        Ok(empty.then_some(self.setup_code.as_str()))
    }

    /// The settings of the moment
    fn now(&self) -> Arc<Current> {
        self.settings.now()
    }

    /// The flights that wait for a DJI key, when one is still to be given. None: there is one, or an
    /// administrator said that none is needed and no flight waits.
    fn lacks_key(&self) -> Option<u64> {
        let now = self.now();
        if now.dji_key {
            return None;
        }
        let libraries = self.libraries.read();
        let libraries = libraries.unwrap_or_else(PoisonError::into_inner);
        let waiting = libraries
            .values()
            .map(|library| library.library().waiting());
        // A library that can't be read tells it elsewhere
        let waiting = waiting.map(Result::unwrap_or_default).sum();
        (waiting > 0 || !now.no_dji).then_some(waiting)
    }

    /// Reads again the logs that wait for a key, once there is one, apart from the calls
    pub fn read_again(self: &Arc<Self>) {
        if !self.now().dji_key {
            return;
        }
        let server = self.clone();
        std::thread::spawn(move || {
            for info in server.library_infos() {
                let Some(library) = server.library(&info.id) else {
                    continue;
                };
                if let Err(error) = server.read_again_in(&library) {
                    eprintln!("{}: couldn't read some logs again: {error}", info.name);
                }
            }
        });
    }

    fn read_again_in(&self, library: &StoredLibrary) -> Result<(), LibraryError> {
        for id in library.to_read_again()? {
            // Along with those being added
            let size = library.log_size(&id)?;
            let _reading = pollster::block_on(self.readings.wait(size))?;
            match pollster::block_on(library.read_again(&id)) {
                // Erased since, or its file is missing
                Ok(_) | Err(LibraryError::NotFound(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub fn router(self: &Arc<Self>) -> Router {
        let routes = api::router().merge(app::router()).merge(pages::router());
        routes.with_state(self.clone())
    }

    /// Makes a library that nobody opens yet, and gives its id
    pub fn create_library(&self, name: &str) -> Result<String, Refusal> {
        let name = accounts::name(name)?;
        let failed = |error: LibraryError| Refusal::Failed(error.to_string());
        // Held: two of one name at once must not have the same folder
        let mut libraries = (self.libraries.write()).unwrap_or_else(PoisonError::into_inner);
        let path = self.free_folder(&name);
        let library = LocalLibrary::create(&path, &name, &self.opening).map_err(failed)?;
        let info = pollster::block_on(library.library().info()).map_err(failed)?;
        self.accounts.add_library(&info.id, &name_of(&path))?;
        libraries.insert(info.id.clone(), library);
        Ok(info.id)
    }

    /// A folder that isn't there, for a library of this name
    fn free_folder(&self, name: &str) -> PathBuf {
        let letters = name.to_lowercase();
        let words = letters.split(|c: char| !c.is_ascii_alphanumeric());
        let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
        let name = match words.is_empty() {
            true => "library".to_owned(),
            false => words.join("-"),
        };
        let others = (2..).map(|count| format!("{name}-{count}"));
        let mut names = std::iter::once(name.clone()).chain(others);
        let free = names.find(|name| !self.folder.join(name).exists());
        self.folder.join(free.unwrap_or(name))
    }

    /// A library that is open, as its owner
    fn library(&self, id: &str) -> Option<StoredLibrary> {
        let libraries = self.libraries.read();
        let libraries = libraries.unwrap_or_else(PoisonError::into_inner);
        libraries.get(id).map(|library| library.library().clone())
    }

    /// The first library that isn't one of these, with its id and its folder
    fn next_library(&self, done: &BTreeSet<String>) -> Option<(String, String, StoredLibrary)> {
        let libraries = self.libraries.read();
        let libraries = libraries.unwrap_or_else(PoisonError::into_inner);
        let (id, next) = libraries.iter().find(|(id, _)| !done.contains(*id))?;
        Some((id.clone(), name_of(next.root()), next.library().clone()))
    }

    /// Where the libraries that are open are
    fn folders(&self) -> BTreeSet<PathBuf> {
        let libraries = self.libraries.read();
        let libraries = libraries.unwrap_or_else(PoisonError::into_inner);
        let folders = libraries.values();
        folders.map(|library| library.root().to_owned()).collect()
    }

    /// The libraries that are open, by their names
    fn library_infos(&self) -> Vec<LibraryInfo> {
        let libraries = self.libraries.read();
        let libraries = libraries.unwrap_or_else(PoisonError::into_inner);
        let infos = libraries.values();
        let infos = infos.filter_map(|library| pollster::block_on(library.library().info()).ok());
        let mut infos: Vec<_> = infos.collect();
        infos.sort_by_key(|library| fold(&library.name));
        infos
    }

    /// Bytes of all the libraries that are open
    fn size(&self) -> u64 {
        let libraries = self.libraries.read();
        let libraries = libraries.unwrap_or_else(PoisonError::into_inner);
        let sizes = libraries.values().map(|library| library.size());
        // A file that goes away meanwhile isn't worth an error
        sizes.map(Result::unwrap_or_default).sum()
    }
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}
