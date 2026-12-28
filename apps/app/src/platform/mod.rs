//! What the app asks of the system, or of the browser: its files, its keychain, its window, its menu
//! bar, and the workers of the page

pub mod files;
pub mod key;
#[cfg(target_os = "macos")]
pub mod menu;
#[cfg(target_os = "macos")]
pub mod opened;
#[cfg(target_arch = "wasm32")]
pub mod own_server;
#[cfg_attr(target_arch = "wasm32", path = "secret_web.rs")]
pub mod secret;
#[cfg(target_arch = "wasm32")]
pub mod sign_in;
#[cfg(target_arch = "wasm32")]
pub mod tiles;
pub mod window;
