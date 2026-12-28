//! The web app on the address of a server: signed in to it by the cookie of the browser, without
//! asking anything, it opens on one of its libraries. It has these alone: no library of the browser, no
//! other server, and no log opened without being added to one.

use dronerefly_library::LibraryError;
use dronerefly_library_remote::{Offered, Remote};

#[cfg(any(target_arch = "wasm32", test))]
use super::places::Place;
use super::places::Server;
use super::servers::Told;
#[cfg(any(target_arch = "wasm32", test))]
use super::servers::{Secrets, Servers};
use super::{Done, Libraries, State};

/// The server the page came from
pub struct Own {
    /// Without a token
    pub remote: Remote,
    /// As those who manage it call it
    pub name: String,
    /// Its libraries aren't known yet: one opens then
    pub entering: bool,
    asking: bool,
}

impl Libraries {
    /// Those of the server the page came from, alone. The one opened last in this browser opens, or
    /// else the first.
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn of_own_server(
        ctx: &egui::Context,
        kept: super::Kept,
        remote: Remote,
        name: String,
    ) -> Self {
        let mut kept = kept;
        let last = kept
            .places
            .get(kept.current)
            .map(|place| place.path.clone());
        let address = remote.address();
        let on = |place: &Place| place.on.as_ref().is_some_and(|on| on.server == address);
        kept.places.retain(on);
        kept.servers.retain(|server| server.address == address);
        let last = kept
            .places
            .iter()
            .position(|place| Some(&place.path) == last.as_ref());
        kept.current = last.unwrap_or(0);
        let mut libraries = Libraries::closed(ctx, kept);
        libraries.shown = true;
        libraries.servers = Servers::new(Secrets::in_memory(), Some("servers".into()));
        libraries.servers.own = Some(Own {
            remote,
            name,
            entering: true,
            asking: false,
        });
        libraries.enter();
        libraries
    }

    /// Asks the server of the page for its libraries, for one to open
    pub(super) fn enter(&mut self) {
        self.close();
        self.state = State::Opening;
        if let Some(own) = &mut self.servers.own {
            own.entering = true;
        }
        self.ask_own();
    }

    /// The name of the server the page came from: the app has its libraries alone
    pub fn served_by(&self) -> Option<&str> {
        Some(&self.servers.own.as_ref()?.name)
    }

    /// Why no log can be opened: on the page of a server, one goes to the library that is
    /// open, or nowhere
    pub fn refuses_logs(&self) -> Option<&'static str> {
        self.served_by()?;
        let place = self.kept.places.get(self.kept.current);
        let on = place.and_then(|place| place.on.as_ref());
        if !self.any() {
            Some("No library is shared with you yet.")
        } else if self.on_a_phone() {
            Some("Flights are added from a computer.")
        } else if !on.is_some_and(|on| on.adds) {
            Some("You can look at the flights of this library, but not add any.")
        } else {
            None
        }
    }

    /// The server the page came from, once it told its libraries
    pub fn own_server(&self) -> Option<&Server> {
        let own = self.servers.own.as_ref()?;
        let mut servers = self.kept.servers.iter();
        servers.find(|server| server.address == own.remote.address())
    }

    pub fn is_own(&self, server: &Server) -> bool {
        self.own_server() == Some(server)
    }

    /// Asks the server of the page for its libraries: one may have been made, or shared, in another
    /// tab
    pub(super) fn ask_own(&mut self) {
        let Some(own) = self.servers.own.as_mut().filter(|own| !own.asking) else {
            return;
        };
        own.asking = true;
        let remote = own.remote.clone();
        self.jobs
            .spawn(async move { Done::Server(Told::Own(remote.libraries().await)) });
    }

    pub(super) fn own_told(&mut self, offered: Result<Offered, LibraryError>) {
        let Some(own) = &mut self.servers.own else {
            return;
        };
        own.asking = false;
        let entering = std::mem::take(&mut own.entering);
        let remote = own.remote.clone();
        let current = self.kept.places.get(self.kept.current).cloned();
        let offered = match offered {
            Ok(offered) => offered,
            // Told in the place of the library
            Err(error) if entering => {
                self.state = State::Closed(error, Vec::new());
                return;
            }
            // The library that is open tells it
            Err(_) => return,
        };
        let nothing = !self.any();
        self.drop_gone(&remote, &offered);
        let first = self.take_offer(&remote, offered);
        if entering || nothing {
            let last = current.and_then(|place| self.position(&place.path));
            self.kept.current = last.or(first).unwrap_or(0);
            // Without any, nothing opens
            return self.open(false, None);
        }
        self.go_back_to(current.as_ref());
    }

    /// Signs the browser out of the server of the page, which then asks who comes in
    pub(super) fn leave_own(&mut self) {
        self.keep_typed();
        #[cfg(target_arch = "wasm32")]
        self.jobs.spawn(async {
            let left = crate::platform::own_server::sign_out().await;
            Done::Server(Told::OwnLeft(left))
        });
    }

    /// The page again: its server asks to sign in first when the browser isn't any more
    pub(super) fn enter_again(&mut self) {
        self.keep_typed();
        #[cfg(target_arch = "wasm32")]
        crate::platform::own_server::load_again();
    }
}
