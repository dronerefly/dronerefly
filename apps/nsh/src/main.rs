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
const ID: &str = "com.dronerefly.next";

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    // Without it the data goes to a folder shared with other apps
    let root = platform::Root::of::<dronerefly_nsh::App>().app_id(ID);
    platform::run_app(
        platform::AppSource::Rust(root),
        platform::AppOptions {
            title: "DroneRefly".to_owned(),
            app_id: ID.to_owned(),
            size: (1440, 900),
            ..Default::default()
        },
    )
}

/// In the browser, NSH starts the library's root itself
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn main() {}
