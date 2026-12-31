//! An app signs in through the browser: an authorization code with PKCE (RFC 7636), given back to the
//! app on its own computer (RFC 8252) or to a web app: that of this server, ours, or one of the
//! settings. The app never sees the password.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use dronerefly_library::wire::{Asked, CLIENT};
use serde_json::json;
use url::{Host, Position, Url};

use crate::answer::{self, Failure};
use crate::api::blocking;
use crate::caller::{own_origin, refused};
use crate::{secret, Server};

pub const AUTHORIZE: &str = "/oauth/authorize";
pub const TOKEN: &str = "/oauth/token";
pub const REVOKE: &str = "/oauth/revoke";

/// Our web app, that every server lets in once its user says yes
const WEB_APP: &str = "https://app.dronerefly.com";

/// For the time an app takes to ask for its token
const CODE_LASTS: Duration = Duration::from_secs(60);

/// What an app asks when it opens the browser
#[derive(Debug, Clone)]
pub struct Request {
    pub redirect: Url,
    pub challenge: String,
    pub state: Option<String>,
    /// As the app calls it
    pub device: String,
}

impl Request {
    /// Reads what is asked. An error is for the page: an address that isn't known is never followed.
    pub fn read(
        asked: &Asked,
        headers: &HeaderMap,
        web_apps: &[String],
    ) -> Result<Request, &'static str> {
        let redirect = asked
            .get("redirect_uri")
            .and_then(|uri| Url::parse(uri).ok());
        let redirect = redirect.filter(|uri| is_known(uri, headers, web_apps));
        let redirect = redirect.ok_or("This app isn't allowed to sign in to this server.")?;
        let is = |name, value| asked.get(name) == Some(value);
        let challenge = asked.get("code_challenge").unwrap_or_default();
        if !is("response_type", "code")
            || !is("client_id", CLIENT)
            || !is("code_challenge_method", "S256")
            || challenge.len() != 43
        {
            return Err(
                "This app isn't compatible with this server. Update the app or the server.",
            );
        }
        let device: String = asked
            .get("device")
            .unwrap_or_default()
            .chars()
            .take(80)
            .collect();
        Ok(Request {
            device: match is_here(&redirect) {
                // A name of its choice would pass for another
                false => format!("Web app at {}", redirect.origin().ascii_serialization()),
                _ if device.trim().is_empty() => "DroneRefly".into(),
                _ => device,
            },
            redirect,
            challenge: challenge.to_owned(),
            state: asked.get("state").map(str::to_owned),
        })
    }

    /// Where the browser goes back, with the code or an error
    pub fn answer(&self, name: &str, value: &str) -> String {
        let mut url = self.redirect.clone();
        url.query_pairs_mut().append_pair(name, value);
        if let Some(state) = &self.state {
            url.query_pairs_mut().append_pair("state", state);
        }
        url.into()
    }

    /// The origin it goes back to
    pub fn origin(&self) -> String {
        self.redirect.origin().ascii_serialization()
    }
}

/// This computer, whatever the port
fn is_here(uri: &Url) -> bool {
    uri.scheme() == "http"
        && match uri.host() {
            Some(Host::Ipv4(ip)) => ip == Ipv4Addr::LOCALHOST,
            Some(Host::Ipv6(ip)) => ip == Ipv6Addr::LOCALHOST,
            // Browsers never ask the network for it
            Some(Host::Domain(name)) => name == "localhost",
            None => false,
        }
}

/// The address the browser asks this server at. A form tells whether it is by HTTPS, which only a
/// proxy in front knows: a code isn't sent back without it.
fn is_ours(uri: &Url, headers: &HeaderMap) -> bool {
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok());
    let at = &uri[Position::BeforeHost..Position::AfterPort];
    matches!(uri.scheme(), "http" | "https")
        && host.is_some_and(|host| host.eq_ignore_ascii_case(at))
        && own_origin(headers).is_none_or(|own| own == uri.origin().ascii_serialization())
}

/// This computer, or a web app: that of this server, ours, or one of the settings
fn is_known(uri: &Url, headers: &HeaderMap, web_apps: &[String]) -> bool {
    let plain = uri.username().is_empty() && uri.password().is_none() && uri.fragment().is_none();
    let origin = uri.origin().ascii_serialization();
    let app = uri.scheme() == "https"
        && web_apps
            .iter()
            .map(String::as_str)
            .chain([WEB_APP])
            .any(|app| app.trim_end_matches('/') == origin);
    plain && (is_here(uri) || is_ours(uri, headers) || app)
}

struct Grant {
    account: String,
    device: String,
    redirect: String,
    challenge: String,
    until: Instant,
}

/// The codes given and not used yet, by their hash
#[derive(Default)]
pub struct Grants(Mutex<HashMap<String, Grant>>);

impl Grants {
    /// The code of an account that said yes
    pub fn give(&self, account: &str, request: &Request) -> String {
        let code = secret::token();
        let now = Instant::now();
        let mut grants = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        grants.retain(|_, grant| grant.until > now);
        grants.insert(
            secret::hash(&code),
            Grant {
                account: account.to_owned(),
                device: request.device.clone(),
                redirect: request.redirect.to_string(),
                challenge: request.challenge.clone(),
                until: now + CODE_LASTS,
            },
        );
        code
    }

    /// The account and the device of a code. Whatever comes with it, it works once.
    fn take(&self, code: &str, verifier: &str, redirect: &str) -> Option<(String, String)> {
        let mut grants = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let grant = grants.remove(&secret::hash(code))?;
        let redirect = Url::parse(redirect).ok()?;
        let right = grant.until > Instant::now()
            && grant.redirect == redirect.as_str()
            && secret::answers(verifier, &grant.challenge);
        right.then_some((grant.account, grant.device))
    }
}

fn form(body: &Bytes) -> Asked {
    Asked::of(&String::from_utf8_lossy(body))
}

/// Gives its token to an app that has a code
pub async fn token(State(server): State<Arc<Server>>, body: Bytes) -> Result<Response, Failure> {
    let asked = form(&body);
    if asked.get("grant_type") != Some("authorization_code") {
        return Ok(wrong("unsupported_grant_type"));
    }
    let get = |name| asked.get(name).unwrap_or_default();
    let grant = (server.grants).take(get("code"), get("code_verifier"), get("redirect_uri"));
    let Some((account, device)) = grant else {
        return Ok(wrong("invalid_grant"));
    };
    let token = blocking(move || server.accounts.sign_in(&account, &device).map_err(refused));
    let token = json!({ "access_token": token.await?, "token_type": "Bearer" });
    Ok(unkept(answer::json(StatusCode::OK, &token)))
}

fn wrong(error: &str) -> Response {
    let error = json!({ "error": error });
    unkept(answer::json(StatusCode::BAD_REQUEST, &error))
}

fn unkept(response: Response) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], response).into_response()
}

/// Signs out the device of a token. One that isn't known is signed out already.
pub async fn revoke(State(server): State<Arc<Server>>, body: Bytes) -> Result<StatusCode, Failure> {
    let token = form(&body).get("token").unwrap_or_default().to_owned();
    let done = blocking(move || {
        let known = server.accounts.of_token(&token).map_err(refused)?;
        match known {
            Some((account, key)) => server.accounts.sign_out(&account.id, &key).map_err(refused),
            None => Ok(()),
        }
    });
    done.await?;
    Ok(StatusCode::OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_goes_back_only_where_it_may() {
        let apps = ["https://app.example.com/".to_owned()];
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "flights.example.org".parse().unwrap());
        let asked = headers.clone();
        headers.insert(
            header::ORIGIN,
            "https://flights.example.org".parse().unwrap(),
        );
        let is = |uri: &str, headers| is_known(&Url::parse(uri).unwrap(), headers, &apps);
        // The page is asked for without telling how, its form tells it
        let known = |uri: &str| is(uri, &asked) && is(uri, &headers);
        assert!(is("http://flights.example.org/", &asked));
        assert!(!is("http://flights.example.org/", &headers));
        for uri in [
            "http://127.0.0.1:49152/",
            "http://127.0.0.1/signed-in",
            "http://[::1]:8000/",
            "http://localhost:8080/signed-in.html",
            "https://app.example.com/library",
            "https://app.dronerefly.com/signed-in.html",
            "https://flights.example.org/signed-in.html",
        ] {
            assert!(known(uri), "{uri}");
        }
        for uri in [
            "http://127.0.0.1.example.com/",
            "http://127.0.0.1@example.com/",
            "http://example.com@127.0.0.1/",
            "http://localhost.example.com/",
            "https://localhost/",
            "https://127.0.0.1/",
            "http://192.168.1.4/",
            "http://app.example.com/",
            "https://app.example.com:444/",
            "https://app.example.com.evil.com/",
            "https://app.example.com/#a",
            "http://app.dronerefly.com/",
            "https://app.dronerefly.com.evil.com/",
            "https://flights.example.org:444/",
            "https://flights.example.org.evil.com/",
            "https://flights.example.org@evil.com/",
            "javascript:alert(1)",
        ] {
            assert!(!known(uri), "{uri}");
        }
    }
}
