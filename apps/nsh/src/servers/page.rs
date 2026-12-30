//! Servers from a page: their tokens are kept by the browser, for the pages of this address alone, and
//! what is seen of their libraries goes with the page. To sign in, the page of the server opens in
//! another tab, and comes back to `signed-in.html`, which passes on what the server said.
//!
//! The server that gave the page of the app says so in it. The browser is signed in to that one by a
//! cookie, which the page never sees.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use dronerefly_library::{LibraryError, wire::Asked};
use dronerefly_library_remote::{LONGEST, Remote, SigningIn};
use nsh_core::prelude::*;
use wasm_bindgen::{JsCast, closure::Closure};
use web_time::Instant;

use crate::worker::beside;

/// What the server writes in the page
const MARK: &str = "meta[name=dronerefly-server]";
/// Where its pages sign the browser out
const SIGN_OUT: &str = "/sign-out";
/// Between the tabs of this address. The same in `signed-in.html`.
const CHANNEL: &str = "dronerefly-signed-in";
/// What that page is told when its answer was waited for
const TAKEN: &str = "taken";

/// Where the tokens are kept
pub struct Tokens;

fn storage() -> Result<web_sys::Storage, String> {
    let storage = web_sys::window().and_then(|window| window.local_storage().ok()?);
    storage.ok_or_else(|| "This browser keeps nothing for this page.".to_owned())
}

impl Tokens {
    pub fn here() -> Tokens {
        Tokens
    }

    pub fn load(&self, name: &str) -> Result<Option<String>, String> {
        Ok(storage()?.get_item(name).ok().flatten())
    }

    pub fn save(&self, name: &str, token: &str) -> Result<(), String> {
        let saved = storage()?.set_item(name, token);
        saved.map_err(|_| "This browser has no room left for this page.".to_owned())
    }

    pub fn remove(&self, name: &str) -> Result<(), String> {
        // It only fails where nothing can be kept
        let _ = storage()?.remove_item(name);
        Ok(())
    }
}

/// Where what is seen of the libraries is kept, in the memory of the page
pub fn folder() -> Option<PathBuf> {
    Some("servers".into())
}

/// The page has one thread, and nothing here takes long
pub async fn aside<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    work()
}

/// What is kept in memory has its room made as it comes
pub fn trim() {}

/// Whether the browser lets this page ask something of a server: by HTTPS only when it came so, but
/// for a server on this computer
fn may_reach(server: &Remote) -> bool {
    let host = server.host();
    let host = host.rsplit_once(':').map_or(&*host, |(host, _)| host);
    let page = web_sys::window().and_then(|window| window.location().protocol().ok());
    server.is_encrypted()
        || matches!(host, "localhost" | "127.0.0.1" | "[::1]")
        || host.ends_with(".localhost")
        || page.as_deref() == Some("http:")
}

/// What came of an address: its page to sign in, or why there is none
pub async fn find(typed: String) -> Result<SigningIn, LibraryError> {
    let (remote, invitation) = Remote::find(&typed)?;
    if !may_reach(&remote) {
        let why = "from this page, a server must be reached by https";
        return Err(LibraryError::Other(why.to_owned()));
    }
    let back = beside("signed-in.html");
    let back = back.ok_or_else(|| LibraryError::Other("this page has no address".to_owned()))?;
    // The server names a web app by its address
    remote
        .sign_in("DroneRefly", invitation.as_deref(), back)
        .await
}

/// Waits for what the browser comes back with, and gives the server with its token
pub async fn answer(
    signing_in: SigningIn,
    go_on: impl Fn() -> bool,
) -> Result<Remote, LibraryError> {
    let failed = |_| LibraryError::Other("this browser can't sign in to a server".to_owned());
    let channel = web_sys::BroadcastChannel::new(CHANNEL).map_err(failed)?;
    let said: Rc<RefCell<Vec<String>>> = Rc::default();
    let hear = {
        let said = said.clone();
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            said.borrow_mut().extend(event.data().as_string());
        })
    };
    channel.set_onmessage(Some(hear.as_ref().unchecked_ref()));
    let start = Instant::now();
    let mut signed_in = Err(LibraryError::Stopped);
    while go_on() && start.elapsed() < LONGEST {
        let all = said.take();
        let mut all = all
            .iter()
            .map(|said| Asked::of(said.trim_start_matches('?')));
        // Another tab may be signing in too
        if let Some(asked) = all.find(|asked| signing_in.is_answered_by(asked)) {
            let _ = channel.post_message(&TAKEN.into());
            signed_in = signing_in.finish(&asked).await;
            break;
        }
        timer(Duration::from_millis(200)).await;
    }
    channel.set_onmessage(None);
    channel.close();
    signed_in
}

/// Each time the user comes back to the tab of the app
pub fn on_return(act: Rc<dyn Fn()>) {
    let document = web_sys::window().and_then(|window| window.document());
    let has_focus = move || {
        let document = document.as_ref();
        document.is_some_and(|document| document.has_focus().unwrap_or(false))
    };
    drop(spawn(async move {
        let mut before = has_focus();
        loop {
            timer(Duration::from_secs(1)).await;
            let now = has_focus();
            if now && !before {
                act();
            }
            before = now;
        }
    }));
}

/// The server that gave this page, and its name
pub fn of_the_page() -> Option<(Remote, String)> {
    let document = web_sys::window()?.document()?;
    let mark = document.query_selector(MARK).ok()??;
    let remote = Remote::of_the_page(&beside(&mark.get_attribute("content")?)?).ok()?;
    Some((remote, mark.get_attribute("data-name")?))
}

/// Takes away the cookie of the server that gave this page
pub async fn leave() -> Result<(), String> {
    let mut request = ehttp::Request::post(SIGN_OUT, Vec::new());
    request
        .headers
        .insert("Content-Type", "application/x-www-form-urlencoded");
    request.credentials = ehttp::Credentials::SameOrigin;
    match ehttp::fetch_async(request).await {
        Ok(answer) if answer.ok => Ok(()),
        Ok(answer) => Err(format!("The server answered {}.", answer.status)),
        Err(error) => Err(format!("{error}.")),
    }
}

/// The page again: its server asks to sign in first when the browser isn't any more
pub fn load_again() {
    if let Some(window) = web_sys::window() {
        let _ = window.location().reload();
    }
}
