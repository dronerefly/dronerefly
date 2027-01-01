//! Project tasks, run with `cargo xtask <task>`:
//!
//! - `layers`: each crate depends only on crates of lower layers, no library without a UI
//!   depends on a UI crate (egui, eframe, winit, epaint…) or on a GPU crate (wgpu), even
//!   through another dependency, and no renderer on a UI framework
//! - `wasm [--exclude <crate>]…`: the crates that must run in the browser pass clippy for
//!   `wasm32-unknown-unknown`
//! - `stars <catalogue>`: the stars the scene draws behind the globe, from the Bright Star
//!   Catalogue
//! - `icons <folder>`: the icons the user can give a layout, from the unpacked `lucide-static`
//!   package
//! - `time-zones [<file>]`: the map of the time zones the app fetches on the web, written to a file,
//!   or where trunk builds the app
//! - `web [<argument of trunk serve>]…`: serves the web app, with the relay to the DJI API beside it
//! - `server [--release|--next] [<argument of the server>]…`: builds the web app, then runs the server
//!   with it. The app is built fast, or with `--release` as it is released, small. With `--next`, it
//!   is the next app, of `apps/nsh`

mod icons;

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::net::{Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};

use serde_json::Value;

/// Where each crate of the workspace sits: a crate depends only on lower layers. A new crate must
/// be added here, or `layers` fails.
const LAYERS: &[(&str, Layer)] = &[
    ("dronerefly-model", Layer::Core(0)),
    ("dronerefly-format", Layer::Core(1)),
    ("dronerefly-import", Layer::Core(2)),
    ("dronerefly-export", Layer::Core(2)),
    ("dronerefly-session", Layer::Core(2)),
    ("dronerefly-flight-log", Layer::Core(3)),
    ("dronerefly-library", Layer::Core(4)),
    ("dronerefly-library-local", Layer::Core(5)),
    ("dronerefly-library-memory", Layer::Core(5)),
    ("dronerefly-library-remote", Layer::Core(5)),
    ("dronerefly-map", Layer::Core(0)),
    ("dronerefly-flight-map", Layer::Core(1)),
    ("dronerefly-flight-display", Layer::Core(3)),
    ("dronerefly-flight-drawing", Layer::Core(4)),
    ("dronerefly-map-text", Layer::Render),
    ("dronerefly-map-wgpu", Layer::Render),
    ("dronerefly", Layer::App),
    ("dronerefly-flight-views", Layer::Widget),
    ("dronerefly-app", Layer::App),
    ("dronerefly-nsh", Layer::App),
    ("dronerefly-server", Layer::App),
    ("dronerefly-flight-log-js", Layer::App),
    ("dronerefly-flight-views-js", Layer::App),
    ("dronerefly-docs", Layer::Tool),
    ("xtask", Layer::Tool),
];

/// Crates that must build for the browser
const WASM: &[&str] = &[
    "dronerefly-model",
    "dronerefly-format",
    "dronerefly-import",
    "dronerefly-export",
    "dronerefly-flight-log",
    "dronerefly-library",
    "dronerefly-library-memory",
    "dronerefly-library-remote",
    "dronerefly-flight-log-js",
    "dronerefly-flight-views-js",
    "dronerefly-session",
    "dronerefly-map",
    "dronerefly-flight-map",
    "dronerefly-flight-display",
    "dronerefly-flight-drawing",
    "dronerefly-map-text",
    "dronerefly-map-wgpu",
    "dronerefly-flight-views",
    "dronerefly-app",
    "dronerefly-nsh",
];

/// UI frameworks, with their windows, their input and their widgets, matched by prefix: only
/// the widgets and the apps may use them
const FRAMEWORK: &[&str] = &["egui", "eframe", "nsh-", "winit", "walkers"];

/// What a UI framework draws with, usable without it, matched by prefix: the renderers may use
/// it too
const PAINT: &[&str] = &["epaint", "emath", "ecolor"];

/// What draws on the GPU, matched by prefix: a library with no UI says what to draw and draws
/// nothing, so that what only reads a flight builds without it
const GPU: &[&str] = &["wgpu", "naga"];

/// Crates that only the apps may use, and no widget: a widget is drawn in its host's window,
/// reads no file, keeps no key and has no docking. The logs and the exports are the host's too: the
/// viewer knows flights only, which keeps every log format out of the pages that show one
const HOST: &[&str] = &[
    "eframe",
    "winit",
    "rfd",
    "keyring",
    "egui_tiles",
    "dronerefly-import",
    "dronerefly-export",
    "dronerefly-flight-log",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    /// Libraries with no UI, which draw nothing: may depend on lower layers only
    Core(u8),
    /// Libraries that draw what a core library describes, for any host: may depend on any core
    /// library, on the GPU and on what a UI framework draws with, but on no UI framework
    Render,
    /// UI libraries that apps embed: may depend on any core library, on any renderer and on UI
    /// crates, but on nothing that belongs to a host (a window, file dialogs, the key storage,
    /// the docking)
    Widget,
    /// Binaries and bindings: may depend on any library and on UI crates
    App,
    /// Development tools, outside the layers
    Tool,
}

fn main() -> ExitCode {
    let task = env::args().nth(1);
    let result = match task.as_deref() {
        Some("layers") => layers(),
        Some("wasm") => wasm(&env::args().skip(2).collect::<Vec<_>>()),
        Some("stars") => stars(env::args().nth(2).as_deref()),
        Some("icons") => icons::icons(env::args().nth(2).as_deref()),
        Some("time-zones") => time_zones(env::args().nth(2)),
        Some("web") => web(&env::args().skip(2).collect::<Vec<_>>()),
        Some("server") => server(&env::args().skip(2).collect::<Vec<_>>()),
        _ => {
            eprintln!("usage: cargo xtask <layers|wasm [--exclude <crate>]…|stars <catalogue>|icons <folder>|time-zones [<file>]|web [<argument of trunk serve>]…|server [--release|--next] [<argument of the server>]…>");
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Where the scene keeps its stars, from the root of the workspace
const STARS: &str = "crates/dronerefly-map/src/stars.bin";

/// Writes the scene's stars from the Bright Star Catalogue, 5th revised edition (Hoffleit and
/// Warren, 1991; VizieR V/50): its `catalog.gz`, or `bsc5.dat.gz` at
/// <http://tdc-www.harvard.edu/catalogs/>, unpacked. Every star with a magnitude, in the
/// catalogue's order, six bytes each, the low byte first: where it is at J2000, its right
/// ascension as a share of a turn over 65536 and its declination as a share of a quarter turn
/// over 32767; its visual magnitude in sixteenths; and its color, B−V, in fiftieths, -128
/// where the catalogue has none.
fn stars(catalogue: Option<&str>) -> Result<(), String> {
    let path = catalogue.ok_or("usage: cargo xtask stars <catalogue>")?;
    let text = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
    let text = String::from_utf8_lossy(&text);
    let mut out = Vec::new();
    for line in text.lines() {
        // The columns of the catalogue's description, counted from 1
        let field = |from: usize, to: usize| line.get(from - 1..to).map(str::trim);
        let number = |from: usize, to: usize| field(from, to)?.parse::<f64>().ok();
        // Without a magnitude: a nova, or what was found not to be a star
        let Some(magnitude) = number(103, 107) else {
            continue;
        };
        let (Some(hours), Some(minutes), Some(seconds)) =
            (number(76, 77), number(78, 79), number(80, 83))
        else {
            continue;
        };
        let (Some(degrees), Some(arcminutes), Some(arcseconds)) =
            (number(85, 86), number(87, 88), number(89, 90))
        else {
            continue;
        };
        let ra = (hours + minutes / 60.0 + seconds / 3600.0) * 15.0;
        let south = field(84, 84) == Some("-");
        let dec =
            (degrees + arcminutes / 60.0 + arcseconds / 3600.0) * if south { -1.0 } else { 1.0 };
        let color =
            number(110, 114).map_or(i8::MIN, |bv| (bv * 50.0).round().clamp(-127.0, 127.0) as i8);
        out.extend(((ra / 360.0 * 65536.0).round() as u32 as u16).to_le_bytes());
        out.extend(((dec / 90.0 * 32767.0).round() as i16).to_le_bytes());
        out.push((magnitude * 16.0).round().clamp(-128.0, 127.0) as i8 as u8);
        out.push(color as u8);
    }
    if out.is_empty() {
        return Err(format!("{path}: no star of the Bright Star Catalogue"));
    }
    let to = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(STARS);
    std::fs::write(&to, &out).map_err(|error| format!("{}: {error}", to.display()))?;
    println!("{} stars, {} bytes: {STARS}", out.len() / 6, out.len());
    Ok(())
}

/// The dependency graph of the workspace, from `cargo metadata`
struct Graph {
    /// Names of the workspace crates
    members: BTreeSet<String>,
    /// Normal dependencies of each crate, by name
    dependencies: BTreeMap<String, BTreeSet<String>>,
}

impl Graph {
    fn load() -> Result<Graph, String> {
        let output = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
            .args(["metadata", "--format-version", "1", "--locked"])
            .output()
            .map_err(|error| format!("cargo metadata: {error}"))?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
        let metadata: Value =
            serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;

        let names: BTreeMap<&str, &str> = metadata["packages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some((p["id"].as_str()?, p["name"].as_str()?)))
            .collect();
        let name = |id: &Value| {
            id.as_str()
                .and_then(|id| names.get(id))
                .map(|n| n.to_string())
        };

        let members = metadata["workspace_members"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(name)
            .collect();
        let mut dependencies: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for node in metadata["resolve"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(package) = name(&node["id"]) else {
                continue;
            };
            // Normal dependencies only: build scripts and tests may use anything
            let normal = node["deps"].as_array().into_iter().flatten().filter(|dep| {
                dep["dep_kinds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|kind| kind["kind"].is_null())
            });
            dependencies
                .entry(package)
                .or_default()
                .extend(normal.filter_map(|dep| name(&dep["pkg"])));
        }
        Ok(Graph {
            members,
            dependencies,
        })
    }

    /// Every crate a crate depends on, directly or not
    fn closure(&self, package: &str) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut todo = vec![package.to_owned()];
        while let Some(next) = todo.pop() {
            for dep in self.dependencies.get(&next).into_iter().flatten() {
                if seen.insert(dep.clone()) {
                    todo.push(dep.clone());
                }
            }
        }
        seen
    }
}

fn layer_of(package: &str) -> Option<Layer> {
    LAYERS
        .iter()
        .find(|(name, _)| *name == package)
        .map(|(_, layer)| *layer)
}

fn is_framework(package: &str) -> bool {
    FRAMEWORK.iter().any(|prefix| package.starts_with(prefix))
}

fn is_ui(package: &str) -> bool {
    is_framework(package) || PAINT.iter().any(|prefix| package.starts_with(prefix))
}

fn is_gpu(package: &str) -> bool {
    GPU.iter().any(|prefix| package.starts_with(prefix))
}

fn is_host(package: &str) -> bool {
    HOST.contains(&package)
}

/// The violations of the layers in a graph
fn violations(graph: &Graph) -> Vec<String> {
    let mut errors = Vec::new();
    for member in &graph.members {
        let Some(layer) = layer_of(member) else {
            errors.push(format!(
                "{member}: not in the layers, add it to LAYERS in xtask/src/main.rs"
            ));
            continue;
        };
        if layer == Layer::Widget {
            for dep in graph.dependencies.get(member).into_iter().flatten() {
                if matches!(layer_of(dep), Some(Layer::App | Layer::Tool)) {
                    errors.push(format!("{member} (a widget) depends on {dep}"));
                }
            }
            continue;
        }
        if layer == Layer::Render {
            for dep in graph.dependencies.get(member).into_iter().flatten() {
                if matches!(
                    layer_of(dep),
                    Some(Layer::Widget | Layer::App | Layer::Tool)
                ) {
                    errors.push(format!("{member} (a renderer) depends on {dep}"));
                }
            }
            for dep in graph.closure(member) {
                if is_framework(&dep) {
                    errors.push(format!(
                        "{member} (a renderer) depends on the UI framework {dep}"
                    ));
                }
            }
            continue;
        }
        let Layer::Core(level) = layer else {
            continue;
        };
        for dep in graph.dependencies.get(member).into_iter().flatten() {
            if !graph.members.contains(dep) {
                continue;
            }
            match layer_of(dep) {
                Some(Layer::Core(dep_level)) if dep_level < level => {}
                Some(other) => errors.push(format!(
                    "{member} (layer {level}) depends on {dep} ({})",
                    match other {
                        Layer::Core(l) => format!("layer {l}"),
                        Layer::Render => "a renderer".into(),
                        Layer::Widget => "a widget".into(),
                        Layer::App => "an app".into(),
                        Layer::Tool => "a tool".into(),
                    }
                )),
                None => {}
            }
        }
        for dep in graph.closure(member) {
            if is_ui(&dep) {
                errors.push(format!(
                    "{member} (layer {level}) depends on the UI crate {dep}"
                ));
            }
            if is_gpu(&dep) {
                errors.push(format!(
                    "{member} (layer {level}) depends on the GPU crate {dep}"
                ));
            }
        }
    }
    errors
}

/// The crates a widget depends on that belong to a host. Asked to `cargo tree` for the widget
/// alone: the graph of `cargo metadata` has the features of the whole workspace, where the app
/// gives egui its window.
fn host_dependencies(widget: &str) -> Result<Vec<String>, String> {
    let output = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["tree", "-p", widget, "--edges", "normal", "--target", "all"])
        .args(["--prefix", "none", "--format", "{p}"])
        .output()
        .map_err(|error| format!("cargo tree: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo tree: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let names: BTreeSet<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| is_host(name))
        .map(str::to_owned)
        .collect();
    Ok(names.into_iter().collect())
}

fn layers() -> Result<(), String> {
    let graph = Graph::load()?;
    let mut errors = violations(&graph);
    for (widget, layer) in LAYERS {
        if *layer == Layer::Widget {
            for dep in host_dependencies(widget)? {
                errors.push(format!(
                    "{widget} (a widget) depends on {dep}, which belongs to a host"
                ));
            }
        }
    }
    if errors.is_empty() {
        println!("layers: {} crates checked", graph.members.len());
        Ok(())
    } else {
        Err(format!("layers:\n  {}", errors.join("\n  ")))
    }
}

/// Writes the map of the time zones to a file, or beside the app that trunk is building
fn time_zones(file: Option<String>) -> Result<(), String> {
    let path = match (file, env::var_os("TRUNK_STAGING_DIR")) {
        (Some(file), _) => file.into(),
        (None, Some(folder)) => Path::new(&folder).join("timezones.tzb"),
        (None, None) => return Err("time-zones: which file to write?".into()),
    };
    std::fs::write(&path, tzf_dist::load_lite_tzb())
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// Where the relay listens: the backend of the proxy in the app's `Trunk.toml`
const RELAY_PORT: u16 = 8787;

/// Serves the web app with trunk until it stops, and the relay with it, unless one already runs
fn web(args: &[String]) -> Result<(), String> {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/app");
    let relay = if TcpStream::connect((Ipv4Addr::LOCALHOST, RELAY_PORT)).is_ok() {
        println!("web: port {RELAY_PORT} is in use, taken for a relay that already runs");
        None
    } else {
        let relay = Command::new("npm")
            .args(["run", "relay", "--", "--port", &RELAY_PORT.to_string()])
            .current_dir(app.join("cloudflare"))
            // Without the terminal's input, wrangler leaves Ctrl+C to stop everything
            .stdin(Stdio::null())
            .spawn()
            .map_err(|error| format!("npm run relay: {error}"))?;
        Some(relay)
    };
    let status = Command::new("trunk")
        .arg("serve")
        .args(args)
        .current_dir(&app)
        .status()
        .map_err(|error| format!("trunk serve: {error}"));
    if let Some(relay) = relay {
        stop(relay);
    }
    if status?.success() {
        Ok(())
    } else {
        Err("web: trunk failed".into())
    }
}

/// Builds the web app, then runs the server with it, until it stops
fn server(args: &[String]) -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let (of_the_build, args): (Vec<&str>, Vec<&str>) = args
        .iter()
        .map(String::as_str)
        .partition(|arg| ["--release", "--next"].contains(arg));
    let built = match of_the_build.contains(&"--next") {
        true => next_app(&root)?,
        false => web_app(&root, of_the_build.contains(&"--release"))?,
    };
    let status = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["run", "--release", "-p", "dronerefly-server", "--"])
        .args(args)
        .env("DRONEREFLY_APP", &built)
        .status()
        .map_err(|error| format!("cargo run: {error}"))?;
    match status.success() {
        true => Ok(()),
        false => Err("server: it failed".into()),
    }
}

fn web_app(root: &Path, release: bool) -> Result<PathBuf, String> {
    // Not in `dist`, which `web` may be serving
    let built = root.join("target/server-app");
    let build: &[&str] = match release {
        false => &["build", "--cargo-profile", "web-fast"],
        true => &["build", "--release", "--cargo-profile", "web-release"],
    };
    let trunk = Command::new("trunk")
        .args(build)
        .arg("--dist")
        .arg(&built)
        .current_dir(root.join("apps/app"))
        .status()
        .map_err(|error| format!("trunk build: {error}"))?;
    match trunk.success() {
        true => Ok(built),
        false => Err("server: the web app wasn't built".into()),
    }
}

/// The next app, as NSH packages it, with what goes beside
fn next_app(root: &Path) -> Result<PathBuf, String> {
    let app = root.join("apps/nsh");
    let nsh = env::var("NSH").unwrap_or_else(|_| "nsh".into());
    let package = Command::new(nsh)
        .args(["package", "--target", "web"])
        .current_dir(&app)
        .status()
        .map_err(|error| format!("nsh package: {error}"))?;
    if !package.success() {
        return Err("server: the web app wasn't built".into());
    }
    let built = app.join(".nsh/out/DroneRefly");
    for file in ["signed-in.html", "icon.svg"] {
        std::fs::copy(app.join("web").join(file), built.join(file))
            .map_err(|error| format!("{file}: {error}"))?;
    }
    let zones = built.join("timezones.tzb");
    time_zones(Some(zones.to_string_lossy().into_owned()))?;
    Ok(built)
}

/// Stops a program and those it started: asked to, where the system can, as killing npm would
/// leave wrangler running
fn stop(mut child: Child) {
    let asked = cfg!(unix)
        && Command::new("kill")
            .arg(child.id().to_string())
            .status()
            .is_ok_and(|status| status.success());
    if !asked {
        let _ = child.kill();
    }
    let _ = child.wait();
}

fn wasm(args: &[String]) -> Result<(), String> {
    let packages = wasm_packages(args)?;
    let mut command = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    command.args([
        "clippy",
        "--all-targets",
        "--target",
        "wasm32-unknown-unknown",
    ]);
    for package in &packages {
        command.args(["-p", package]);
    }
    command.args(["--", "-D", "warnings"]);
    let status = command
        .status()
        .map_err(|error| format!("cargo clippy: {error}"))?;
    if status.success() {
        println!("wasm: {} crates checked", packages.len());
        Ok(())
    } else {
        Err("wasm: clippy failed".into())
    }
}

/// The crates of [`WASM`] but those given with `--exclude`
fn wasm_packages(args: &[String]) -> Result<Vec<&'static str>, String> {
    let mut excluded = BTreeSet::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match (arg.as_str(), args.next()) {
            ("--exclude", Some(name)) if WASM.contains(&name.as_str()) => {
                excluded.insert(name.as_str());
            }
            ("--exclude", Some(name)) => return Err(format!("wasm: `{name}` is not checked")),
            _ => return Err(format!("wasm: unexpected `{arg}`")),
        }
    }
    Ok(WASM
        .iter()
        .copied()
        .filter(|name| !excluded.contains(name))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wasm_excludes_named_crates_only() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let all = wasm_packages(&[]).unwrap();
        assert_eq!(all, WASM);
        let some = wasm_packages(&args(&["--exclude", "dronerefly-flight-views"])).unwrap();
        assert_eq!(some.len(), WASM.len() - 1);
        assert!(!some.contains(&"dronerefly-flight-views"));
        assert!(wasm_packages(&args(&["--exclude", "nope"])).is_err());
        assert!(wasm_packages(&args(&["--exclude"])).is_err());
    }

    fn graph(edges: &[(&str, &str)]) -> Graph {
        let mut dependencies: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (from, to) in edges {
            dependencies
                .entry((*from).into())
                .or_default()
                .insert((*to).into());
        }
        Graph {
            members: ["dronerefly-model", "dronerefly-import", "dronerefly"]
                .map(String::from)
                .into(),
            dependencies,
        }
    }

    #[test]
    fn lower_layers_and_apps_are_allowed() {
        let graph = graph(&[
            ("dronerefly-import", "dronerefly-model"),
            ("dronerefly", "dronerefly-import"),
            ("dronerefly", "eframe"),
        ]);
        assert!(violations(&graph).is_empty());
    }

    #[test]
    fn upward_dependencies_are_refused() {
        let graph = graph(&[("dronerefly-model", "dronerefly-import")]);
        assert_eq!(
            violations(&graph),
            ["dronerefly-model (layer 0) depends on dronerefly-import (layer 2)"]
        );
    }

    #[test]
    fn ui_crates_are_refused_below_the_apps_even_indirectly() {
        let graph = graph(&[
            ("dronerefly-import", "some-plotting-crate"),
            ("some-plotting-crate", "egui"),
        ]);
        assert_eq!(
            violations(&graph),
            ["dronerefly-import (layer 2) depends on the UI crate egui"]
        );
    }

    #[test]
    fn a_renderer_uses_what_a_framework_draws_with_but_no_framework() {
        let mut graph = graph(&[
            ("dronerefly-map-text", "dronerefly-map"),
            ("dronerefly-map-text", "epaint"),
            ("epaint", "emath"),
        ]);
        graph.members.insert("dronerefly-map".into());
        graph.members.insert("dronerefly-map-text".into());
        graph.members.insert("dronerefly-map-wgpu".into());
        let of = graph.dependencies.entry("dronerefly-map-wgpu".into());
        of.or_default().insert("wgpu".into());
        assert!(violations(&graph).is_empty());
        // A library with no UI may not, nor depend on a renderer
        let mut core = |dep: &str| {
            let of = graph.dependencies.entry("dronerefly-map".into());
            of.or_default().insert(dep.into());
            violations(&graph)
        };
        assert_eq!(
            core("emath"),
            ["dronerefly-map (layer 0) depends on the UI crate emath"]
        );
        assert_eq!(
            core("wgpu-core")[1],
            "dronerefly-map (layer 0) depends on the GPU crate wgpu-core"
        );
        assert_eq!(
            core("dronerefly-map-text")[0],
            "dronerefly-map (layer 0) depends on dronerefly-map-text (a renderer)"
        );
        let mut graph = self::graph(&[
            ("dronerefly-map-text", "egui-wgpu"),
            ("dronerefly-map-text", "dronerefly"),
        ]);
        graph.members.insert("dronerefly-map-text".into());
        assert_eq!(
            violations(&graph),
            [
                "dronerefly-map-text (a renderer) depends on dronerefly",
                "dronerefly-map-text (a renderer) depends on the UI framework egui-wgpu",
            ]
        );
    }

    #[test]
    fn unknown_crates_must_be_placed() {
        let mut graph = graph(&[]);
        graph.members.insert("some-new-crate".into());
        assert_eq!(violations(&graph).len(), 1);
    }
}
