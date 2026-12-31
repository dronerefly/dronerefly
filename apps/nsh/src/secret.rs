//! What the app keeps secret, by its name: in the keychain of the system.
//!
//! A debug build keeps it in a file of the app's folder that only the user can read: each build is
//! a new program, which macOS would ask the user to allow again.

use std::path::Path;

/// Where the secrets of this build are
pub const IN_KEYCHAIN: bool = !cfg!(debug_assertions);

/// Blocks while a locked keychain asks the user
pub fn load(data: &Path, name: &str) -> Result<Option<String>, String> {
    match IN_KEYCHAIN {
        true => keychain::load(name),
        false => debug_file::load(data, name),
    }
}

pub fn save(data: &Path, name: &str, value: &str) -> Result<(), String> {
    match IN_KEYCHAIN {
        true => keychain::save(name, value),
        false => debug_file::save(data, name, value),
    }
}

pub fn remove(data: &Path, name: &str) -> Result<(), String> {
    match IN_KEYCHAIN {
        true => keychain::remove(name),
        false => debug_file::remove(data, name),
    }
}

mod debug_file {
    use std::io::{ErrorKind, Write};
    use std::path::{Path, PathBuf};

    pub fn file(data: &Path, name: &str) -> PathBuf {
        data.join(format!("{name}.debug"))
    }

    pub fn load(data: &Path, name: &str) -> Result<Option<String>, String> {
        match std::fs::read_to_string(file(data, name)) {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("It can't be read: {error}.")),
        }
    }

    pub fn save(data: &Path, name: &str, value: &str) -> Result<(), String> {
        let failed = |error| format!("It can't be kept: {error}.");
        std::fs::create_dir_all(data).map_err(failed)?;
        // Anew, for the rights of the file to be ours
        remove(data, name)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let made = options.open(file(data, name));
        made.and_then(|mut file| file.write_all(value.as_bytes()))
            .map_err(failed)
    }

    pub fn remove(data: &Path, name: &str) -> Result<(), String> {
        match std::fs::remove_file(file(data, name)) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                Err(format!("It can't be removed: {error}."))
            }
            _ => Ok(()),
        }
    }
}

mod keychain {
    const SERVICE: &str = "com.dronerefly.next";

    fn entry(name: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, name).map_err(told)
    }

    fn told(error: keyring::Error) -> String {
        if refused(&error) {
            return "The app wasn't allowed to use the keychain of this computer.".to_owned();
        }
        format!("The keychain of this computer can't be used: {error}.")
    }

    /// Whether the user said no to macOS, that asks before an app reads a secret
    #[cfg(target_os = "macos")]
    fn refused(error: &keyring::Error) -> bool {
        const CANCELED: i32 = -128;
        const DENIED: i32 = -25293;
        let keyring::Error::PlatformFailure(error) = error else {
            return false;
        };
        (error.downcast_ref::<security_framework::base::Error>())
            .is_some_and(|error| [CANCELED, DENIED].contains(&error.code()))
    }

    #[cfg(not(target_os = "macos"))]
    fn refused(_: &keyring::Error) -> bool {
        false
    }

    pub fn load(name: &str) -> Result<Option<String>, String> {
        match entry(name)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(told(error)),
        }
    }

    pub fn save(name: &str, value: &str) -> Result<(), String> {
        entry(name)?.set_password(value).map_err(told)
    }

    pub fn remove(name: &str) -> Result<(), String> {
        match entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(told(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_key_is_found_again_and_only_the_user_reads_it() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(debug_file::load(data.path(), "key"), Ok(None));
        debug_file::save(data.path(), "key", "one").unwrap();
        debug_file::save(data.path(), "key", "two").unwrap();
        assert_eq!(
            debug_file::load(data.path(), "key").unwrap().as_deref(),
            Some("two")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(debug_file::file(data.path(), "key")).unwrap();
            assert_eq!(mode.permissions().mode() & 0o777, 0o600);
        }
        debug_file::remove(data.path(), "key").unwrap();
        assert_eq!(debug_file::load(data.path(), "key"), Ok(None));
    }
}
