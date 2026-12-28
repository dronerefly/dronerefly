//! Where the user's DJI API key is kept: the system keychain, else `DJI_API_KEY` is read, as the
//! CLI does. On the desktop only: the web app asks no key, its server has one.
//!
//! A debug build keeps it in a file only the user can read instead: each build is a new binary,
//! which macOS's keychain would ask the user to allow again on every run.
//!
//! The key goes from here to the session's keychain provider, and to DJI to check it before it
//! is kept, nowhere else: never in a command, a log or a message.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use dronerefly_flight_log::KeychainProvider;
#[cfg(not(target_arch = "wasm32"))]
use dronerefly_flight_log::NoKeychains;
#[cfg(target_arch = "wasm32")]
use dronerefly_flight_log::{BoxFuture, DjiApi, KeychainError, Keychains, KeychainsRequest};

/// Where the keys of a log are asked for. The DJI API refuses the pages of other sites: the web
/// build asks its own server, which forwards with its key (`cloudflare/worker.js`).
#[cfg(not(target_arch = "wasm32"))]
pub const ENDPOINT: &str = "https://dev.dji.com/openapi/v1/flight-records/keychains";
#[cfg(target_arch = "wasm32")]
pub const ENDPOINT: &str = "/dji-api/keychains";

/// Whether the user gives the key: on the desktop. On the web, the server at [`ENDPOINT`] has it.
pub const OWN: bool = cfg!(not(target_arch = "wasm32"));

/// What gives the keys of the logs before the user's key is read: nothing, or the server
pub fn first_keychains() -> Arc<dyn KeychainProvider> {
    #[cfg(not(target_arch = "wasm32"))]
    return Arc::new(NoKeychains);
    // The server adds the key
    #[cfg(target_arch = "wasm32")]
    Arc::new(Once(DjiApi::new("").with_endpoint(ENDPOINT)))
}

/// Asks for the keychains of a log once in a tab: they are kept in it until it is closed, for a page
/// loaded again not to ask for those of all its logs
#[cfg(target_arch = "wasm32")]
struct Once(DjiApi);

#[cfg(target_arch = "wasm32")]
impl KeychainProvider for Once {
    fn fetch<'a>(
        &'a self,
        requests: &'a [KeychainsRequest],
    ) -> BoxFuture<'a, Result<Keychains, KeychainError>> {
        Box::pin(async move {
            let storage = web_sys::window().and_then(|window| window.session_storage().ok()?);
            let asked = requests.first().and_then(|r| serde_json::to_vec(r).ok());
            let name = asked.map(|asked| {
                let id = dronerefly_flight_log::log_id(&asked);
                format!("keychains-{id}")
            });
            let (Some(storage), Some(name)) = (storage, name) else {
                return self.0.fetch(requests).await;
            };
            let kept = storage.get_item(&name).ok().flatten();
            if let Some(kept) = kept.and_then(|kept| serde_json::from_str(&kept).ok()) {
                return Ok(kept);
            }
            let fetched = self.0.fetch(requests).await?;
            if let Ok(json) = serde_json::to_string(&fetched) {
                // Without room, they are asked for again
                let _ = storage.set_item(&name, &json);
            }
            Ok(fetched)
        })
    }
}

/// What DJI said of a key
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Accepted,
    Refused,
    /// DJI gave no answer about the key: why
    Unknown(String),
}

/// Where the key came from
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", expect(dead_code, reason = "desktop only"))]
pub enum Stored {
    Keychain,
    Environment,
    DebugFile,
}

impl fmt::Display for Stored {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Stored::Keychain => "the system keychain",
            Stored::Environment => "the DJI_API_KEY variable",
            Stored::DebugFile => "a file of the debug build",
        })
    }
}

/// The key and where it is kept
#[derive(Clone)]
pub struct Key {
    pub value: String,
    pub stored: Stored,
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never the value
        f.debug_struct("Key").field("stored", &self.stored).finish()
    }
}

/// A key as the user typed it: none when blank
pub fn clean(typed: &str) -> Option<String> {
    let key = typed.trim();
    (!key.is_empty()).then(|| key.to_owned())
}

#[cfg(not(target_arch = "wasm32"))]
mod store {
    use super::{Key, Stored};
    use crate::platform::secret::{self, Kept};

    const NAME: &str = "dji-api-key";

    fn stored(kept: Kept) -> Stored {
        match kept {
            Kept::Keychain => Stored::Keychain,
            Kept::DebugFile => Stored::DebugFile,
        }
    }

    pub fn load() -> Result<Option<Key>, String> {
        let kept = match secret::load(NAME) {
            Ok(kept) => kept,
            // With no keychain, the variable may still give a key
            Err(error) if std::env::var_os("DJI_API_KEY").is_none() => return Err(error),
            Err(_) => None,
        };
        let key = kept.and_then(|(value, kept)| {
            let value = super::clean(&value)?;
            let stored = stored(kept);
            Some(Key { value, stored })
        });
        Ok(key.or_else(from_environment))
    }

    /// The key of `DJI_API_KEY`, when set
    pub fn from_environment() -> Option<Key> {
        let value = super::clean(&std::env::var("DJI_API_KEY").ok()?)?;
        Some(Key {
            value,
            stored: Stored::Environment,
        })
    }

    pub fn save(value: &str) -> Result<Stored, String> {
        secret::save(NAME, value).map(stored)
    }

    pub fn remove() -> Result<(), String> {
        secret::remove(NAME)
    }
}

/// The web has no key of the user's: see [`OWN`]
#[cfg(target_arch = "wasm32")]
mod store {
    use super::{Key, Stored};

    pub fn load() -> Result<Option<Key>, String> {
        Ok(None)
    }

    pub fn save(_value: &str) -> Result<Stored, String> {
        Err("the web app keeps no key".to_owned())
    }

    pub fn remove() -> Result<(), String> {
        Ok(())
    }
}

/// The stored key, if any. Natively, a locked keychain may block: run it as a job.
pub async fn load() -> Result<Option<Key>, String> {
    store::load()
}

/// The key of `DJI_API_KEY` only, without asking the system keychain: for screenshots, whose
/// rebuilt binary the keychain would ask the user to allow each time
#[cfg(not(target_arch = "wasm32"))]
pub async fn load_from_environment() -> Result<Option<Key>, String> {
    Ok(store::from_environment())
}

/// Asks DJI for no keys with a key: DJI looks at the key before the request, refusing a wrong one
/// with a 403, and answers an empty request otherwise (with an error about it, of no matter here)
pub async fn check(value: &str) -> Check {
    let mut request = ehttp::Request::post(ENDPOINT, b"{}".to_vec());
    request.headers.insert("Content-Type", "application/json");
    request.headers.insert("Api-Key", value);
    request.timeout = Some(Duration::from_secs(15));
    match ehttp::fetch_async(request).await {
        Ok(response) => verdict(response.status, &response.bytes),
        Err(_) => Check::Unknown("DJI can't be reached".to_owned()),
    }
}

/// A 403 refuses the key only with DJI's own answer: an empty one came before it looked at the key
fn verdict(status: u16, body: &[u8]) -> Check {
    let code = serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|answer| answer["result"]["code"].as_u64());
    match (status, code) {
        (403, Some(403)) => Check::Refused,
        (200, Some(_)) => Check::Accepted,
        _ => Check::Unknown(format!("DJI answered {status}")),
    }
}

pub async fn save(value: String) -> Result<Key, String> {
    let stored = store::save(&value)?;
    Ok(Key { value, stored })
}

pub async fn remove() -> Result<(), String> {
    store::remove()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_key_is_no_key() {
        assert_eq!(clean("  "), None);
        assert_eq!(clean(" abc \n").as_deref(), Some("abc"));
    }

    #[test]
    fn dji_refuses_a_wrong_key_with_its_own_answer() {
        let refused = br#"{"result":{"code":403,"msg":"invalid open_api app_key"}}"#;
        assert_eq!(verdict(403, refused), Check::Refused);
        let accepted = br#"{"result":{"code":2,"msg":"invalid version"}}"#;
        assert_eq!(verdict(200, accepted), Check::Accepted);
        // Turned away before DJI looked at the key
        assert!(matches!(verdict(403, b""), Check::Unknown(_)));
        assert!(matches!(verdict(502, b"Bad Gateway"), Check::Unknown(_)));
    }

    #[test]
    fn a_key_never_shows_its_value() {
        let key = Key {
            value: "secret".into(),
            stored: Stored::Keychain,
        };
        assert!(!format!("{key:?}").contains("secret"));
    }
}
