//! DroneRefly on the desktop.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

/// As in `nsh.json`
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
const ID: &str = "com.dronerefly.app";

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    // Without it the data goes to a folder shared with other apps
    let root = platform::Root::of::<dronerefly_app::App>().app_id(ID);
    platform::run_app(
        platform::AppSource::Rust(root),
        platform::AppOptions {
            title: "DroneRefly".to_owned(),
            app_id: ID.to_owned(),
            size: (1440, 900),
            #[cfg(target_os = "macos")]
            icon: icon(),
            ..Default::default()
        },
    )
}

/// For the Dock, when the app runs out of a bundle, as with `cargo run`: NSH puts it in the bundle
/// of the one it packages
#[cfg(target_os = "macos")]
fn icon() -> Option<std::path::PathBuf> {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/brand/icon@2x.png");
    let file = std::path::PathBuf::from(file);
    file.exists().then_some(file)
}

/// In the browser, NSH starts the library's root itself
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn main() {}
