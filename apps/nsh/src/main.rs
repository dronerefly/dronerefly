//! DroneRefly on the desktop.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<dronerefly_nsh::App>()),
        platform::AppOptions {
            title: "DroneRefly".to_owned(),
            app_id: "com.dronerefly.next".to_owned(),
            size: (1440, 900),
            ..Default::default()
        },
    )
}

/// In the browser, NSH starts the library's root itself
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn main() {}
