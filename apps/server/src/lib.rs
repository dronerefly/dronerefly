//! Our server: libraries of flights shared between several people.
//!
//! - `api`: the remote interface of [`dronerefly_library::wire`], for the apps
//! - pages, for people: the first start, signing in, their account, the members of a library
//! - OAuth between the two: an app signs in through the browser and never sees a password
//!
//! SQLite, the reading of a log and the hash of a password hold their thread: they run apart from the
//! network.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use axum::Router;
use dronerefly_library::{Library, LibraryError};
use dronerefly_library_local::{is_library, LocalLibrary, Opening, StoredLibrary};
use tokio::sync::Semaphore;

pub mod accounts;
mod answer;
mod api;
mod attempts;
mod caller;
mod oauth;
mod pages;
pub mod secret;

use accounts::{Accounts, Refusal};
use attempts::Attempts;
use oauth::Grants;

/// Where the interface is, on the address of the server
pub const BASE: &str = "/api";

#[derive(Debug, Clone)]
pub struct Settings {
    /// Shown to those who sign in
    pub name: String,
    /// The most bytes of a log
    pub max_file: usize,
    /// How many logs are read at once: each may take ten times its size in memory
    pub readings: usize,
    /// The web apps that may sign in, besides that of the server and ours: "https://app.example.com"
    pub web_apps: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            name: "DroneRefly".into(),
            max_file: 256 << 20,
            readings: 2,
            web_apps: Vec::new(),
        }
    }
}

pub struct Server {
    settings: Settings,
    pub accounts: Accounts,
    /// Where the libraries are, each in its folder
    folder: PathBuf,
    opening: Opening,
    libraries: RwLock<BTreeMap<String, LocalLibrary>>,
    readings: Arc<Semaphore>,
    /// Asked to the one who makes the first account
    setup_code: String,
    attempts: Attempts,
    grants: Grants,
}

/// The accounts of a server, that runs or not
pub fn accounts(data: &Path) -> Result<Accounts, Refusal> {
    Accounts::open(&data.join("server.db"))
}

impl Server {
    /// Opens the accounts and the libraries of a folder. A library that doesn't open is told, and the
    /// others are shared all the same.
    pub fn open(data: &Path, opening: Opening, settings: Settings) -> Result<Arc<Server>, Refusal> {
        let folder = data.join("libraries");
        let failed =
            |error: std::io::Error| Refusal::Failed(format!("{}: {error}", folder.display()));
        std::fs::create_dir_all(&folder).map_err(failed)?;
        let accounts = accounts(data)?;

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
                    eprintln!("{} isn't shared: {error}", path.display());
                    continue;
                }
            };
            if let Some(first) = libraries.get(&id) {
                let (path, first) = (path.display(), first.root().display());
                eprintln!("{path} isn't shared: it is a copy of {first}");
                continue;
            }
            accounts.add_library(&id, &name_of(path))?;
            libraries.insert(id, library);
        }

        Ok(Arc::new(Server {
            readings: Arc::new(Semaphore::new(settings.readings.max(1))),
            settings,
            accounts,
            folder,
            opening,
            libraries: RwLock::new(libraries),
            setup_code: secret::code(),
            attempts: Attempts::default(),
            grants: Grants::default(),
        }))
    }

    /// The code that makes the first account, while there is none
    pub fn setup_code(&self) -> Result<Option<&str>, Refusal> {
        let empty = self.accounts.is_empty()?;
        Ok(empty.then_some(self.setup_code.as_str()))
    }

    pub fn router(self: &Arc<Self>) -> Router {
        let routes = api::router(self).merge(pages::router());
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

    /// The names of the libraries that are open, by their ids
    fn library_names(&self) -> Vec<(String, String)> {
        let libraries = self.libraries.read();
        let libraries = libraries.unwrap_or_else(PoisonError::into_inner);
        let names = libraries.iter().filter_map(|(id, library)| {
            let info = pollster::block_on(library.library().info());
            Some((id.clone(), info.ok()?.name))
        });
        let mut names: Vec<_> = names.collect();
        names.sort_by_key(|(_, name)| name.to_lowercase());
        names
    }
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}
