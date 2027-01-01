//! What the about window tells of the build: the commit and the platform

use std::process::Command;

fn main() {
    let mut commit = git(&["rev-parse", "--short", "HEAD"]).unwrap_or_default();
    // Changes not committed yet: the build is not exactly that commit
    let changed = git(&["status", "--porcelain", "--untracked-files=no"])
        .is_some_and(|status| !status.is_empty());
    if !commit.is_empty() && changed {
        commit.push_str("-dirty");
    }
    let target = std::env::var("TARGET").unwrap_or_default();
    println!("cargo:rustc-env=DRONEREFLY_COMMIT={commit}");
    println!("cargo:rustc-env=DRONEREFLY_TARGET={target}");
    // Again when the commit or the code changes: when the app is built again anyway
    for path in [
        "build.rs",
        "src",
        "../../crates",
        "../../Cargo.lock",
        "../../.git/HEAD",
        "../../.git/refs/heads",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
}

/// What git prints, trimmed, when there is one
fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    out.status.success().then_some(text)
}
