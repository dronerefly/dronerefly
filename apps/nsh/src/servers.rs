//! The servers whose libraries are read live: signing in to them through the browser, the libraries
//! they offer, and what others change there. Accounts are managed on the pages of the server alone.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use dronerefly_flight_log::sha256;
use dronerefly_library::LibraryError;
use dronerefly_library_remote::{Offered, Remote, SigningIn, cache};
use nsh_core::element::input;
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

use crate::app::Tabs;
use crate::controls::button;
use crate::held::{told, work};
use crate::libraries::{self, Libraries, Place};
use crate::look::{self, FONT, INK, RADIUS, small};
use crate::notices::{More, Says};
use crate::shelf::State;
use crate::sounds::Tone;

#[cfg(not(target_arch = "wasm32"))]
mod computer;
#[cfg(target_arch = "wasm32")]
mod page;

#[cfg(not(target_arch = "wasm32"))]
use computer as here;
#[cfg(target_arch = "wasm32")]
use page as here;

use here::{Tokens, aside, folder};

/// How often the library shown is asked whether others changed it
const WATCH: Duration = match cfg!(test) {
    true => Duration::from_millis(300),
    false => Duration::from_secs(30),
};
/// The same while its server can't be reached
const WATCH_AWAY: Duration = match cfg!(test) {
    true => Duration::from_millis(300),
    false => Duration::from_secs(15),
};

/// One that was signed in to, as it is kept from one start to the next
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    /// Of its interface, which it is known by
    pub address: String,
    /// Its name on the network
    pub host: String,
    /// The one it gives itself
    pub name: String,
    /// The name of who signed in
    pub account: Option<String>,
    /// Their page there
    pub page: Option<String>,
    /// Where they make libraries, when they may
    pub manage: Option<String>,
    /// The user signed out, and its libraries are still in the list
    pub is_out: bool,
}

impl Server {
    /// As people call it
    pub fn title(&self) -> &str {
        match self.name.trim() {
            "" => &self.host,
            name => name,
        }
    }
}

/// Where a library is on a server
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OnServer {
    pub server: String,
    pub id: String,
    pub url: String,
    /// It takes flights from this user
    pub adds: bool,
    /// The page where its members are managed, for those who may
    pub manage: Option<String>,
}

/// Those signed in to since the app started, by their address. Its clones have the same ones.
#[derive(Clone, Default)]
struct Known(Rc<RefCell<HashMap<String, Remote>>>);

impl Known {
    fn get(&self, address: &str) -> Option<Remote> {
        self.0.borrow().get(address).cloned()
    }

    fn insert(&self, remote: &Remote) {
        let address = remote.address().to_owned();
        self.0.borrow_mut().insert(address, remote.clone());
    }

    fn remove(&self, address: &str) -> Option<Remote> {
        self.0.borrow_mut().remove(address)
    }
}

/// Of the whole app
fn known() -> Known {
    untracked(|| global::<Known>().get())
}

/// What the token of a server is kept under
fn name(address: &str) -> String {
    format!("server-{}", short(address))
}

/// The name of a folder
fn short(text: &str) -> String {
    sha256(text.as_bytes())[..16].to_owned()
}

/// A server, with the token kept for it
pub async fn remote(address: &str) -> Result<Remote, LibraryError> {
    if let Some(remote) = known().get(address) {
        return Ok(remote);
    }
    let (tokens, of) = (Tokens::here(), name(address));
    let token = aside(move || tokens.load(&of)).await;
    let token = token.map_err(LibraryError::Other)?;
    let remote = Remote::new(address, Some(token.ok_or(LibraryError::SignedOut)?))?;
    known().insert(&remote);
    Ok(remote)
}

/// A server doesn't take the token of its libraries any more, one of which is kept there
pub fn forget(root: &Path) {
    let is_there = |address: &String| root.parent() == folder_of(address).as_deref();
    known()
        .0
        .borrow_mut()
        .retain(|address, _| !is_there(address));
}

fn folder_of(address: &str) -> Option<PathBuf> {
    Some(folder()?.join(short(address)))
}

/// Where the libraries of servers are asked about, as long as the app runs
pub fn start(tabs: &Rc<Tabs>) {
    if tabs
        .libraries
        .servers
        .with_untracked(|servers| !servers.is_empty())
    {
        here::trim();
    }
    let of = tabs.clone();
    tabs.shelf.spawn(async move {
        loop {
            let away = of.shelf.away.get_untracked().is_some();
            let closed = of.shelf.state.get_untracked() != State::Open;
            timer(if away || closed { WATCH_AWAY } else { WATCH }).await;
            look(&of).await;
        }
    });
    // Coming back to the app is when one wants to know
    let of = tabs.clone();
    here::on_return(Rc::new(move || of.shelf.watch()));
}

async fn look(tabs: &Rc<Tabs>) {
    // Those that offered nothing yet: a library may be shared since
    let servers = tabs.libraries.servers.get_untracked();
    for server in servers {
        if tabs.libraries.of_server(&server.address).is_empty()
            && let Ok(remote) = remote(&server.address).await
        {
            offers(tabs, remote).await;
        }
    }
    let Some(on) = tabs.libraries.shown_on() else {
        return;
    };
    match tabs.shelf.state.get_untracked() {
        State::Open => tabs.shelf.watch(),
        // Without a word until it answers
        State::Closed(LibraryError::Unavailable(_)) => {
            let Ok(remote) = remote(&on.server).await else {
                return;
            };
            let answers = work(async move { remote.libraries().await }).await;
            let still = tabs.libraries.shown_on().as_ref() == Some(&on)
                && matches!(tabs.shelf.state.get_untracked(), State::Closed(_));
            if still && !matches!(answers, Err(LibraryError::Unavailable(_))) {
                libraries::again(tabs, false);
            }
        }
        _ => {}
    }
}

/// Asks a server what it offers now
pub async fn offers(tabs: &Rc<Tabs>, remote: Remote) {
    let of = remote.clone();
    let asked = work(async move { Ok((name_of(&of).await, of.libraries().await?)) }).await;
    // Signed out meanwhile
    if known().get(remote.address()).is_none() {
        return;
    }
    let is_empty = || tabs.libraries.served && tabs.libraries.is_empty();
    match asked {
        Ok((name, offered)) => {
            let waits = is_empty();
            match take(tabs, &remote, name, offered) {
                Some(first) if waits => libraries::switch(tabs, &first),
                None if is_empty() => {
                    let none = LibraryError::NotFound("a library".to_owned());
                    tabs.shelf.state.set(State::Closed(none));
                }
                _ => {}
            }
        }
        // Otherwise the library that is open tells it
        Err(error) if is_empty() => tabs.shelf.state.set(State::Closed(error)),
        Err(_) => {}
    }
}

/// Asks the server of the page for its libraries, one of which then opens
pub fn enter(tabs: &Rc<Tabs>) {
    let servers = tabs.libraries.servers.get_untracked();
    let Some(server) = servers.into_iter().next() else {
        return;
    };
    tabs.shelf.state.set(State::Opening);
    tabs.shelf.name.set(server.title().to_owned());
    let of = tabs.clone();
    tabs.shelf.spawn(async move {
        match remote(&server.address).await {
            Ok(remote) => offers(&of, remote).await,
            Err(error) => of.shelf.state.set(State::Closed(error)),
        }
    });
}

/// The server that gave the page of the app, as it is known at the start
#[cfg(target_arch = "wasm32")]
pub fn of_the_page() -> Option<Server> {
    let (remote, name) = here::of_the_page()?;
    known().insert(&remote);
    Some(Server {
        address: remote.address().to_owned(),
        host: remote.host(),
        name,
        ..Server::default()
    })
}

/// What a server calls itself, if it tells
async fn name_of(remote: &Remote) -> Option<String> {
    Some(remote.service().await.ok()?.name)
}

/// The libraries a server offers are in the list, under the names they have now. Gives the first
/// new one, else the first.
fn take(
    tabs: &Rc<Tabs>,
    remote: &Remote,
    name: Option<String>,
    offered: Offered,
) -> Option<PathBuf> {
    let address = remote.address().to_owned();
    let folder = folder_of(&address)?;
    let Libraries {
        places, servers, ..
    } = tabs.libraries;
    let mut all = servers.get_untracked();
    let before = all.iter().find(|known| known.address == address);
    let name = name.or_else(|| Some(before?.name.clone()));
    let server = Server {
        address: address.clone(),
        host: remote.host(),
        name: name.unwrap_or_default(),
        account: offered.account,
        page: offered.account_page,
        manage: offered.manage,
        is_out: false,
    };
    match all.iter_mut().find(|known| known.address == address) {
        Some(known) => *known = server,
        None => all.push(server),
    }
    let mut listed = places.get_untracked();
    let (mut first, mut new) = (None, None);
    for one in offered.libraries {
        let on = OnServer {
            server: address.clone(),
            id: one.info.id.clone(),
            url: one.library.url().to_owned(),
            adds: one.info.can.add,
            manage: one.manage,
        };
        let path = folder.join(short(&on.id));
        first.get_or_insert_with(|| path.clone());
        match listed.iter_mut().find(|place| place.path == path) {
            Some(place) => {
                place.name = one.info.name;
                place.on = Some(on);
            }
            None => {
                new.get_or_insert_with(|| path.clone());
                listed.push(Place::on_server(one.info.name, path, on));
            }
        }
    }
    batch(|| {
        if servers.with_untracked(|servers| *servers != all) {
            servers.set(all);
        }
        if places.with_untracked(|places| *places != listed) {
            places.set(listed);
        }
    });
    new.or(first)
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
        LibraryError::Other(why) if why.starts_with("the server's answer isn't known") => {
            "This isn't the address of a DroneRefly server.".to_owned()
        }
        error => told(error),
    }
}

/// Whether this address is of a server already signed in to, without an invitation there
fn is_in(tabs: &Tabs, typed: &str) -> bool {
    let Ok((remote, None)) = Remote::find(typed) else {
        return false;
    };
    let is_listed = !tabs.libraries.of_server(remote.address()).is_empty();
    is_listed && known().get(remote.address()).is_some()
}

/// Asks for the address of a server, then signs in to it
pub fn ask(tabs: &Rc<Tabs>) {
    ask_again(tabs, String::new(), None);
}

/// Signs in again to a server, whose page opens at once
pub fn sign_in(tabs: &Rc<Tabs>, address: &str) {
    #[cfg(target_arch = "wasm32")]
    if tabs.libraries.served {
        return here::load_again();
    }
    ask_again(tabs, address.to_owned(), Some(address.to_owned()));
}

/// With what was typed before, and at once or with what was wrong
fn ask_again(tabs: &Rc<Tabs>, typed: String, at_once: Option<String>) {
    show_address(tabs, typed, None, at_once.is_some());
}

fn show_address(tabs: &Rc<Tabs>, was: String, wrong: Option<String>, at_once: bool) {
    let (tabs, dialogs) = (tabs.clone(), tabs.dialogs);
    dialogs.show("Connect to a server", 460.0, move || {
        let typed = signal(was.clone());
        let failed = signal(wrong.clone());
        let looking = signal(false);
        // Until this dialog goes
        let wanted = Rc::new(Cell::new(true));
        let gone = wanted.clone();
        cleanup(move || gone.set(false));
        let of = tabs.clone();
        let look = Rc::new(move || {
            let address = typed.get_untracked().trim().to_owned();
            if address.is_empty() || looking.get_untracked() {
                return;
            }
            if is_in(&of, &address) {
                let why = "You are already signed in there. Its libraries are in the list.";
                return failed.set(Some(why.to_owned()));
            }
            batch(|| {
                failed.set(None);
                looking.set(true);
            });
            let (tabs, wanted) = (of.clone(), wanted.clone());
            of.shelf.spawn(async move {
                let page = here::find(address.clone()).await;
                if !wanted.get() {
                    return;
                }
                match page {
                    Ok(page) => show_wait(&tabs, page, address),
                    Err(error) => batch(|| {
                        failed.set(Some(not_found(&error)));
                        looking.set(false);
                    }),
                }
            });
        });
        if at_once {
            look();
        }
        let entered = look.clone();
        let field = input()
            .value(move || typed.get())
            .on_change(move |text: &str| {
                batch(|| {
                    typed.set(text.to_owned());
                    failed.set(None);
                });
            })
            .on_submit(move |_: &str| entered())
            .auto_focus(true)
            .placeholder("club.example.org")
            .test_id("server")
            .label("Address of the server")
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(RADIUS))
            .bg(look::SUNKEN)
            .font_family(FONT)
            .text_size(px(13.0))
            .text_color(INK);
        let says = move || match failed.get() {
            Some(why) => why,
            None => "You sign in from your browser. The app never sees your password.".to_owned(),
        };
        let connect = button("Connect", true, move || look());
        view()
            .px(px(20.0))
            .pb(px(18.0))
            .gap(px(10.0))
            .child(small("Address, or the invitation you were sent"))
            .child(field)
            .child(small(move || SharedString::from(says())).style_when(
                move || failed.with(Option::is_some),
                |s| s.text_color(look::ERROR),
            ))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .mt(px(4.0))
                    .child(
                        small("Connecting…")
                            .flex_1()
                            .style_when(move || !looking.get(), |s| s.hidden()),
                    )
                    .child(button("Cancel", false, move || dialogs.close()))
                    .child(connect.disabled(move || {
                        looking.get() || typed.with(|typed| typed.trim().is_empty())
                    })),
            )
    });
}

const PAGE_IS_OPEN: &str = if cfg!(target_arch = "wasm32") {
    "The page of {host} is open in another tab. Sign in there and come back, your libraries open by \
     themselves."
} else {
    "The page of {host} is open in your browser. Sign in there and come back, your libraries open by \
     themselves."
};

/// The page of the server is open in the browser, whose answer is waited for
fn show_wait(tabs: &Rc<Tabs>, signing_in: SigningIn, typed: String) {
    let (host, page) = (signing_in.host(), signing_in.page().to_owned());
    let title = format!("Sign in to {host}");
    // A browser may refuse to open it
    let opened = signal(true);
    let open = move |page: &str| {
        let answer = open_url(page.to_owned());
        drop(spawn(async move { opened.set(answer.await) }));
    };
    open(&page);
    let signing_in = Rc::new(RefCell::new(Some(signing_in)));
    let (tabs, dialogs) = (tabs.clone(), tabs.dialogs);
    dialogs.show(title, 460.0, move || {
        let waits = Arc::new(AtomicBool::new(true));
        let gone = waits.clone();
        cleanup(move || gone.store(false, Ordering::Relaxed));
        if let Some(signing_in) = signing_in.take() {
            let (of, typed) = (tabs.clone(), typed.clone());
            tabs.shelf.spawn(async move {
                wait(&of, signing_in, waits, typed).await;
            });
        }
        let page = page.clone();
        view()
            .px(px(20.0))
            .pb(px(18.0))
            .gap(px(12.0))
            .child(text(PAGE_IS_OPEN.replace("{host}", &host)).text_color(look::ink_2()))
            .child(small(move || match opened.get() {
                true => "Waiting for the browser…",
                false => "The page didn't open by itself: use the button.",
            }))
            .child(
                view()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.0))
                    .child(button("Cancel", false, move || dialogs.close()))
                    .child(button("Open the page again", false, move || open(&page))),
            )
    });
}

pub fn open_page(page: &str) {
    drop(open_url(page.to_owned()));
}

async fn wait(tabs: &Rc<Tabs>, signing_in: SigningIn, waits: Arc<AtomicBool>, typed: String) {
    let go_on = waits.clone();
    let tokens = Tokens::here();
    let signed_in = work(async move {
        let remote = here::answer(signing_in, || go_on.load(Ordering::Relaxed)).await?;
        if !go_on.load(Ordering::Relaxed) {
            // Given up meanwhile: this device isn't let in for nothing
            let _ = remote.sign_out().await;
            return Err(LibraryError::Stopped);
        }
        let offered = remote.libraries().await?;
        let called = name_of(&remote).await;
        let token = remote.token().unwrap_or_default();
        let kept = tokens.save(&name(remote.address()), token);
        Ok((remote, called, offered, kept.err()))
    });
    let signed_in = signed_in.await;
    if !waits.load(Ordering::Relaxed) {
        if let Ok((remote, ..)) = signed_in {
            let _ = give_back(remote).await;
        }
        return;
    }
    let (remote, called, offered, not_kept) = match signed_in {
        Ok(signed_in) => signed_in,
        Err(error) => {
            let why = match error {
                LibraryError::Stopped => "It wasn't signed in.".to_owned(),
                error => not_found(&error),
            };
            return show_address(tabs, typed, Some(why), false);
        }
    };
    tabs.dialogs.close();
    if let Some(why) = not_kept {
        let says = ("You will have to sign in again at the next start", why);
        tabs.opening.fail(says);
    }
    signed(tabs, remote, called, offered).await;
}

/// This device is let in: the library that asked opens again, else a new one
async fn signed(tabs: &Rc<Tabs>, remote: Remote, called: Option<String>, offered: Offered) {
    let address = remote.address().to_owned();
    let there = |id: &str| offered.libraries.iter().any(|one| one.info.id == id);
    // Another account may not have them all
    let gone: Vec<PathBuf> = tabs.libraries.of_server(&address);
    let gone = gone.into_iter().filter(|path| {
        let place = tabs.libraries.place(path).and_then(|place| place.on);
        place.is_some_and(|on| !there(&on.id))
    });
    let gone: Vec<PathBuf> = gone.collect();
    // The other account may not see what this one saw
    let servers = tabs.libraries.servers.get_untracked();
    let before = servers.iter().find(|server| server.address == address);
    if before.is_some_and(|before| before.account != offered.account) {
        tabs.libraries
            .of_server(&address)
            .iter()
            .for_each(|path| tabs.shelf.sign_out(path));
        let _ = erase(&address).await;
    }
    known().insert(&remote);
    let many = offered.libraries.len();
    let first = take(tabs, &remote, called, offered);
    let current = tabs.libraries.current.get_untracked();
    let was_here = tabs
        .libraries
        .shown_on()
        .is_some_and(|on| on.server == address);
    let is_gone = gone.contains(&current);
    libraries::take_off(tabs, &gone);
    let title = format!("Signed in to {}", tabs.libraries.called(&address));
    match first {
        Some(_) if was_here && !is_gone => libraries::again(tabs, false),
        Some(first) => libraries::switch(tabs, &first),
        None => {}
    }
    let says = match many {
        0 => "No library is shared with you yet. It shows up by itself.".to_owned(),
        1 => "1 library".to_owned(),
        many => format!("{many} libraries"),
    };
    tabs.opening.say((title, says), More::Nothing);
}

async fn give_back(remote: Remote) -> Result<(), LibraryError> {
    let (tokens, of) = (Tokens::here(), name(remote.address()));
    let _ = aside(move || tokens.remove(&of)).await;
    work(async move { remote.sign_out().await }).await
}

/// Signs this computer out of a server, and erases what was kept of it. Its libraries stay in the
/// list, unless the server is removed.
pub fn sign_out(tabs: &Rc<Tabs>, address: &str, remove: bool) {
    #[cfg(target_arch = "wasm32")]
    if tabs.libraries.served {
        return leave(tabs);
    }
    let known = known().remove(address);
    let paths = tabs.libraries.of_server(address);
    for path in &paths {
        libraries::close_tabs(tabs, path);
        tabs.shelf.sign_out(path);
    }
    let servers = tabs.libraries.servers;
    let host = untracked(|| tabs.libraries.called(address));
    if remove {
        libraries::take_off(tabs, &paths);
        servers.update(|servers| servers.retain(|server| server.address != address));
    } else {
        servers.update(|servers| {
            if let Some(server) = servers.iter_mut().find(|server| server.address == address) {
                server.is_out = true;
            }
        });
    }
    let title = match remove {
        true => format!("{host} removed"),
        false => format!("Signed out of {host}"),
    };
    let says = Says::from(title).tone(Tone::Gone);
    tabs.opening.say(says, More::Nothing);
    let (of, address) = (tabs.clone(), address.to_owned());
    tabs.shelf.spawn(async move {
        // Here first, whatever the server says
        if let Err(why) = erase(&address).await {
            let title = "What was kept on this computer isn't erased";
            of.opening.fail((title, why));
        }
        let remote = match known {
            Some(remote) => Ok(remote),
            None => remote_kept(&address).await,
        };
        if let Ok(remote) = remote {
            let _ = give_back(remote).await;
        }
        // An answer may have come meanwhile
        let _ = erase(&address).await;
    });
}

/// Signs the browser out of the server that gave the page, which then asks who comes in
#[cfg(target_arch = "wasm32")]
fn leave(tabs: &Rc<Tabs>) {
    let of = tabs.clone();
    tabs.shelf.spawn(async move {
        match here::leave().await {
            Ok(()) => here::load_again(),
            Err(why) => of.opening.fail(("You are still signed in", why)),
        }
    });
}

/// Erases what is kept of the libraries of a server
async fn erase(address: &str) -> Result<(), String> {
    match folder_of(address) {
        Some(folder) => clear(folder).await,
        None => Ok(()),
    }
}

/// The same, without it being signed in to again
async fn remote_kept(address: &str) -> Result<Remote, LibraryError> {
    let kept = remote(address).await;
    known().remove(address);
    kept
}

/// Erases what is kept in a folder. A library that is open keeps what it shows next.
pub async fn clear(folder: PathBuf) -> Result<(), String> {
    aside(move || cache::erase(&folder).map_err(|error| error.to_string())).await
}

/// The bytes kept of a library
#[cfg(not(target_arch = "wasm32"))]
pub async fn size(path: PathBuf) -> u64 {
    let size = aside(move || Ok(cache::size(&path))).await;
    size.unwrap_or_default()
}
