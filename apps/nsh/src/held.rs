//! The library the app has open: a folder of this computer, or one in memory where there are none,
//! as in the browser. What takes long is done away from what is drawn.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use dronerefly_flight_log::Keychains;
use dronerefly_library::making::{Reading, form_of};
use dronerefly_library::{Added, FlightRow, Form, Library, LibraryError, NewFlight, Readers};
#[cfg(not(target_arch = "wasm32"))]
use dronerefly_library_local::{LocalLibrary, Opening, is_library};
use dronerefly_library_memory::MemoryLibrary;
use dronerefly_model::Flight;

use crate::reading;

/// A library on a disk, for its settings
#[derive(Clone, PartialEq)]
pub struct About {
    pub root: PathBuf,
    /// Of its files, in bytes
    pub size: u64,
    pub backup: Option<jiff::civil::Date>,
}

#[derive(Clone)]
pub enum Held {
    Memory(MemoryLibrary),
    #[cfg(not(target_arch = "wasm32"))]
    Disk(Arc<LocalLibrary>),
}

/// Awaits what a library answers, which on a disk blocks its thread
#[cfg(not(target_arch = "wasm32"))]
pub async fn work<T: Send + 'static>(
    asked: impl Future<Output = Result<T, LibraryError>> + Send + 'static,
) -> Result<T, LibraryError> {
    let done = nsh_core::element::blocking(move || pollster::block_on(asked)).await;
    done.unwrap_or_else(|_| Err(LibraryError::Other("the library stopped".to_owned())))
}

#[cfg(target_arch = "wasm32")]
pub async fn work<T>(
    asked: impl Future<Output = Result<T, LibraryError>>,
) -> Result<T, LibraryError> {
    asked.await
}

/// What went wrong, in words for people
pub fn told(error: &LibraryError) -> String {
    let said = error.to_string();
    let mut letters = said.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), letters.as_str())
}

/// What is told of the logs that wait for their keychains
pub const NO_KEYS: &str = if cfg!(target_arch = "wasm32") {
    "is encrypted, and its keys could not be had from DJI."
} else {
    "is encrypted: it opens with a DJI key, which goes in the settings."
};

/// The library made at the first start
#[cfg(not(target_arch = "wasm32"))]
const FIRST: &str = "My flights";

impl Held {
    pub fn in_memory() -> Held {
        Held::Memory(MemoryLibrary::new("This session", Readers::default()))
    }

    /// The library of the app in its folder, made at the first start. `take` opens it even if
    /// another computer has it open.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn on_disk(data: PathBuf, take: bool) -> Result<Held, LibraryError> {
        use dronerefly_flight_log::TimeZones;
        use dronerefly_library::Zones;

        let keychains = Arc::new(crate::key::provider());
        let opened = work(async move {
            let opening = Opening {
                computer: computer(),
                take,
                readers: Readers {
                    keychains,
                    time_zones: Zones::Here(TimeZones::bundled()),
                },
            };
            let root = data.join("libraries").join(FIRST);
            // A folder without its library is told, never written over
            match is_library(&root) || root.exists() {
                true => LocalLibrary::open(&root, &opening),
                false => LocalLibrary::create(&root, FIRST, &opening),
            }
        });
        Ok(Held::Disk(Arc::new(opened.await?)))
    }

    /// The flights to read again, for a key set since or by a newer app
    pub async fn to_read_again(&self) -> Vec<String> {
        match self {
            Held::Memory(_) => Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => {
                let library = library.library().clone();
                let ids = work(async move { library.to_read_again() }).await;
                ids.unwrap_or_default()
            }
        }
    }

    pub async fn read_again(&self, id: &str) -> Result<FlightRow, LibraryError> {
        let id = id.to_owned();
        match self {
            Held::Memory(_) => Err(LibraryError::NotFound(id)),
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => {
                let library = library.library().clone();
                let read = work(async move { library.read_again(&id).await }).await;
                crate::key::settle();
                read
            }
        }
    }

    /// Whether it outlives the app
    pub fn is_kept(&self) -> bool {
        !matches!(self, Held::Memory(_))
    }

    pub async fn rename(&self, name: String) -> Result<(), LibraryError> {
        match self {
            Held::Memory(_) => Err(LibraryError::Other(format!("{name} can't be kept"))),
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => {
                let library = library.library().clone();
                work(async move { library.rename(&name) }).await
            }
        }
    }

    pub async fn about(&self) -> Result<About, LibraryError> {
        match self {
            Held::Memory(_) => Err(LibraryError::Unsupported),
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => {
                let library = library.clone();
                work(async move {
                    Ok(About {
                        root: library.root().to_owned(),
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
    pub fn library(&self) -> Arc<dyn Library> {
        match self {
            Held::Memory(library) => Arc::new(library.clone()),
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => Arc::new(library.library().clone()),
        }
    }

    /// Adds a log, and gives its flight when it had to be read here
    pub async fn add(&self, new: NewFlight) -> Result<(Added, Option<Arc<Flight>>), String> {
        let name = new.file.name.clone();
        let failed = |error| match error {
            LibraryError::UnknownFormat => reading::unknown(&name),
            error => format!("{name}: {}", told(&error)),
        };
        match self {
            Held::Memory(library) => {
                let bytes: Arc<[u8]> = new.file.bytes.as_slice().into();
                let (flight, keychains) = reading::read(&name, bytes, None).await?;
                let form = form_of(&new.file.bytes);
                let reading = Reading::of_flight(form, &flight, keychains);
                let added = library.add_read(new, reading).await.map_err(failed)?;
                Ok((added, Some(flight)))
            }
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => {
                let library = library.library().clone();
                let added = work(async move { library.add(new).await }).await;
                crate::key::settle();
                Ok((added.map_err(failed)?, None))
            }
        }
    }

    fn keychains(&self, id: &str) -> Option<Keychains> {
        match self {
            Held::Memory(library) => library.keychains(id).ok()?,
            #[cfg(not(target_arch = "wasm32"))]
            Held::Disk(library) => library.library().keychains(id).ok()?,
        }
    }

    /// Reads a flight from its log
    pub async fn flight(&self, row: &FlightRow) -> Result<Arc<Flight>, String> {
        let (library, id) = (self.library(), row.id.clone());
        let has_log = row.files.iter().any(|file| file.form == Form::Log);
        let form = if has_log { Form::Log } else { Form::Refly };
        let file = work(async move { library.content(&id, form).await }).await;
        let file = file.map_err(|error| told(&error))?;
        let read = reading::read(&file.name, file.bytes.into(), self.keychains(&row.id));
        Ok(read.await?.0)
    }
}

/// Whether it is another program of this computer that has the library
pub fn is_here(computer_name: &str) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return computer_name == computer();
    #[cfg(target_arch = "wasm32")]
    return computer_name.is_empty();
}

/// How this computer is named to another one that would open the same folder
#[cfg(not(target_arch = "wasm32"))]
fn computer() -> String {
    let said = std::process::Command::new("hostname").output().ok();
    let name = said.map(|said| String::from_utf8_lossy(&said.stdout).trim().to_owned());
    let name = name.filter(|name| !name.is_empty());
    name.unwrap_or_else(|| "this computer".to_owned())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn an_error_is_a_sentence() {
        let error = LibraryError::InUse("Bench".to_owned());
        assert_eq!(told(&error), "This library is open on Bench.");
    }
}
