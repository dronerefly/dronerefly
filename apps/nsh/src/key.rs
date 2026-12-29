//! The user's DJI App Key, which opens the encrypted logs: in the keychain of the system, else the
//! one of `DJI_API_KEY`, as for the command line.
//!
//! A debug build keeps it in a file of the app's folder that only the user can read: each build is
//! a new program, which macOS would ask the user to allow again.
//!
//! The key goes to DJI and nowhere else: never in a log nor in a message.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use dronerefly_flight_log::{
    BoxFuture, DjiApi, KeychainError, KeychainProvider, Keychains, KeychainsRequest, NoKeychains,
};
use nsh_core::element::blocking;
use nsh_core::prelude::*;

const SERVICE: &str = "com.dronerefly.next";
const NAME: &str = "dji-api-key";
const URL: &str = "https://dev.dji.com/openapi/v1/flight-records/keychains";

/// Where the key is
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Keychain,
    Environment,
    DebugFile,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Key {
    value: String,
    pub place: Place,
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never the value
        f.debug_struct("Key").field("place", &self.place).finish()
    }
}

impl Key {
    /// Its two ends, to know it by
    pub fn ends(&self) -> String {
        let letters: Vec<char> = self.value.chars().collect();
        if letters.len() < 12 {
            return "…".to_owned();
        }
        let (first, last) = (&letters[..4], &letters[letters.len() - 4..]);
        first.iter().chain(&['…']).chain(last).collect()
    }
}

/// The key as the settings show it
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Held(pub Option<Key>);

/// Where the key typed is: the app's, as the window it is typed in may close meanwhile
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Entry {
    #[default]
    Typed,
    Asking,
    Refused(String),
}

/// Why a key opens nothing
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    Refused,
    Unreachable,
    /// The status it answered with
    Answered(u16),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Trouble::Refused => f.write_str("DJI refuses this key"),
            Trouble::Unreachable => f.write_str("DJI can't be reached"),
            Trouble::Answered(status) => write!(f, "DJI answered {status}"),
        }
    }
}

/// What was wrong with the key the last time DJI was asked
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Last(Option<Trouble>);

pub fn trouble() -> Option<Trouble> {
    global::<Last>().get().0
}

/// Shows what DJI answered since, which another thread was told
pub fn settle() {
    let now = Last(provider().last());
    let shown = global::<Last>();
    if shown.get_untracked() != now {
        shown.set(now);
    }
}

/// A key, and what became of it: an answer about the one before says nothing of the next
struct Asked {
    api: DjiApi,
    key: String,
    last: Mutex<Option<Trouble>>,
}

/// Asks DJI with the key the user has at that moment. Its clones have the same one.
#[derive(Clone, Default)]
pub struct WithKey(Arc<Mutex<Option<Arc<Asked>>>>);

impl WithKey {
    fn set(&self, asked: Option<Asked>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = asked.map(Arc::new);
    }

    fn asked(&self) -> Option<Arc<Asked>> {
        let lock = self.0.lock();
        lock.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn last(&self) -> Option<Trouble> {
        let asked = self.asked()?;
        *asked.last.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl KeychainProvider for WithKey {
    fn fetch<'a>(
        &'a self,
        requests: &'a [KeychainsRequest],
    ) -> BoxFuture<'a, Result<Keychains, KeychainError>> {
        let asked = self.asked();
        Box::pin(async move {
            let Some(asked) = asked else {
                return NoKeychains.fetch(requests).await;
            };
            let fetched = asked.api.fetch(requests).await;
            // Whether it is the key or this log
            let trouble = match fetched {
                Ok(_) => None,
                Err(_) => check(&asked.key).err(),
            };
            *asked.last.lock().unwrap_or_else(PoisonError::into_inner) = trouble;
            fetched
        })
    }
}

/// What asks for the keychains, for the whole app
pub fn provider() -> WithKey {
    untracked(|| global::<WithKey>().get())
}

pub fn is_set() -> bool {
    global::<Held>().with(|held| held.0.is_some())
}

fn hold(key: Option<Key>) {
    let asked = key.as_ref().map(|key| {
        let api = DjiApi::new(&key.value);
        Asked {
            api: match cfg!(test) {
                // Where nobody answers
                true => api.with_endpoint("http://127.0.0.1:9"),
                false => api,
            },
            key: key.value.clone(),
            last: Mutex::default(),
        }
    });
    provider().set(asked);
    settle();
    global::<Held>().set(Held(key));
}

fn clean(typed: &str) -> Option<String> {
    let key = typed.trim();
    (!key.is_empty()).then(|| key.to_owned())
}

fn from_environment() -> Option<Key> {
    // The tests ask DJI for nothing
    let value = std::env::var("DJI_API_KEY").ok().filter(|_| !cfg!(test))?;
    Some(Key {
        value: clean(&value)?,
        place: Place::Environment,
    })
}

/// Takes the key kept. A locked keychain asks the user, and this waits.
pub async fn load() -> Result<(), String> {
    let kept = match data_dir() {
        Some(data) => aside(move || store::load(&data)).await,
        None => Ok(None),
    };
    let (key, failed) = match kept {
        Ok(key) => (key, None),
        Err(why) => (None, Some(why)),
    };
    let key = key.or_else(from_environment);
    let failed = failed.filter(|_| key.is_none());
    hold(key);
    failed.map_or(Ok(()), Err)
}

/// Keeps a key once DJI accepts it, else tells why it isn't kept
pub async fn save(typed: String) -> Result<(), String> {
    let Some(value) = clean(&typed) else {
        return Err("Paste your App Key first.".to_owned());
    };
    let data = data_dir().ok_or("There is no folder to keep it in.")?;
    let key = aside(move || {
        check(&value).map_err(|trouble| match trouble {
            Trouble::Refused => REFUSED.to_owned(),
            other => format!("{other}. The key isn't saved, try again later."),
        })?;
        let place = store::save(&data, &value)?;
        Ok(Key { value, place })
    });
    hold(Some(key.await?));
    Ok(())
}

pub async fn remove() -> Result<(), String> {
    if let Some(data) = data_dir() {
        aside(move || store::remove(&data)).await?;
    }
    hold(from_environment());
    Ok(())
}

async fn aside<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let done = blocking(work).await;
    done.unwrap_or_else(|_| Err("It stopped before the end. Try again.".to_owned()))
}

pub const REFUSED: &str = "DJI refuses this key. Copy the App Key of an app of the type Open API.";

/// Asks DJI for no keychains with a key: it looks at the key first, refuses a wrong one with a 403,
/// and answers an empty request with an error about it
#[cfg(not(test))]
fn check(key: &str) -> Result<(), Trouble> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .http_status_as_error(false)
        .build()
        .into();
    let asked = agent
        .post(URL)
        .header("Content-Type", "application/json")
        .header("Api-Key", key)
        .send("{}");
    let mut answer = asked.map_err(|_| Trouble::Unreachable)?;
    let status = answer.status().as_u16();
    let body = answer.body_mut().read_to_vec();
    let body = body.map_err(|_| Trouble::Unreachable)?;
    verdict(status, &body)
}

#[cfg(test)]
fn check(key: &str) -> Result<(), Trouble> {
    assert!(URL.starts_with("https://"));
    match key {
        "wrong" => verdict(403, br#"{"result":{"code":403}}"#),
        "offline" => Err(Trouble::Unreachable),
        _ => verdict(200, br#"{"result":{"code":2}}"#),
    }
}

/// A 403 refuses the key only with DJI's own answer: an empty one came before it looked at it
fn verdict(status: u16, body: &[u8]) -> Result<(), Trouble> {
    let answer = serde_json::from_slice::<serde_json::Value>(body).ok();
    let code = answer.and_then(|answer| answer["result"]["code"].as_u64());
    match (status, code) {
        (200, Some(_)) => Ok(()),
        (403, Some(403)) => Err(Trouble::Refused),
        _ => Err(Trouble::Answered(status)),
    }
}

/// Where the key is kept, by the kind of build
mod store {
    use super::*;

    pub fn load(data: &Path) -> Result<Option<Key>, String> {
        match cfg!(debug_assertions) {
            true => debug_file::load(data),
            false => keychain::load(),
        }
    }

    pub fn save(data: &Path, value: &str) -> Result<Place, String> {
        match cfg!(debug_assertions) {
            true => debug_file::save(data, value).map(|()| Place::DebugFile),
            false => keychain::save(value).map(|()| Place::Keychain),
        }
    }

    pub fn remove(data: &Path) -> Result<(), String> {
        match cfg!(debug_assertions) {
            true => debug_file::remove(data),
            false => keychain::remove(),
        }
    }
}

/// The file of a debug build
fn file(data: &Path) -> PathBuf {
    data.join(format!("{NAME}.debug"))
}

mod debug_file {
    use std::io::{ErrorKind, Write};

    use super::*;

    pub fn load(data: &Path) -> Result<Option<Key>, String> {
        match std::fs::read_to_string(file(data)) {
            Ok(value) => Ok(clean(&value).map(|value| Key {
                value,
                place: Place::DebugFile,
            })),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("The key can't be read: {error}.")),
        }
    }

    pub fn save(data: &Path, value: &str) -> Result<(), String> {
        let failed = |error| format!("The key can't be kept: {error}.");
        std::fs::create_dir_all(data).map_err(failed)?;
        // Anew, for the rights of the file to be ours
        remove(data)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let made = options.open(file(data));
        made.and_then(|mut file| file.write_all(value.as_bytes()))
            .map_err(failed)
    }

    pub fn remove(data: &Path) -> Result<(), String> {
        match std::fs::remove_file(file(data)) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                Err(format!("The key can't be removed: {error}."))
            }
            _ => Ok(()),
        }
    }
}

mod keychain {
    use super::*;

    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, NAME).map_err(told)
    }

    fn told(error: keyring::Error) -> String {
        format!("The keychain of this computer can't be used: {error}.")
    }

    pub fn load() -> Result<Option<Key>, String> {
        match entry()?.get_password() {
            Ok(value) => Ok(clean(&value).map(|value| Key {
                value,
                place: Place::Keychain,
            })),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(told(error)),
        }
    }

    pub fn save(value: &str) -> Result<(), String> {
        entry()?.set_password(value).map_err(told)
    }

    pub fn remove() -> Result<(), String> {
        match entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(told(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(value: &str) -> Key {
        Key {
            value: value.to_owned(),
            place: Place::DebugFile,
        }
    }

    #[test]
    fn a_key_shows_its_ends_only() {
        assert_eq!(key("abcdefghijklmnop").ends(), "abcd…mnop");
        assert_eq!(key("short").ends(), "…");
        assert!(!format!("{:?}", key("secret")).contains("secret"));
    }

    #[test]
    fn dji_refuses_a_wrong_key_with_its_own_answer() {
        let refused = br#"{"result":{"code":403,"msg":"invalid open_api app_key"}}"#;
        assert_eq!(verdict(403, refused), Err(Trouble::Refused));
        assert_eq!(verdict(200, br#"{"result":{"code":2}}"#), Ok(()));
        // Turned away before DJI looked at the key
        assert_eq!(verdict(403, b""), Err(Trouble::Answered(403)));
        assert_eq!(verdict(502, b"Bad Gateway"), Err(Trouble::Answered(502)));
    }

    #[test]
    fn a_kept_key_is_found_again_and_only_the_user_reads_it() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(debug_file::load(data.path()), Ok(None));
        debug_file::save(data.path(), "one").unwrap();
        debug_file::save(data.path(), "two").unwrap();
        assert_eq!(debug_file::load(data.path()).unwrap().unwrap().value, "two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(file(data.path())).unwrap();
            assert_eq!(mode.permissions().mode() & 0o777, 0o600);
        }
        debug_file::remove(data.path()).unwrap();
        assert_eq!(debug_file::load(data.path()), Ok(None));
    }
}
