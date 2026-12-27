//! What the app asks of the system, or of the browser: its files, its keychain, its window, its menu
//! bar, and the workers of the page

pub mod files;
pub mod key;
#[cfg(target_os = "macos")]
pub mod menu;
#[cfg(target_os = "macos")]
pub mod opened;
#[cfg(not(target_arch = "wasm32"))]
pub mod secret;
#[cfg(target_arch = "wasm32")]
pub mod tiles;
pub mod window;
