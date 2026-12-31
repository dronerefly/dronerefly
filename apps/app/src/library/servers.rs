//! The servers of the user, whose libraries are among those of the app: signing in to one, what it
//! offers, what the others change there, and its end.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dronerefly_flight_log::sha256;
use dronerefly_flight_views::internal::widgets::Tone;
use dronerefly_library::{LibraryError, LibraryInfo};
use dronerefly_library_remote::cache;
use dronerefly_library_remote::{KeptLibrary, Offered, Remote, SigningIn};

#[cfg(not(target_arch = "wasm32"))]
use super::on_disk::computer;
use super::own::Own;
use super::places::{OnServer, Place, Server};
use super::shelf::{Facts, Found, Handle, Shelf, AHEAD};
#[cfg(not(target_arch = "wasm32"))]
use super::Kept;
use super::{facts, flights, sentence, Action, Asked, Confirm, Confirmed, Done, Libraries, State};
use crate::platform::secret;
#[cfg(target_arch = "wasm32")]
use crate::platform::sign_in;
use web_time::Instant;

/// How often the changes of the others are looked for, and a server that didn't answer is asked
const WATCH: Duration = Duration::from_secs(30);
const WATCH_AWAY: Duration = Duration::from_secs(15);

/// Where what opens the servers is kept: apart from the user's own in a test or a capture
#[derive(Clone)]
pub enum Secrets {
    System,
    Memory(Arc<Mutex<BTreeMap<String, String>>>),
}

impl Secrets {
    pub fn in_memory() -> Secrets {
        Secrets::Memory(Arc::default())
    }

    /// The name of a file too
    fn name(address: &str) -> String {
        format!("server-{}", &sha256(address.as_bytes())[..16])
    }

    pub fn save(&self, address: &str, token: &str) -> Result<(), String> {
        match self {
            Secrets::System => secret::save(&Self::name(address), token).map(drop),
            Secrets::Memory(all) => {
                let mut all = all.lock().unwrap_or_else(PoisonError::into_inner);
                all.insert(address.to_owned(), token.to_owned());
                Ok(())
            }
        }
    }

    fn load(&self, address: &str) -> Result<Option<String>, String> {
        match self {
            Secrets::System => {
                let kept = secret::load(&Self::name(address))?;
                Ok(kept.map(|(token, _)| token))
            }
            Secrets::Memory(all) => {
                let all = all.lock().unwrap_or_else(PoisonError::into_inner);
                Ok(all.get(address).cloned())
            }
        }
    }

    fn remove(&self, address: &str) -> Result<(), String> {
        match self {
            Secrets::System => secret::remove(&Self::name(address)),
            Secrets::Memory(all) => {
                let mut all = all.lock().unwrap_or_else(PoisonError::into_inner);
                all.remove(address);
                Ok(())
            }
        }
    }
}

/// What a screen asks of a server
#[derive(Debug, Clone)]
pub enum ServerAction {
    /// Signs in to this one, or to one whose address is typed
    Connect(Option<String>),
    /// Asks again a server that didn't answer
    TryAgain,
    /// Opens a page of a server in the browser
    Page(String),
    SignOut,
    /// Of the server the page came from, whatever library is open
    SignOutOfOwn,
    /// Once confirmed
    RemoveServer,
    /// Erases what is kept of the current library
    #[cfg(not(target_arch = "wasm32"))]
    ClearKept,
    /// Takes the current library off the list at once: it is no longer the user's
    Forget,
    /// Where the logs go that the current library doesn't take, none to be asked each time
    Instead(Option<PathBuf>),
}

impl From<ServerAction> for Action {
    fn from(action: ServerAction) -> Action {
        Action::Server(action)
    }
}

/// The dialog that signs in to a server
pub struct Connect {
    /// What another one asked is let go
    id: u64,
    pub typed: String,
    pub focus: bool,
    pub error: Option<String>,
    pub step: Step,
}

pub enum Step {
    /// The address is typed
    Address,
    /// The server is asked for its page
    Looking,
    /// The page is open in the browser
    Browser {
        page: String,
        host: String,
        /// A browser may keep it from opening
        opened: bool,
        wait: Arc<AtomicBool>,
    },
}

impl Drop for Connect {
    fn drop(&mut self) {
        if let Step::Browser { wait, .. } = &self.step {
            wait.store(false, Ordering::Relaxed);
        }
    }
}

/// What came of a question to a server
pub enum Told {
    /// A library of a server, as it is known from before
    Joined(u64, Result<(Remote, KeptLibrary), LibraryError>),
    /// What was last seen of it
    Seen(u64, Option<Box<(Facts, Found)>>),
    /// Whether it changed
    Watched(u64, Result<LibraryInfo, LibraryError>),
    Offered(String, Result<Offered, LibraryError>),
    /// By the server the page came from
    Own(Result<Offered, LibraryError>),
    /// The browser is signed out of it, or why it isn't
    #[cfg(target_arch = "wasm32")]
    OwnLeft(Result<(), String>),
    /// The page to open in the browser
    Page(u64, Result<SigningIn, LibraryError>),
    /// With why its token couldn't be kept
    SignedIn(u64, Result<(Remote, Offered, Option<String>), LibraryError>),
    /// What was kept of a server is erased, or why it couldn't be
    Left(Result<(), String>),
}

/// What is known of the servers while the app runs
pub struct Servers {
    /// Those whose token is known
    remotes: HashMap<String, Remote>,
    /// The one the page came from
    pub own: Option<Own>,
    pub secrets: Secrets,
    /// Where what is seen of the libraries is kept
    pub cache: Option<PathBuf>,
    pub connect: Option<Connect>,
    connects: u64,
    /// When the library open was last looked at
    watched: Option<Instant>,
    watching: bool,
    focused: bool,
    was_away: bool,
}

impl Servers {
    pub fn new(secrets: Secrets, cache: Option<PathBuf>) -> Servers {
        Servers {
            remotes: HashMap::new(),
            own: None,
            secrets,
            cache,
            connect: None,
            connects: 0,
            watched: None,
            watching: false,
            focused: true,
            was_away: false,
        }
    }

    /// The folder of a server
    fn folder(&self, address: &str) -> Option<PathBuf> {
        Some(self.cache.as_ref()?.join(short(address)))
    }
}

/// The name of a folder
fn short(text: &str) -> String {
    sha256(text.as_bytes())[..16].to_owned()
}

impl Libraries {
    /// Those of a server alone, that a token opens: for the captures
    #[cfg(not(target_arch = "wasm32"))]
    pub fn of_server(ctx: &egui::Context, address: &str, token: String) -> Libraries {
        let mut libraries = Libraries::closed(ctx, Kept::default());
        let cache = std::env::temp_dir().join(format!("dronerefly-{}", std::process::id()));
        libraries.servers.cache = Some(cache);
        let offered = Remote::new(address, Some(token)).and_then(|remote| {
            let offered = pollster::block_on(remote.libraries())?;
            Ok((remote, offered))
        });
        match offered {
            Ok((remote, offered)) => {
                let (address, token) = (remote.address(), remote.token().unwrap_or_default());
                let _ = libraries.servers.secrets.save(address, token);
                libraries.take_offer(&remote, offered);
                libraries.shown = true;
                libraries.open(false, None);
            }
            Err(error) => libraries.toast(sentence(&error), Tone::Error),
        }
        libraries
    }

    /// Opens a library of a server: as it was last seen, then as it is
    pub(super) fn join(&mut self, place: Place, on: OnServer) {
        let serial = self.serial;
        let own = self.servers.own.as_ref().map(|own| &own.remote);
        let own = own.filter(|own| own.address() == on.server);
        let known = self.servers.remotes.get(&on.server).or(own).cloned();
        let secrets = self.servers.secrets.clone();
        self.jobs.spawn(async move {
            let joined = || {
                let remote = match known {
                    Some(remote) => remote,
                    None => {
                        let token = secrets.load(&on.server).map_err(LibraryError::Other)?;
                        let token = token.ok_or(LibraryError::SignedOut)?;
                        Remote::new(&on.server, Some(token))?
                    }
                };
                let library = remote.library(&on.id, &on.url)?;
                Ok((remote, KeptLibrary::new(library, place.path)))
            };
            Done::Server(Told::Joined(serial, joined()))
        });
    }

    fn joined(&mut self, remote: Remote, library: KeptLibrary) {
        let address = remote.address().to_owned();
        self.servers.remotes.insert(address.clone(), remote.clone());
        self.servers.watched = Some(Instant::now());
        self.servers.was_away = false;
        let shelf = Shelf::new(self.serial, Handle::on_server(library.clone()));
        let (query, page) = shelf.question();
        self.state = State::Open(Box::new(shelf));
        let serial = self.serial;
        self.jobs.spawn(async move {
            let kept = library.as_kept();
            let facts = facts(&kept).await;
            let found = flights(&kept, &query, page, AHEAD).await;
            let seen = facts.ok().zip(found.ok()).map(Box::new);
            Done::Server(Told::Seen(serial, seen))
        });
        self.refresh();
        self.jobs.spawn(async move {
            let offered = remote.libraries().await;
            Done::Server(Told::Offered(address, offered))
        });
    }

    /// How a server is called: that of the page by its name, the others by that of their network
    fn name_of(&self, remote: &Remote) -> String {
        let own = self.servers.own.as_ref();
        let own = own.filter(|own| own.remote.address() == remote.address());
        own.map_or_else(|| remote.host(), |own| own.name.clone())
    }

    /// Takes off the list the libraries a server doesn't offer any more, as another account may not
    /// have them all, and the changes another account made
    pub(super) fn drop_gone(&mut self, remote: &Remote, offered: &Offered) {
        let address = remote.address();
        let there = |id: &str| offered.libraries.iter().any(|one| one.info.id == id);
        let theirs = |place: &Place| place.on.as_ref().is_some_and(|on| on.server == address);
        let gone = |place: &Place| {
            let on = place.on.as_ref().filter(|on| on.server == address);
            on.is_some_and(|on| !there(&on.id))
        };
        let mut servers = self.kept.servers.iter();
        let known = servers.find(|server| server.address == address);
        let other = known.is_some_and(|known| known.account != offered.account);
        let places = &self.kept.places;
        self.kept.unsent.retain(|one| {
            let mut places = places.iter();
            let place = places.find(|place| place.path == one.library);
            !place.is_some_and(|place| gone(place) || other && theirs(place))
        });
        let paths = places.iter().filter(|place| gone(place));
        let paths = paths.map(|place| place.path.clone()).collect();
        self.kept.places.retain(|place| !gone(place));
        self.erase(paths);
    }

    /// The libraries a server offers are in the list, under the names they have now: where the
    /// first new one is, else the first
    pub(super) fn take_offer(&mut self, remote: &Remote, offered: Offered) -> Option<usize> {
        let address = remote.address().to_owned();
        let folder = self.servers.folder(&address);
        let server = Server {
            address: address.clone(),
            host: self.name_of(remote),
            account: offered.account,
            page: offered.account_page,
            manage: offered.manage,
        };
        match (self.kept.servers.iter_mut()).find(|known| known.address == address) {
            Some(known) => *known = server,
            None => self.kept.servers.push(server),
        }
        let (mut first, mut new) = (None, None);
        for one in offered.libraries {
            let on = OnServer {
                server: address.clone(),
                id: one.info.id.clone(),
                url: one.library.url().to_owned(),
                adds: one.info.can.add,
                manage: one.manage,
            };
            let same = |place: &Place| {
                let known = place.on.as_ref();
                known.is_some_and(|known| known.server == on.server && known.id == on.id)
            };
            let at = match self.kept.places.iter().position(same) {
                Some(at) => at,
                None => {
                    let Some(folder) = &folder else {
                        continue;
                    };
                    self.kept.places.push(Place {
                        path: folder.join(short(&on.id)),
                        ..Place::default()
                    });
                    let at = self.kept.places.len() - 1;
                    new.get_or_insert(at);
                    at
                }
            };
            first.get_or_insert(at);
            let place = &mut self.kept.places[at];
            place.name = one.info.name;
            place.on = Some(on);
        }
        self.asked.push(Asked::Save);
        new.or(first)
    }

    /// Does what a screen asks of a server
    pub(super) fn act_on_server(&mut self, action: ServerAction) {
        match action {
            ServerAction::Connect(to) => self.connect(to),
            ServerAction::TryAgain => self.look(),
            ServerAction::Page(page) => drop(open_page(&self.ctx, &page)),
            ServerAction::SignOut => {
                let server = self.server();
                if server.is_some_and(|server| self.is_own(server)) {
                    return self.leave_own();
                }
                if let Some(address) = server.map(|server| server.address.clone()) {
                    self.leave(&address, false);
                }
            }
            ServerAction::SignOutOfOwn => self.leave_own(),
            ServerAction::RemoveServer => {
                let server = self.server();
                self.confirm = server.map(|server| Confirm::server(&server.host, &server.address));
            }
            #[cfg(not(target_arch = "wasm32"))]
            ServerAction::ClearKept => self.clear_kept(),
            ServerAction::Forget => {
                let current = self.kept.places.get(self.kept.current);
                if current.is_some_and(|place| place.on.is_some()) {
                    self.take_off(self.kept.current);
                }
            }
            ServerAction::Instead(to) => {
                if let Some(place) = self.kept.places.get_mut(self.kept.current) {
                    place.instead = to;
                    self.asked.push(Asked::Save);
                }
            }
        }
    }

    /// The dialog that signs in: to the server given, whose page opens at once
    pub(super) fn connect(&mut self, to: Option<String>) {
        let own = self.servers.own.as_ref();
        if to.is_some() && to.as_deref() == own.map(|own| own.remote.address()) {
            return self.enter_again();
        }
        self.servers.connects += 1;
        let look = to.is_some();
        self.servers.connect = Some(Connect {
            id: self.servers.connects,
            typed: to.unwrap_or_default(),
            focus: true,
            error: None,
            step: Step::Address,
        });
        if look {
            self.find_server();
        }
    }

    /// Asks the server of the address typed for its page
    pub(super) fn find_server(&mut self) {
        let Some(connect) = &mut self.servers.connect else {
            return;
        };
        connect.step = Step::Looking;
        connect.error = None;
        let (id, typed) = (connect.id, connect.typed.clone());
        self.jobs.spawn(async move {
            let page = async {
                let (remote, invitation) = Remote::find(&typed)?;
                let invitation = invitation.as_deref();
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let device = format!("DroneRefly on {}", computer());
                    remote.sign_in(&device, invitation).await
                }
                #[cfg(target_arch = "wasm32")]
                {
                    if !sign_in::may_reach(&remote) {
                        let why = "a browser only lets this page reach servers by https: use the \
                                   desktop app for this one";
                        return Err(LibraryError::Other(why.into()));
                    }
                    let device = "DroneRefly in a browser";
                    (remote.sign_in(device, invitation, sign_in::comes_back_to()?)).await
                }
            };
            Done::Server(Told::Page(id, page.await))
        });
    }

    fn page_found(&mut self, id: u64, page: Result<SigningIn, LibraryError>) {
        let secrets = self.servers.secrets.clone();
        let connect = self.servers.connect.as_mut();
        let Some(connect) = connect.filter(|connect| connect.id == id) else {
            return;
        };
        let signing_in = match page {
            Ok(signing_in) => signing_in,
            Err(error) => {
                connect.step = Step::Address;
                connect.focus = true;
                connect.error = Some(not_found(&error));
                return;
            }
        };
        let page = signing_in.page().to_owned();
        let opened = open_page(&self.ctx, &page);
        let wait = Arc::new(AtomicBool::new(true));
        connect.step = Step::Browser {
            page,
            host: signing_in.host(),
            opened,
            wait: wait.clone(),
        };
        self.jobs.spawn(async move {
            let signed_in = async {
                let go_on = || wait.load(Ordering::Relaxed);
                #[cfg(not(target_arch = "wasm32"))]
                let remote = signing_in.wait(go_on).await?;
                #[cfg(target_arch = "wasm32")]
                let remote = sign_in::wait(&signing_in, go_on).await?;
                let offered = remote.libraries().await?;
                let token = remote.token().unwrap_or_default();
                let kept = secrets.save(remote.address(), token);
                Ok((remote, offered, kept.err()))
            };
            Done::Server(Told::SignedIn(id, signed_in.await))
        });
    }

    fn signed_in(
        &mut self,
        id: u64,
        signed_in: Result<(Remote, Offered, Option<String>), LibraryError>,
    ) {
        let connect = self.servers.connect.as_mut();
        let Some(connect) = connect.filter(|connect| connect.id == id) else {
            // Given up meanwhile: this device isn't let in for nothing
            if let Ok((remote, ..)) = signed_in {
                let secrets = self.servers.secrets.clone();
                self.jobs.spawn(async move {
                    let _ = secrets.remove(remote.address());
                    let _ = remote.sign_out().await;
                    Done::Server(Told::Left(Ok(())))
                });
            }
            return;
        };
        let (remote, offered, not_kept) = match signed_in {
            Ok(signed_in) => signed_in,
            Err(error) => {
                connect.step = Step::Address;
                connect.error = Some(match error {
                    LibraryError::Stopped => "It wasn't signed in.".to_owned(),
                    error => not_found(&error),
                });
                return;
            }
        };
        self.servers.connect = None;
        if let Some(why) = not_kept {
            let said = format!("You will have to sign in again at the next launch: {why}.");
            self.toast(said, Tone::Warning);
        }
        self.keep_typed();
        let address = remote.address().to_owned();
        let was_here = |on: &OnServer| on.server == address;
        let current = self.kept.places.get(self.kept.current).cloned();
        let again = current
            .clone()
            .filter(|place| place.on.as_ref().is_some_and(was_here));
        let again = again.map(|place| place.path);
        self.drop_gone(&remote, &offered);
        self.servers.remotes.insert(address, remote.clone());
        let host = remote.host();
        let Some(first) = self.take_offer(&remote, offered) else {
            self.toast(
                format!("Signed in to {host}, where you have no library yet."),
                Tone::Neutral,
            );
            return self.go_back_to(current.as_ref());
        };
        // The one that asked to sign in again, else a new one
        let again = again.and_then(|path| self.position(&path));
        self.kept.current = again.unwrap_or(first);
        self.shown = true;
        self.open(false, None);
    }

    #[cfg(test)]
    pub fn signs_in_for_test(&mut self, remote: Remote, offered: Offered, why: Option<String>) {
        let id = self.servers.connects;
        self.signed_in(id, Ok((remote, offered, why)));
    }

    /// Erases what was kept of libraries, off the UI thread
    fn erase(&mut self, folders: Vec<PathBuf>) {
        if folders.is_empty() {
            return;
        }
        self.jobs.spawn(async move {
            let erased = folders.iter().try_for_each(|folder| cache::erase(folder));
            let erased = erased.map_err(|error| error.to_string());
            Done::Server(Told::Left(erased))
        });
    }

    /// Erases what was kept of the current library. It is still open, and keeps what it sees next.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn clear_kept(&mut self) {
        let place = self.kept.places.get(self.kept.current);
        let folder = place.filter(|place| place.on.is_some());
        if let Some(folder) = folder.map(|place| place.path.clone()) {
            // Measured once it is erased
            self.settings.size = None;
            self.settings.measuring = true;
            self.erase(vec![folder]);
        }
    }

    /// Signs this computer out of a server, and erases what was kept of it. Its libraries stay in
    /// the list, unless they are to go.
    pub(super) fn leave(&mut self, address: &str, remove: bool) {
        self.keep_typed();
        let known = self.servers.remotes.remove(address);
        let (secrets, folder) = (self.servers.secrets.clone(), self.servers.folder(address));
        let server = address.to_owned();
        self.jobs.spawn(async move {
            // Here first, whatever the server says
            let token = secrets.load(&server).ok().flatten();
            let removed = secrets.remove(&server);
            let erased = folder.map_or(Ok(()), |folder| cache::erase(&folder));
            let remote = known.or_else(|| Remote::new(&server, Some(token?)).ok());
            if let Some(remote) = remote {
                let _ = remote.sign_out().await;
            }
            let erased = erased.map_err(|error| error.to_string());
            Done::Server(Told::Left(removed.and(erased)))
        });
        let there = |place: &Place| place.on.as_ref().is_some_and(|on| on.server == address);
        let current = self.kept.places.get(self.kept.current).cloned();
        let was_current = current.as_ref().is_some_and(there);
        if !remove {
            if was_current {
                self.close();
                self.state = State::Closed(LibraryError::SignedOut, Vec::new());
            }
            return;
        }
        self.kept.servers.retain(|server| server.address != address);
        self.kept.places.retain(|place| !there(place));
        self.asked.push(Asked::Save);
        self.kept.unsent.retain(|one| {
            let places = &self.kept.places;
            places.iter().any(|place| place.path == one.library)
        });
        self.go_back_to(current.as_ref());
    }

    /// Libraries went off the list: the one that was current is again, or else the first
    pub(super) fn go_back_to(&mut self, current: Option<&Place>) {
        if self.kept.places.is_empty() {
            return self.none_left();
        }
        let at = current.and_then(|place| self.position(&place.path));
        self.kept.current = at.unwrap_or(0);
        if at.is_none() {
            self.open(false, None);
        }
    }

    /// A question the server didn't answer, or refused to this account. False when the error is
    /// about the question itself.
    pub(super) fn lost(&mut self, serial: u64, error: &LibraryError) -> bool {
        let shelf = self.shelf().filter(|shelf| shelf.serial == serial);
        let Some(shelf) = shelf.filter(|shelf| shelf.handle.kept.is_some()) else {
            return false;
        };
        match error {
            LibraryError::SignedOut | LibraryError::NoAccess => {}
            LibraryError::Unavailable(_) if shelf.facts.info.is_none() && !shelf.asking => {}
            // Told over the flights
            LibraryError::Unavailable(_) => return true,
            _ => return false,
        }
        if *error == LibraryError::SignedOut {
            if let Some(address) = self.server().map(|server| server.address.clone()) {
                self.servers.remotes.remove(&address);
            }
        }
        self.state = State::Closed(error.clone(), Vec::new());
        true
    }

    /// Looks at what the others changed in the library on the screen
    pub(super) fn watch(&mut self) {
        // A page that is hidden draws nothing: it may only see that the focus came
        let comes = egui::Event::WindowFocused(true);
        let (focused, comes) = (self.ctx).input(|i| (i.focused, i.events.contains(&comes)));
        let was = std::mem::replace(&mut self.servers.focused, focused);
        let back = focused && (comes || !was);
        if back {
            self.ask_own();
        }
        if !(self.shown || self.has_column()) || self.servers.watching {
            return;
        }
        let Some(kept) = self.shelf().and_then(|shelf| shelf.handle.kept.clone()) else {
            return;
        };
        let away = kept.away().is_some();
        // It answers again
        if std::mem::replace(&mut self.servers.was_away, away) && !away {
            self.refresh();
        }
        let every = if away { WATCH_AWAY } else { WATCH };
        let since = self.servers.watched.map_or(every, |at| at.elapsed());
        if since < every && !back {
            self.ctx.request_repaint_after(every - since);
            return;
        }
        self.look();
    }

    /// Asks the server whether the library changed
    pub(super) fn look(&mut self) {
        let Some(kept) = self.shelf().and_then(|shelf| shelf.handle.kept.clone()) else {
            return;
        };
        self.servers.watching = true;
        kept.try_again();
        self.ask(|handle, serial| async move {
            Done::Server(Told::Watched(serial, handle.library.info().await))
        });
    }

    fn watched(&mut self, serial: u64, info: Result<LibraryInfo, LibraryError>) {
        self.servers.watching = false;
        self.servers.watched = Some(Instant::now());
        match info {
            Err(error) => {
                self.lost(serial, &error);
            }
            Ok(info) if self.is_current(serial) => {
                let known = self.shelf().and_then(|shelf| shelf.facts.info.as_ref());
                if known.is_some_and(|known| *known != info) {
                    self.refresh();
                }
            }
            Ok(_) => {}
        }
    }

    pub(super) fn told(&mut self, told: Told) {
        match told {
            Told::Joined(serial, _) if serial != self.serial => {}
            Told::Joined(_, Ok((remote, library))) => self.joined(remote, library),
            Told::Joined(_, Err(error)) => self.state = State::Closed(error, Vec::new()),
            Told::Seen(serial, Some(seen)) => {
                let shelf = self.shelf_mut().filter(|shelf| shelf.serial == serial);
                // The server was faster
                if let Some(shelf) = shelf.filter(|shelf| shelf.facts.info.is_none()) {
                    let (facts, found) = *seen;
                    shelf.facts = facts;
                    if shelf.rows.is_empty() && !shelf.is_filtered() {
                        shelf.found(found, false);
                    }
                }
            }
            Told::Seen(_, None) => {}
            Told::Watched(serial, info) => self.watched(serial, info),
            Told::Offered(address, Ok(offered)) => {
                let remote = self.servers.remotes.get(&address).cloned();
                if let Some(remote) = remote {
                    self.take_offer(&remote, offered);
                }
            }
            // The library itself tells it
            Told::Offered(_, Err(_)) => {}
            Told::Own(offered) => self.own_told(offered),
            #[cfg(target_arch = "wasm32")]
            Told::OwnLeft(Ok(())) => self.enter_again(),
            #[cfg(target_arch = "wasm32")]
            Told::OwnLeft(Err(why)) => {
                self.toast(format!("You are still signed in: {why}."), Tone::Error);
            }
            Told::Page(id, page) => self.page_found(id, page),
            Told::SignedIn(id, signed_in) => self.signed_in(id, signed_in),
            #[cfg(target_arch = "wasm32")]
            Told::Left(Ok(())) => {}
            #[cfg(not(target_arch = "wasm32"))]
            Told::Left(Ok(())) => {
                self.settings.size = None;
                self.settings.measuring = false;
                self.settings.measured = false;
            }
            Told::Left(Err(why)) => {
                let said = format!("What was kept on this computer couldn't be erased: {why}.");
                self.toast(said, Tone::Warning);
            }
        }
    }

    /// Makes room for what will be seen
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn trim_kept(&mut self) {
        let Some(folder) = self.servers.cache.clone() else {
            return;
        };
        if !self.kept.servers.is_empty() {
            self.jobs.spawn(async move {
                cache::trim(&folder, cache::MAX_KEPT);
                Done::Server(Told::Left(Ok(())))
            });
        }
    }
}

/// Opens a page of a server in the browser. False when the browser kept it from opening.
pub(super) fn open_page(ctx: &egui::Context, page: &str) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    ctx.open_url(egui::OpenUrl::new_tab(page));
    #[cfg(target_arch = "wasm32")]
    {
        let _ = ctx;
        sign_in::open(page)
    }
    #[cfg(not(target_arch = "wasm32"))]
    true
}

/// Why a server couldn't be signed in to
fn not_found(error: &LibraryError) -> String {
    match error {
        LibraryError::Unavailable(_)
        | LibraryError::Unsupported
        | LibraryError::NotFound(_)
        | LibraryError::NoAccess => {
            "No DroneRefly server answers there. Check the address, or your network.".to_owned()
        }
        LibraryError::Other(why) if why.starts_with("unexpected response from the server") => {
            "This isn't the address of a DroneRefly server.".to_owned()
        }
        error => sentence(error),
    }
}

impl Confirm {
    fn server(host: &str, address: &str) -> Confirm {
        Confirm {
            title: format!("Remove {host} from DroneRefly?"),
            text: match cfg!(target_arch = "wasm32") {
                true => "This browser is signed out. The libraries stay on the server.",
                false => {
                    "This computer is signed out, and what it kept of the libraries of this \
                     server is erased. They stay on the server."
                }
            }
            .to_owned(),
            button: "Remove",
            yes: Confirmed::Server(address.to_owned()),
        }
    }
}
