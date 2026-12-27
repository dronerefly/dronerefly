//! What must stay secret: the DJI API key, and what opens the user's servers. In the keychain of
//! the system.
//!
//! A debug build keeps them in files only the user can read instead: each build is a new binary,
//! which macOS's keychain would ask the user to allow again on every run.
//!
//! A locked keychain may block: from a job only.

const SERVICE: &str = "com.dronerefly.app";

/// Where a secret is
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    Keychain,
    DebugFile,
}

fn entry(name: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, name)
        .map_err(|error| format!("the system keychain is not available: {error}"))
}

/// The secret of this name, and where it is
pub fn load(name: &str) -> Result<Option<(String, Kept)>, String> {
    if cfg!(debug_assertions) {
        return Ok(debug_file::load(name)?.map(|value| (value, Kept::DebugFile)));
    }
    match entry(name)?.get_password() {
        Ok(value) => Ok(Some((value, Kept::Keychain))),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) if refused(&error) => {
            Err("DroneRefly wasn't allowed to read the system keychain".to_owned())
        }
        Err(error) => Err(format!("could not read the system keychain: {error}")),
    }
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

pub fn save(name: &str, value: &str) -> Result<Kept, String> {
    if cfg!(debug_assertions) {
        return debug_file::save(name, value).map(|()| Kept::DebugFile);
    }
    entry(name)?
        .set_password(value)
        .map_err(|error| format!("could not write to the system keychain: {error}"))?;
    Ok(Kept::Keychain)
}

pub fn remove(name: &str) -> Result<(), String> {
    if cfg!(debug_assertions) {
        return debug_file::remove(name);
    }
    match entry(name)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(format!(
            "could not remove it from the system keychain: {error}"
        )),
    }
}

/// Files of the app's settings folder, readable by the user only
mod debug_file {
    use std::path::PathBuf;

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

    fn file(name: &str) -> Result<PathBuf, String> {
        Ok(folder()?.join(format!("{name}.debug")))
    }

    pub fn load(name: &str) -> Result<Option<String>, String> {
        let path = file(name)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the secret's own file, read where it is kept"
        )]
        let read = std::fs::read_to_string(&path);
        match read {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("could not read {}: {error}", path.display())),
        }
    }

    pub fn save(name: &str, value: &str) -> Result<(), String> {
        use std::io::Write;

        let path = file(name)?;
        let fail = |error: std::io::Error| format!("could not keep it: {error}");
        std::fs::create_dir_all(folder()?).map_err(fail)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            options.mode(0o600);
            // A file made before keeps its mode: set it again
            if path.exists() {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                    .map_err(fail)?;
            }
        }
        options
            .open(path)
            .and_then(|mut file| file.write_all(value.as_bytes()))
            .map_err(fail)
    }

    pub fn remove(name: &str) -> Result<(), String> {
        match std::fs::remove_file(file(name)?) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("could not remove it: {error}")),
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_told_from_a_failure() {
        let failure = |code| {
            let error = security_framework::base::Error::from_code(code);
            keyring::Error::PlatformFailure(Box::new(error))
        };
        assert!(refused(&failure(-128)));
        assert!(refused(&failure(-25293)));
        assert!(!refused(&failure(-25308)));
        assert!(!refused(&keyring::Error::NoEntry));
    }
}
