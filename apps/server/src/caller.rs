//! Who makes a request: the account of its token, or of its cookie.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{FromRequestParts, Path};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, Method};
use dronerefly_library::LibraryError;
use dronerefly_library_local::StoredLibrary;

use crate::accounts::{Account, Refusal};
use crate::answer::Failure;
use crate::Server;

const COOKIE: &str = "dronerefly_session";

/// The longest a browser keeps one: the server ends the session well before when it isn't used
const COOKIE_AGE: u32 = 400 * 24 * 3600;

/// The token of the cookie of a browser
pub fn cookie(headers: &HeaderMap) -> Option<&str> {
    let cookies = headers.get_all(header::COOKIE).iter();
    let mut cookies = cookies
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='));
    let ours = cookies.find(|(name, _)| *name == COOKIE);
    ours.map(|(_, token)| token)
}

/// The header that gives its cookie to a browser, or takes it away
pub fn set_cookie(token: Option<&str>, origin: &str) -> String {
    let (token, age) = match token {
        Some(token) => (token, COOKIE_AGE),
        None => ("", 0),
    };
    let secure = match origin.starts_with("https://") {
        true => "; Secure",
        false => "",
    };
    format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={age}{secure}")
}

/// The address a page of ours was sent from, or none when it comes from another
pub fn own_origin(headers: &HeaderMap) -> Option<&str> {
    let origin = headers.get(header::ORIGIN)?.to_str().ok()?;
    let host = headers.get(header::HOST)?.to_str().ok()?;
    let (_, from) = origin.split_once("://")?;
    from.eq_ignore_ascii_case(host).then_some(origin)
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let token = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (kind, token) = token.split_once(' ')?;
    kind.eq_ignore_ascii_case("bearer").then_some(token.trim())
}

/// What the accounts refuse, as an error of the interface
pub fn refused(error: Refusal) -> LibraryError {
    match error {
        Refusal::Told(why) => LibraryError::Other(why),
        Refusal::Failed(why) => LibraryError::Unavailable(why),
    }
}

/// The account of a call
pub struct SignedIn(pub Account);

impl FromRequestParts<Arc<Server>> for SignedIn {
    type Rejection = Failure;

    async fn from_request_parts(
        parts: &mut Parts,
        server: &Arc<Server>,
    ) -> Result<Self, Self::Rejection> {
        let headers = &parts.headers;
        let token = bearer(headers).or_else(|| {
            // A cookie goes with what any page asks: only our own pages change something with it
            let reads = parts.method == Method::GET || parts.method == Method::HEAD;
            cookie(headers).filter(|_| reads || own_origin(headers).is_some())
        });
        let token = token.ok_or(LibraryError::SignedOut)?;
        let account = server.accounts.of_token(token).map_err(refused)?;
        let (account, _) = account.ok_or(LibraryError::SignedOut)?;
        Ok(SignedIn(account))
    }
}

/// The library of a call, as its account. One that isn't theirs is as one that isn't there.
pub struct Member(pub StoredLibrary);

impl FromRequestParts<Arc<Server>> for Member {
    type Rejection = Failure;

    async fn from_request_parts(
        parts: &mut Parts,
        server: &Arc<Server>,
    ) -> Result<Self, Self::Rejection> {
        let SignedIn(account) = SignedIn::from_request_parts(parts, server).await?;
        let path = Path::<BTreeMap<String, String>>::from_request_parts(parts, server).await;
        let path = path.map_err(|_| LibraryError::NoAccess)?;
        let id = path.get("library").ok_or(LibraryError::NoAccess)?;
        let role = server.accounts.role(id, &account.id).map_err(refused)?;
        let role = role.ok_or(LibraryError::NoAccess)?;
        let library = server.library(id);
        let library = library.ok_or_else(|| LibraryError::Unavailable(format!("library {id}")))?;
        Ok(Member(library.acting_as(account.with(role))))
    }
}
