//! The library that lasts as long as the app: on the web, whatever is opened goes there, with nothing
//! to install nor to sign in to. Beside it are the libraries of the servers the user signed in to.

use dronerefly_library::{LibraryError, Readers, Zones};
use dronerefly_library_memory::{Limits, MemoryLibrary};

use super::places::Place;
use super::shelf::{Handle, Shelf};
use super::{Kept, Libraries, State};

/// What it is called
const NAME: &str = "This session";

/// The most it holds. Each encrypted log asks our server for its keys, which gives them 30 times a
/// minute to an address (`cloudflare/wrangler.jsonc`). And a page has little memory: it takes the size
/// of the logs, and five times that of the one that opens.
const LIMITS: Limits = Limits {
    flights: 20,
    bytes: 500_000_000,
};

/// Why a library took no flight, as a sentence goes on
pub(super) fn refusal(handle: &Handle, error: &LibraryError) -> String {
    match error {
        LibraryError::Full if handle.in_memory.is_some() => format!(
            "this session is full, with {} flights or {} MB of logs at most. Delete some to make \
             room, or use the desktop app, which has no limit",
            LIMITS.flights,
            LIMITS.bytes / 1_000_000,
        ),
        error => error.to_string(),
    }
}

impl Libraries {
    /// The library in memory alone, empty, with what the app keeps of how it is shown
    pub fn in_memory(ctx: &egui::Context, kept: Kept) -> Libraries {
        let place = Place {
            name: NAME.into(),
            in_memory: true,
            ..Place::default()
        };
        let mut libraries = Libraries::closed(
            ctx,
            Kept {
                places: vec![place],
                current: 0,
                ..kept
            },
        );
        libraries.open(false, None);
        libraries
    }

    /// Those of the page: of its server alone when it came from one
    #[cfg(target_arch = "wasm32")]
    pub fn of_the_page(ctx: &egui::Context, kept: Kept) -> Libraries {
        if let Some((remote, name)) = crate::platform::own_server::find() {
            return Libraries::of_own_server(ctx, kept, remote, name);
        }
        let mut libraries = Libraries::with_servers(ctx, kept);
        if !libraries.is_in_memory() {
            libraries.open(false, None);
        }
        libraries
    }

    /// The library in memory, and those of the servers the browser is signed in to, the last one
    /// being current
    #[cfg(target_arch = "wasm32")]
    pub(super) fn with_servers(ctx: &egui::Context, kept: Kept) -> Libraries {
        use super::servers::{Secrets, Servers};

        let last = kept.places.get(kept.current).cloned();
        let there = kept.places.clone().into_iter();
        let mut libraries = Libraries::in_memory(ctx, kept);
        libraries.servers = Servers::new(Secrets::System, Some("servers".into()));
        let places = &mut libraries.kept.places;
        places.extend(there.filter(|place| place.on.is_some()));
        let last = last.filter(|place| place.on.is_some());
        let at = last.and_then(|last| libraries.position(&last.path));
        if let Some(at) = at {
            libraries.kept.current = at;
        }
        libraries
    }

    /// Goes to the library in memory: a link never adds anything to a server
    #[cfg(target_arch = "wasm32")]
    pub fn go_to_session(&mut self) {
        let session = self.kept.places.iter().position(|place| place.in_memory);
        if let Some(session) = session.filter(|_| !self.is_in_memory()) {
            self.keep_typed();
            self.kept.current = session;
            self.open(false, None);
        }
    }

    /// Whether the library in memory is the current one
    pub fn is_in_memory(&self) -> bool {
        let place = self.kept.places.get(self.kept.current);
        place.is_some_and(|place| place.in_memory)
    }

    /// Whether the app only has the library in memory, without any flight yet nor on its way
    pub fn is_new(&self) -> bool {
        self.kept.places.len() == 1
            && self.is_in_memory()
            && self.work.is_none()
            && self.given.is_empty()
            && self.shelf().is_none_or(|shelf| {
                let info = shelf.facts.info.as_ref();
                info.is_none_or(|info| info.count == Some(0))
            })
    }

    /// Whether the window is a phone's, which has the simple player alone
    pub fn on_a_phone(&self) -> bool {
        crate::phone::fits(&self.ctx)
    }

    /// Whether the flights are beside the one that plays. The only one of the library in memory has
    /// the window for itself.
    pub fn has_column(&self) -> bool {
        self.column.unwrap_or(!self.is_in_memory())
    }

    /// A second flight in memory opens the column, which then stays
    pub(super) fn open_column(&mut self) {
        if self.column.is_none() && self.is_in_memory() {
            let info = self.shelf().and_then(|shelf| shelf.facts.info.as_ref());
            let several = info.is_some_and(|info| info.count > Some(1));
            self.column = several.then_some(true);
        }
    }

    /// In memory, the flights being added show one after the other: they may come from slow sites
    pub(super) fn list_as_they_come(&mut self) {
        if !self.is_in_memory() || self.shelf().is_none_or(|shelf| shelf.asking) {
            return;
        }
        let Some(work) = &mut self.work else {
            return;
        };
        let more = work.progress.more();
        if std::mem::replace(&mut work.listed, more) < more {
            self.refresh();
        }
    }

    /// A flight comes from this address
    #[cfg(target_arch = "wasm32")]
    pub fn link(&mut self, url: &str, id: &str) {
        self.links.push((url.to_owned(), id.to_owned()));
    }

    /// These flights go for good: the address of the page no longer brings them back
    pub(super) fn unlink_flights(&mut self, ids: &[String]) {
        #[cfg(target_arch = "wasm32")]
        crate::platform::files::drop_links(|url| {
            (self.links.iter()).any(|(link, id)| link == url && ids.contains(id))
        });
        self.links.retain(|(_, id)| !ids.contains(id));
    }

    pub(super) fn open_session(&mut self) {
        let readers = || Readers {
            keychains: self.key.clone(),
            time_zones: Zones::Later(|| Box::pin(crate::flights::time_zones())),
        };
        let library = self.session.get_or_insert_with(|| {
            MemoryLibrary::new(NAME, readers())
                .without_edits()
                .with_limits(LIMITS)
        });
        let handle = Handle::in_memory(library.clone());
        self.state = State::Open(Box::new(Shelf::new(self.serial, handle)));
        self.refresh();
    }
}
