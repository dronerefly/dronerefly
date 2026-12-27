//! Signing in through the browser: the app opens a page of the service, and waits on an address of
//! this computer for the code that gives its token. It never sees the password.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};
use dronerefly_library::{wire, LibraryError};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;

use crate::{read, Remote, Result};

/// For the time to find one's password
const LONGEST: Duration = Duration::from_secs(10 * 60);

/// A page to open in the browser, and the wait for its answer
pub struct SigningIn {
    remote: Remote,
    listener: TcpListener,
    page: Url,
    token: Url,
    redirect: String,
    verifier: String,
    state: String,
}

#[derive(Deserialize)]
struct Token {
    access_token: String,
}

impl Remote {
    /// Prepares the page where this device, called so, is let in: by way of the invitation, when
    /// there is one from [`Remote::find`]
    pub async fn sign_in(&self, device: &str, invitation: Option<&str>) -> Result<SigningIn> {
        let oauth = self.service().await?.oauth;
        let oauth = oauth.ok_or(LibraryError::Unsupported)?;
        let (mut page, token) = (self.own(&oauth.authorize)?, self.own(&oauth.token)?);
        let here = |error: std::io::Error| LibraryError::Other(error.to_string());
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(here)?;
        listener.set_nonblocking(true).map_err(here)?;
        let port = listener.local_addr().map_err(here)?.port();
        let redirect = format!("http://127.0.0.1:{port}/");
        let (verifier, state) = (random()?, random()?);
        let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
        page.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", wire::CLIENT),
            ("redirect_uri", &redirect),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &state),
            ("device", device),
        ]);
        if let Some(invitation) = invitation {
            let next = format!("{}?{}", page.path(), page.query().unwrap_or_default());
            page = self.own(invitation)?;
            page.query_pairs_mut().append_pair("next", &next);
        }
        Ok(SigningIn {
            remote: self.with_token(None),
            listener,
            page,
            token,
            redirect,
            verifier,
            state,
        })
    }
}

impl SigningIn {
    /// The service as people call it
    pub fn host(&self) -> String {
        self.remote.host()
    }

    /// To open in the browser
    pub fn page(&self) -> &str {
        self.page.as_str()
    }

    /// Waits for the answer of the browser, and gives the service with its token.
    /// [`LibraryError::Stopped`] when the user said no, when `go_on` does, or after 10 minutes.
    pub async fn wait(self, go_on: impl Fn() -> bool) -> Result<Remote> {
        let start = Instant::now();
        while go_on() && start.elapsed() < LONGEST {
            let browser = match self.listener.accept() {
                Ok((browser, _)) => browser,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                // The browser gave up
                Err(_) => continue,
            };
            let Some(asked) = asked(&browser) else {
                continue;
            };
            // Something else of this computer, or the icon of the page
            if asked.get("state") != Some(&self.state) {
                tell(&browser, "404 Not Found", "Nothing here.");
                continue;
            }
            let Some(code) = asked.get("code") else {
                tell(
                    &browser,
                    "200 OK",
                    "DroneRefly wasn't signed in. You can close this page.",
                );
                return Err(LibraryError::Stopped);
            };
            let token = self.token(code).await;
            let (status, text) = match &token {
                Ok(_) => (
                    "200 OK",
                    "DroneRefly is signed in. You can close this page.",
                ),
                Err(_) => ("502 Bad Gateway", "It didn't work. DroneRefly tells why."),
            };
            tell(&browser, status, text);
            return token.map(|token| self.remote.with_token(Some(token)));
        }
        Err(LibraryError::Stopped)
    }

    async fn token(&self, code: &str) -> Result<String> {
        let form = [
            ("grant_type", "authorization_code"),
            ("client_id", wire::CLIENT),
            ("code", code),
            ("code_verifier", &self.verifier),
            ("redirect_uri", &self.redirect),
        ];
        let answer = self.remote.post_form(self.token.clone(), &form).await?;
        Ok(read::<Token>(&answer)?.access_token)
    }
}

fn random() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|error| LibraryError::Other(error.to_string()))?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

/// What the browser asks at the address of the wait, or none for a connection it opened for nothing
fn asked(mut browser: &TcpStream) -> Option<wire::Asked> {
    browser.set_nonblocking(false).ok()?;
    browser
        .set_read_timeout(Some(Duration::from_secs(1)))
        .ok()?;
    let mut request = Vec::new();
    let mut part = [0; 1024];
    while !request.windows(2).any(|end| end == b"\r\n") {
        let read = browser.read(&mut part).ok().filter(|read| *read > 0)?;
        request.extend_from_slice(&part[..read]);
        if request.len() > 8192 {
            return None;
        }
    }
    let line = String::from_utf8_lossy(&request);
    let path = line.lines().next()?.strip_prefix("GET ")?;
    let (path, _) = path.split_once(' ')?;
    Some(wire::Asked::of(path.strip_prefix("/?").unwrap_or_default()))
}

fn tell(mut browser: &TcpStream, status: &str, text: &str) {
    let page = format!(
        "<!DOCTYPE html><html lang=\"en\"><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\">\
         <meta name=\"color-scheme\" content=\"light dark\"><title>DroneRefly</title>\
         <p style=\"font: 18px system-ui; margin: 20vh auto; max-width: 30em; padding: 0 1em\">\
         {text}</p></html>"
    );
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        page.len()
    );
    // Signed in or not, it is the same without this page
    let _ = browser.write_all((head + &page).as_bytes());
}
