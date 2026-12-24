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

use dronerefly_flight_log::{DjiApi, KeychainProvider, NoKeychains};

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
    if OWN {
        Arc::new(NoKeychains)
    } else {
        // The server adds the key
        Arc::new(DjiApi::new("").with_endpoint(ENDPOINT))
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

    const SERVICE: &str = "com.dronerefly.app";
    const USER: &str = "dji-api-key";

    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, USER)
            .map_err(|error| format!("the system keychain is not available: {error}"))
    }

    pub fn load() -> Result<Option<Key>, String> {
        if cfg!(debug_assertions) {
            return Ok(debug_file::load()?.or_else(from_environment));
        }
        let stored = match entry().and_then(|entry| {
            entry.get_password().map(Some).or_else(|error| match error {
                keyring::Error::NoEntry => Ok(None),
                error => Err(format!("could not read the system keychain: {error}")),
            })
        }) {
            Ok(Some(value)) => Some(Key {
                value,
                stored: Stored::Keychain,
            }),
            Ok(None) => None,
            // With no keychain, the variable may still give a key
            Err(error) if std::env::var_os("DJI_API_KEY").is_none() => return Err(error),
            Err(_) => None,
        };
        Ok(stored.or_else(from_environment))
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
        if cfg!(debug_assertions) {
            return debug_file::save(value);
        }
        entry()?
            .set_password(value)
            .map_err(|error| format!("could not write to the system keychain: {error}"))?;
        Ok(Stored::Keychain)
    }

    pub fn remove() -> Result<(), String> {
        if cfg!(debug_assertions) {
            return debug_file::remove();
        }
        match entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(format!(
                "could not remove the key from the system keychain: {error}"
            )),
        }
    }

    /// The key in a file of the app's settings folder, readable by the user only
    mod debug_file {
        use std::path::PathBuf;

        use super::{Key, Stored};

        const FILE: &str = "dji-api-key.debug";

        /// The app's settings folder, where each system puts them
        fn folder() -> Result<PathBuf, String> {
            let var = |name| std::env::var_os(name).map(PathBuf::from);
            let base = if cfg!(target_os = "macos") {
                var("HOME").map(|home| home.join("Library/Application Support"))
            } else if cfg!(target_os = "windows") {
                var("APPDATA")
            } else {
                var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|home| home.join(".config")))
            };
            base.map(|base| base.join("com.dronerefly.app"))
                .ok_or_else(|| "no folder for the settings".to_owned())
        }

        pub fn load() -> Result<Option<Key>, String> {
            let path = folder()?.join(FILE);
            #[expect(
                clippy::disallowed_methods,
                reason = "the key's own file, read where it is kept"
            )]
            let read = std::fs::read_to_string(&path);
            match read {
                Ok(value) => Ok(super::super::clean(&value).map(|value| Key {
                    value,
                    stored: Stored::DebugFile,
                })),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(format!("could not read {}: {error}", path.display())),
            }
        }

        pub fn save(value: &str) -> Result<Stored, String> {
            use std::io::Write;

            let folder = folder()?;
            let fail = |error: std::io::Error| format!("could not keep the key: {error}");
            std::fs::create_dir_all(&folder).map_err(fail)?;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
                options.mode(0o600);
                // A file made before keeps its mode: set it again
                let path = folder.join(FILE);
                if path.exists() {
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                        .map_err(fail)?;
                }
            }
            options
                .open(folder.join(FILE))
                .and_then(|mut file| file.write_all(value.as_bytes()))
                .map_err(fail)?;
            Ok(Stored::DebugFile)
        }

        pub fn remove() -> Result<(), String> {
            match std::fs::remove_file(folder()?.join(FILE)) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(format!("could not remove the key: {error}")),
            }
        }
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
