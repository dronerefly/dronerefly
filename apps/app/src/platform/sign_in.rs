//! Signing in to a server from the web app: its page opens in another tab, for this one to keep its
//! flights, and comes back to `assets/signed-in.html`, which passes on what the server said.

use std::cell::RefCell;
use std::rc::Rc;

use dronerefly_library::{wire::Asked, LibraryError};
use dronerefly_library_remote::{Remote, SigningIn, LONGEST};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use web_time::Instant;

use super::files::{page, pause};

/// Between the tabs of this address. The same in the page.
const CHANNEL: &str = "dronerefly-signed-in";
/// What the page is told when its answer was waited for
const TAKEN: &str = "taken";

/// Whether the browser lets this page ask something of a server: by HTTPS only when it came so, but
/// for a server on this computer
pub fn may_reach(server: &Remote) -> bool {
    let host = server.host();
    let host = host.rsplit_once(':').map_or(&*host, |(host, _)| host);
    server.is_encrypted()
        || matches!(host, "localhost" | "127.0.0.1" | "[::1]")
        || host.ends_with(".localhost")
        || page().is_some_and(|page| page.protocol() == "http:")
}

/// The page beside the app where a server sends the browser back
pub fn comes_back_to() -> Result<String, LibraryError> {
    let page =
        page().and_then(|page| web_sys::Url::new_with_base("signed-in.html", &page.href()).ok());
    let page = page.ok_or_else(|| LibraryError::Other("this page has no address".into()))?;
    Ok(page.href())
}

/// Opens a page in another tab. False when the browser didn't let it.
pub fn open(page: &str) -> bool {
    let window = web_sys::window();
    let opened = window.and_then(|window| window.open_with_url(page).ok()?);
    // It could send this tab elsewhere
    if let Some(opened) = &opened {
        let _ = opened.set_opener(&JsValue::NULL);
    }
    opened.is_some()
}

/// Waits for what the browser comes back with, and gives the server with its token
pub async fn wait(
    signing_in: &SigningIn,
    go_on: impl Fn() -> bool,
) -> Result<Remote, LibraryError> {
    let failed = |_| LibraryError::Other("this browser can't sign in to a server".into());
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
        let all = std::mem::take(&mut *said.borrow_mut());
        let mut all = all
            .iter()
            .map(|said| Asked::of(said.trim_start_matches('?')));
        // Another tab may be signing in too
        if let Some(asked) = all.find(|asked| signing_in.is_answered_by(asked)) {
            let _ = channel.post_message(&TAKEN.into());
            signed_in = signing_in.finish(&asked).await;
            break;
        }
        pause(200).await;
    }
    channel.set_onmessage(None);
    channel.close();
    signed_in
}
