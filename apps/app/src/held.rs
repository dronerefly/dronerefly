//! The library the app has open: a folder of this computer, one of a server, or one in memory where
//! there are none, as in the browser. What takes long is done away from what is drawn.

use std::cell::RefCell;
use std::future::Future;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_log::Keychains;
use dronerefly_library::making::{Reading, form_of};
use dronerefly_library::{Added, FlightRow, Form, Library, LibraryError, NewFlight, Readers};
#[cfg(not(target_arch = "wasm32"))]
use dronerefly_library_local::{LocalLibrary, Opening, delete_library};
use dronerefly_library_memory::{Limits, MemoryLibrary};
use dronerefly_library_remote::{Away, KeptLibrary};
use dronerefly_model::Flight;

use crate::reading;
use crate::servers::{self, OnServer};

/// The most the library in memory holds. Each encrypted log asks our server for its keys, which gives
/// them 30 times a minute to an address. And a page has little memory: it takes the size of the logs,
/// and five times that of the one that opens.
const LIMITS: Limits = Limits {
    flights: 20,
    bytes: 500_000_000,
};

/// A library on a disk, for its settings
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, PartialEq)]
pub struct About {
    /// Of its files, in bytes
    pub size: u64,
    pub backup: Option<jiff::civil::Date>,
}

#[derive(Clone)]
pub enum Held {
    Memory(MemoryLibrary),
    #[cfg(not(target_arch = "wasm32"))]
    Disk(Rc<OnDisk>),
    Remote(Rc<Joined>),
}

/// A library of a server
pub struct Joined {
    /// Where what is seen of it is kept on this computer, which it is known by
    root: PathBuf,
    /// None once it is signed out
    open: RefCell<Option<KeptLibrary>>,
}

impl Joined {
    fn get(&self) -> Result<KeptLibrary, LibraryError> {
        self.open.borrow().clone().ok_or(LibraryError::SignedOut)
    }
}

/// A library in a folder. It closes when neither the list nor a tab shows its flights, which find it
/// again here once it is open anew.
#[cfg(not(target_arch = "wasm32"))]
pub struct OnDisk {
    /// It changes when the library moves
    root: RefCell<PathBuf>,
    open: RefCell<Option<Arc<LocalLibrary>>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl OnDisk {
    fn get(&self) -> Result<Arc<LocalLibrary>, LibraryError> {
        let open = self.open.borrow().clone();
        open.ok_or_else(|| LibraryError::Unavailable("the library is no longer open".to_owned()))
    }
}

impl PartialEq for Held {
    fn eq(&self, other: &Held) -> bool {
        match (self, other) {
            (Held::Memory(_), Held::Memory(_)) => true,
            #[cfg(not(target_arch = "wasm32"))]
            (Held::Disk(one), Held::Disk(other)) => Rc::ptr_eq(one, other),
            (Held::Remote(one), Held::Remote(other)) => Rc::ptr_eq(one, other),
            _ => false,
        }
    }
}

/// Awaits what a library answers, which on a disk blocks its thread
#[cfg(not(target_arch = "wasm32"))]
pub async fn work<T: Send + 'static>(
    asked: impl Future<Output = Result<T, LibraryError>> + Send + 'static,
) -> Result<T, LibraryError> {
    let done = nsh_core::element::blocking(move || pollster::block_on(asked)).await;
    done.unwrap_or_else(|_| {
        Err(LibraryError::Other(
            "the library closed unexpectedly".to_owned(),
        ))
    })
}

#[cfg(target_arch = "wasm32")]
pub async fn work<T>(
    asked: impl Future<Output = Result<T, LibraryError>>,
) -> Result<T, LibraryError> {
    asked.await
}

/// What went wrong, in words for people
pub fn told(error: &LibraryError) -> String {
    sentence(&error.to_string())
}

/// With a capital and a full stop
pub fn sentence(said: &str) -> String {
    let mut letters = said.trim_end_matches('.').chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), letters.as_str())
}

/// What is told of the logs that wait for their keychains
pub const NO_KEYS: &str = if cfg!(target_arch = "wasm32") {
    "Couldn't get the decryption keys from DJI."
} else {
    "Add a DJI key in the settings to open it."
};

/// How the library of a folder is opened. `take` opens it even if another computer has it open.
#[cfg(not(target_arch = "wasm32"))]
pub fn opening(take: bool) -> impl FnOnce() -> Opening + Send + 'static {
    use dronerefly_flight_log::TimeZones;
    use dronerefly_library::Zones;

    let keychains = Arc::new(crate::key::provider());
    move || Opening {
        computer: computer(),
        take,
        readers: Readers {
            keychains,
            time_zones: Zones::Here(TimeZones::bundled()),
        },
    }
}

/// Does what asks for a library that nobody has open. What was asked of it before may still, for a
/// moment. It blocks its thread.
#[cfg(not(target_arch = "wasm32"))]
pub async fn when_free<T, W: Future<Output = Result<T, LibraryError>>>(
    opening: &Opening,
    asked: impl Fn() -> W,
) -> Result<T, LibraryError> {
    for _ in 0..30 {
        match asked().await {
            Err(LibraryError::InUse(by)) if by == opening.computer => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            done => return done,
        }
    }
    asked().await
}

/// Erases the library of a folder for good
#[cfg(not(target_arch = "wasm32"))]
pub async fn delete(root: PathBuf) -> Result<(), LibraryError> {
    let opening = opening(false);
    let deleted = work(async move {
        let opening = opening();
        when_free(&opening, || async { delete_library(&root, &opening) }).await
    });
    deleted.await
}

impl Held {
    pub fn in_memory() -> Held {
        let library = MemoryLibrary::new("This session", Readers::default());
        Held::Memory(library.with_limits(LIMITS))
    }

    /// The flights that go with the page
    #[cfg(target_arch = "wasm32")]
    pub fn at(_: PathBuf) -> Held {
        Held::in_memory()
    }

    /// The library of a folder, not open yet
    #[cfg(not(target_arch = "wasm32"))]
    pub fn at(root: PathBuf) -> Held {
        Held::Disk(Rc::new(OnDisk {
            root: RefCell::new(root),
            open: RefCell::default(),
        }))
    }

    /// The library of a server, not signed in to yet
    pub fn on_server(root: PathBuf) -> Held {
        Held::Remote(Rc::new(Joined {
            root,
            open: RefCell::default(),
        }))
    }

    /// Opens the library of a server, which isn't asked for it: what it answers tells the rest
    pub async fn join(&self, on: &OnServer) -> Result<(), LibraryError> {
        if let Held::Remote(library) = self {
            let remote = servers::remote(&on.server).await?;
            let joined = KeptLibrary::new(remote.library(&on.id, &on.url)?, library.root.clone());
            library.open.replace(Some(joined));
        }
        Ok(())
    }

    /// The library of a server, while it is signed in to
    pub fn joined(&self) -> Option<KeptLibrary> {
        match self {
            Held::Remote(library) => library.get().ok(),
            _ => None,
        }
    }

    /// Its server can't be reached
    pub fn away(&self) -> Option<Away> {
        self.joined()?.away()
    }

    /// Its folder
    pub fn root(&self) -> Option<PathBuf> {
        match self {
            #[cfg(target_arch = "wasm32")]
            Held::Memory(_) => Some(crate::libraries::SESSION.into()),
            #[cfg(not(target_arch = "wasm32"))]
            Held::Memory(_) => None,
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => Some(library.root.borrow().clone()),
            Held::Remote(library) => Some(library.root.clone()),
        }
    }

    /// The library itself, while it is open
    #[cfg(not(target_arch = "wasm32"))]
    pub fn on_disk(&self) -> Option<Arc<LocalLibrary>> {
        match self {
            Held::Disk(library) => library.get().ok(),
            _ => None,
        }
    }

    /// Why the last change had no backup before it
    #[cfg(not(target_arch = "wasm32"))]
    pub fn backup_error(&self) -> Option<LibraryError> {
        match self {
            Held::Disk(library) => library.get().ok()?.backup_error(),
            _ => None,
        }
    }

    /// Takes the library, opened anew, maybe in another folder
    #[cfg(not(target_arch = "wasm32"))]
    pub fn put(&self, root: &Path, opened: LocalLibrary) {
        if let Held::Disk(library) = self {
            library.root.replace(root.to_owned());
            library.open.replace(Some(Arc::new(opened)));
        }
    }

    pub fn is_open(&self) -> bool {
        match self {
            Held::Memory(_) => true,
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => library.open.borrow().is_some(),
            Held::Remote(library) => library.open.borrow().is_some(),
        }
    }

    /// Opens it, made first when it is given a name
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open(&self, create: Option<String>, take: bool) -> Result<(), LibraryError> {
        let Held::Disk(library) = self else {
            return Ok(());
        };
        let (root, opening) = (library.root.borrow().clone(), opening(take));
        let opened = work(async move {
            match create {
                Some(name) => LocalLibrary::create(&root, &name, &opening()),
                None => LocalLibrary::open(&root, &opening()),
            }
        });
        let opened = Arc::new(opened.await?);
        library.open.replace(Some(opened));
        Ok(())
    }

    /// Another library is in its folder now
    #[cfg(not(target_arch = "wasm32"))]
    pub fn forget(&self) {
        if let Held::Disk(library) = self {
            library.open.take();
            library.root.take();
        }
    }

    /// Its server is asked for nothing more
    pub fn sign_out(&self) {
        if let Held::Remote(library) = self {
            library.open.take();
        }
    }

    /// Closes it, once what was asked of it is done
    #[cfg(not(target_arch = "wasm32"))]
    pub fn close(&self) {
        // That of a server is open for everyone
        if let Held::Disk(library) = self {
            library.open.take();
        }
    }

    /// The flights to read again, for a key set since or by a newer app
    pub async fn to_read_again(&self) -> Vec<String> {
        match self {
            Held::Memory(_) => Vec::new(),
            // It reads them again itself
            Held::Remote(_) => Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => {
                let Ok(library) = library.get() else {
                    return Vec::new();
                };
                let ids = work(async move { library.library().to_read_again() }).await;
                ids.unwrap_or_default()
            }
        }
    }

    pub async fn read_again(&self, id: &str) -> Result<FlightRow, LibraryError> {
        let id = id.to_owned();
        match self {
            Held::Memory(_) => Err(LibraryError::NotFound(id)),
            Held::Remote(_) => Err(LibraryError::NotFound(id)),
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => {
                let library = library.get()?.library().clone();
                let read = work(async move { library.read_again(&id).await }).await;
                crate::key::settle();
                read
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn rename(&self, name: String) -> Result<(), LibraryError> {
        match self {
            Held::Memory(_) => Err(LibraryError::Other(format!("Couldn't save {name}"))),
            Held::Remote(_) => Err(LibraryError::Unsupported),
            Held::Disk(library) => {
                let library = library.get()?.library().clone();
                work(async move { library.rename(&name) }).await
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn about(&self) -> Result<About, LibraryError> {
        match self {
            Held::Memory(_) | Held::Remote(_) => Err(LibraryError::Unsupported),
            Held::Disk(library) => {
                let library = library.get()?;
                work(async move {
                    Ok(About {
                        size: library.size()?,
                        backup: library.backups()?.into_iter().max(),
                    })
                })
                .await
            }
        }
    }

    // The trait asks for an `Arc`, which the browser's one thread makes no use of
    #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
    pub fn library(&self) -> Result<Arc<dyn Library>, LibraryError> {
        Ok(match self {
            Held::Memory(library) => Arc::new(library.clone()),
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => Arc::new(library.get()?.library().clone()),
            Held::Remote(library) => Arc::new(library.get()?),
        })
    }

    /// Adds a log, and gives its flight when it had to be read here
    pub async fn add(&self, new: NewFlight) -> Result<(Added, Option<Arc<Flight>>), String> {
        let name = new.file.name.clone();
        let failed = |error| match error {
            LibraryError::UnknownFormat => reading::unknown(&name),
            LibraryError::Full if matches!(self, Held::Memory(_)) => format!(
                "{name}: This session is full ({} flights or {} MB). Remove flights to make room, \
                 or use the desktop app, which has no limit.",
                LIMITS.flights,
                LIMITS.bytes / 1_000_000,
            ),
            error => format!("{name}: {}", told(&error)),
        };
        match self {
            Held::Memory(library) => {
                library.check_room(&new.file.bytes).map_err(failed)?;
                let bytes: Arc<[u8]> = new.file.bytes.as_slice().into();
                let (flight, keychains) = reading::read(&name, bytes, None).await?;
                let form = form_of(&new.file.bytes);
                let reading = Reading::of_flight(form, &flight, keychains);
                let added = library.add_read(new, reading).await.map_err(failed)?;
                Ok((added, Some(flight)))
            }
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => {
                let library = library.get().map_err(failed)?.library().clone();
                let added = work(async move { library.add(new).await }).await;
                crate::key::settle();
                Ok((added.map_err(failed)?, None))
            }
            Held::Remote(library) => {
                let library = library.get().map_err(failed)?;
                let added = work(async move { library.add(new).await }).await;
                Ok((added.map_err(failed)?, None))
            }
        }
    }

    fn keychains(&self, id: &str) -> Option<Keychains> {
        match self {
            Held::Memory(library) => library.keychains(id).ok()?,
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => library.get().ok()?.library().keychains(id).ok()?,
            // The server gives what it could read
            Held::Remote(_) => None,
        }
    }

    async fn read(
        &self,
        library: &Arc<dyn Library>,
        id: &str,
        form: Form,
    ) -> Result<Arc<Flight>, String> {
        let (library, of) = (library.clone(), id.to_owned());
        let file = work(async move { library.content(&of, form).await }).await;
        let file = file.map_err(|error| told(&error))?;
        let read = reading::read(&file.name, file.bytes.into(), self.keychains(id));
        Ok(read.await?.0)
    }

    pub fn is_on_server(&self) -> bool {
        matches!(self, Held::Remote(_))
    }

    /// Reads a flight from its log, or from the flight file a server makes of it
    pub async fn flight(&self, row: &FlightRow) -> Result<Arc<Flight>, String> {
        let library = self.library().map_err(|error| told(&error))?;
        let form = to_read(row, self.is_on_server());
        self.read(&library, &row.id, form).await
    }
}

/// The file a flight is read from. A server gives its flight file, much smaller than the log and
/// never encrypted: the log is only for the export of the originals, or of a service that has
/// nothing else.
fn to_read(row: &FlightRow, is_on_server: bool) -> Form {
    let has = |form| row.files.iter().any(|file| file.form == form);
    match has(Form::Log) && !(is_on_server && has(Form::Refly)) {
        true => Form::Log,
        false => Form::Refly,
    }
}

/// Whether it is another program of this computer that has the library
#[cfg(not(target_arch = "wasm32"))]
pub fn is_here(computer_name: &str) -> bool {
    computer_name == computer()
}

/// How this computer is named to another one that would open the same folder
#[cfg(not(target_arch = "wasm32"))]
pub fn computer() -> String {
    let said = std::process::Command::new("hostname").output().ok();
    let name = said.map(|said| String::from_utf8_lossy(&said.stdout).trim().to_owned());
    let name = name.filter(|name| !name.is_empty());
    name.unwrap_or_else(|| "this computer".to_owned())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use dronerefly_library::FlightFile;

    use super::*;

    #[test]
    fn a_server_is_asked_for_its_flight_file_not_for_the_log() {
        let file = |form| FlightFile {
            form,
            name: None,
            size: None,
            url: None,
        };
        let mut row = FlightRow {
            files: vec![file(Form::Log)],
            ..FlightRow::default()
        };
        // The only one a service may have
        assert_eq!(to_read(&row, true), Form::Log);
        row.files.push(file(Form::Refly));
        assert_eq!(to_read(&row, true), Form::Refly);
        assert_eq!(to_read(&row, false), Form::Log);
    }

    #[test]
    fn an_error_is_a_sentence() {
        let error = LibraryError::InUse("Bench".to_owned());
        assert_eq!(told(&error), "This library is open on Bench.");
    }
}
