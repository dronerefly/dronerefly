//! Servers from a computer: their tokens are with the other secrets, what is seen of their libraries in
//! a folder, and the browser comes back to a port of this computer.

use std::path::PathBuf;
use std::rc::Rc;

use dronerefly_library::LibraryError;
use dronerefly_library_remote::{Remote, SigningIn, cache};
use nsh_core::element::blocking;
use nsh_core::element::desktop::window_state;
use nsh_core::prelude::*;

use crate::held::{computer, work};
use crate::secret;

/// Where the tokens are kept
pub struct Tokens(Option<PathBuf>);

impl Tokens {
    pub fn here() -> Tokens {
        Tokens(data_dir())
    }

    pub fn load(&self, name: &str) -> Result<Option<String>, String> {
        match &self.0 {
            Some(data) => secret::load(data, name),
            None => Ok(None),
        }
    }

    pub fn save(&self, name: &str, token: &str) -> Result<(), String> {
        let data = self.0.as_ref();
        let data = data.ok_or("couldn't find the app data folder on this computer")?;
        secret::save(data, name, token)
    }

    pub fn remove(&self, name: &str) -> Result<(), String> {
        match &self.0 {
            Some(data) => secret::remove(data, name),
            None => Ok(()),
        }
    }
}

/// Where what is seen of the libraries is kept
pub fn folder() -> Option<PathBuf> {
    Some(nsh_core::cache_dir().or_else(data_dir)?.join("servers"))
}

/// Does what blocks its thread
pub async fn aside<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let done = blocking(work).await;
    done.unwrap_or_else(|_| Err("Something went wrong.".to_owned()))
}

/// Makes room for what will be seen
pub fn trim() {
    if let Some(folder) = folder() {
        drop(blocking(move || cache::trim(&folder, cache::MAX_KEPT)));
    }
}

/// What came of an address: its page to sign in, or why there is none
pub async fn find(typed: String) -> Result<SigningIn, LibraryError> {
    work(async move {
        let (remote, invitation) = Remote::find(&typed)?;
        let device = format!("DroneRefly on {}", computer());
        remote.sign_in(&device, invitation.as_deref()).await
    })
    .await
}

/// Waits for what the browser comes back with, and gives the server with its token
pub async fn answer(
    signing_in: SigningIn,
    go_on: impl Fn() -> bool,
) -> Result<Remote, LibraryError> {
    signing_in.wait(go_on).await
}

/// Each time the user comes back to the app
pub fn on_return(act: Rc<dyn Fn()>) {
    let focused = computed(|| window_state().is_some_and(|window| window.focused));
    effect(move || {
        if focused.get() {
            untracked(|| act());
        }
    });
}
