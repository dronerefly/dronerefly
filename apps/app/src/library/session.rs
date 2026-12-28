//! The library that lasts as long as the app: on the web, whatever is opened goes there, with nothing
//! to install nor to sign in to.

use dronerefly_library::{Readers, Zones};
use dronerefly_library_memory::MemoryLibrary;

use super::places::Place;
use super::shelf::{Handle, Shelf};
use super::{Kept, Libraries, State};

/// What it is called
const NAME: &str = "This session";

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

    /// Whether the library in memory is the current one
    pub fn is_in_memory(&self) -> bool {
        let place = self.kept.places.get(self.kept.current);
        place.is_some_and(|place| place.in_memory)
    }

    /// Whether the app only has the library in memory, without any flight yet
    pub fn is_new(&self) -> bool {
        self.kept.places.len() == 1
            && self.is_in_memory()
            && self.shelf().is_none_or(|shelf| {
                let info = shelf.facts.info.as_ref();
                info.is_none_or(|info| info.count == Some(0))
            })
    }

    /// Whether the window is a phone's, which has the simple player alone
    pub fn on_a_phone(&self) -> bool {
        crate::phone::fits(&self.ctx)
    }

    pub(super) fn open_session(&mut self) {
        let readers = || Readers {
            keychains: self.key.clone(),
            time_zones: Zones::Later(|| Box::pin(crate::flights::time_zones())),
        };
        let library = self
            .session
            .get_or_insert_with(|| MemoryLibrary::new(NAME, readers()));
        let handle = Handle::in_memory(library.clone());
        self.state = State::Open(Box::new(Shelf::new(self.serial, handle)));
        self.refresh();
    }
}
