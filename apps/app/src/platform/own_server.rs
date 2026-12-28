//! The server that gave the page of the app, when it is one of ours: it says so in the page, and the
//! browser is signed in to it by a cookie, that the page never sees.

use dronerefly_library_remote::Remote;

use super::files::page;

/// What the server writes in the page
const MARK: &str = "meta[name=dronerefly-server]";
/// Where its pages sign the browser out
const SIGN_OUT: &str = "/sign-out";

/// The server of the page, and its name
pub fn find() -> Option<(Remote, String)> {
    let document = web_sys::window()?.document()?;
    let mark = document.query_selector(MARK).ok()??;
    let base = mark.get_attribute("content")?;
    let address = web_sys::Url::new_with_base(&base, &page()?.href()).ok()?;
    let remote = Remote::of_the_page(&address.href()).ok()?;
    let name = mark.get_attribute("data-name")?;
    Some((remote, name))
}

/// Takes the cookie away. Gives why it couldn't.
pub async fn sign_out() -> Result<(), String> {
    let mut request = ehttp::Request::post(SIGN_OUT, Vec::new());
    request
        .headers
        .insert("Content-Type", "application/x-www-form-urlencoded");
    request.credentials = ehttp::Credentials::SameOrigin;
    match ehttp::fetch_async(request).await {
        Ok(answer) if answer.ok => Ok(()),
        Ok(answer) => Err(format!("it answered {}", answer.status)),
        Err(error) => Err(error),
    }
}

pub fn load_again() {
    if let Some(window) = web_sys::window() {
        let _ = window.location().reload();
    }
}
