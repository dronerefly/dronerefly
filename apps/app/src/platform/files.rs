//! Files in and out of the viewer: the file picker, dropped files, the exports and, natively, the
//! paths given at launch and the screenshots, or on the web the log the page's address links to. The rest of the viewer never touches the file system.

use std::future::Future;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use dronerefly_flight_log::Source;

/// Asks the user for a log. `None` when the dialog was closed.
pub fn pick() -> impl Future<Output = Option<Source>> {
    // Any file: some logs have no extension, which a filter can't let through
    let dialog = rfd::AsyncFileDialog::new().set_title("Open a flight log");
    async move {
        let file = dialog.pick_file().await?;
        Some(Source {
            name: file.file_name(),
            bytes: file.read().await,
        })
    }
}

/// Asks for files of curves, for the spectrum analyser: `(name, text)` each, none when the dialog
/// was closed
pub fn pick_curves() -> impl Future<Output = Vec<(String, String)>> {
    let dialog = rfd::AsyncFileDialog::new()
        .set_title("Import curves")
        .add_filter("Curve", &["csv"]);
    async move {
        let mut curves = Vec::new();
        for file in dialog.pick_files().await.unwrap_or_default() {
            let text = String::from_utf8_lossy(&file.read().await).into_owned();
            curves.push((file.file_name(), text));
        }
        curves
    }
}

/// Asks for the file of a workspace: what it holds, `None` when the dialog was closed
pub fn pick_workspace() -> impl Future<Output = Option<Vec<u8>>> {
    let dialog = rfd::AsyncFileDialog::new()
        .set_title("Import a workspace")
        .add_filter("Workspace", &["json"]);
    async move { Some(dialog.pick_file().await?.read().await) }
}

/// Asks where to save a file named `name`, then writes it. The name it was saved as, `None` when
/// the dialog was closed.
#[cfg(not(target_arch = "wasm32"))]
pub fn save(
    name: String,
    kind: &'static str,
    extension: &'static str,
    bytes: Vec<u8>,
) -> impl Future<Output = Result<Option<String>, String>> {
    let dialog = rfd::AsyncFileDialog::new()
        .set_title("Export")
        .set_file_name(&name)
        .add_filter(kind, &[extension]);
    save_with(dialog, bytes)
}

/// Asks where to save a file of any kind, as [`save`] does
#[cfg(not(target_arch = "wasm32"))]
pub fn save_any(
    name: String,
    bytes: Vec<u8>,
) -> impl Future<Output = Result<Option<String>, String>> {
    let dialog = rfd::AsyncFileDialog::new()
        .set_title("Export")
        .set_file_name(&name);
    save_with(dialog, bytes)
}

#[cfg(not(target_arch = "wasm32"))]
async fn save_with(dialog: rfd::AsyncFileDialog, bytes: Vec<u8>) -> Result<Option<String>, String> {
    let Some(file) = dialog.save_file().await else {
        return Ok(None);
    };
    file.write(&bytes)
        .await
        .map_err(|error| format!("could not write {}: {error}", file.file_name()))?;
    Ok(Some(file.file_name()))
}

/// A name a file or a folder can have on every system, `other` when nothing is left of it
#[cfg(not(target_arch = "wasm32"))]
pub fn safe_name(name: &str, other: &str) -> String {
    let name: String = (name.chars())
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    match name.trim().trim_matches('.') {
        "" => other.to_owned(),
        name => name.to_owned(),
    }
}

/// Writes a new file in a folder, with a number after its name when there is one of this name: its
/// path
#[cfg(not(target_arch = "wasm32"))]
pub fn write_new(folder: &std::path::Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    use std::io::{ErrorKind, Write};

    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) => (stem, format!(".{extension}")),
        None => (name, String::new()),
    };
    let mut path = folder.join(name);
    let mut number = 2;
    let fail = |error| format!("could not write {name}: {error}");
    loop {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path);
        match file {
            Ok(mut file) => {
                if let Err(error) = file.write_all(bytes) {
                    // Not half a file that looks whole
                    let _ = std::fs::remove_file(&path);
                    return Err(fail(error));
                }
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                path = folder.join(format!("{stem} {number}{extension}"));
                number += 1;
            }
            Err(error) => return Err(fail(error)),
        }
    }
}

/// Gives a file named `name` to the browser, which downloads it, or asks where to when the user
/// set it so. The name it was given.
#[cfg(target_arch = "wasm32")]
pub async fn save(
    name: String,
    _kind: &'static str,
    _extension: &'static str,
    bytes: Vec<u8>,
) -> Result<Option<String>, String> {
    give(&name, &bytes).map_err(|_| format!("The browser could not download {name}."))?;
    Ok(Some(name))
}

/// Clicks a link to `bytes`, made for the time of the download
#[cfg(target_arch = "wasm32")]
fn give(name: &str, bytes: &[u8]) -> Result<(), wasm_bindgen::JsValue> {
    use wasm_bindgen::{closure::Closure, JsCast, JsValue};

    /// How long the browser has to start reading the file, in milliseconds
    const KEPT: i32 = 60_000;
    let window = web_sys::window().ok_or(JsValue::NULL)?;
    let document = window.document().ok_or(JsValue::NULL)?;
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("application/octet-stream");
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)?;
    let link: web_sys::HtmlAnchorElement = document.create_element("a")?.unchecked_into();
    link.set_href(&url);
    link.set_download(name);
    link.click();
    let forget = Closure::once_into_js(move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    window.set_timeout_with_callback_and_timeout_and_arguments_0(forget.unchecked_ref(), KEPT)?;
    Ok(())
}

/// Reads a file dropped on the window
pub async fn dropped(file: egui::DroppedFileHandle) -> Result<Source, String> {
    let name = file
        .path()
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    #[cfg(not(target_arch = "wasm32"))]
    let bytes = file.bytes();
    #[cfg(target_arch = "wasm32")]
    let bytes = file.bytes_async().await;
    let bytes = bytes.map_err(|error| format!("could not read {name}: {error}"))?;
    Ok(Source { name, bytes })
}

/// Reads a log given by path at launch
#[cfg(not(target_arch = "wasm32"))]
pub async fn read(path: std::path::PathBuf) -> Result<Source, String> {
    #[expect(clippy::disallowed_methods, reason = "files are read here only")]
    let bytes = std::fs::read(&path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Source { name, bytes })
}

/// A log on the web, linked to by the page's address or typed
#[cfg(target_arch = "wasm32")]
pub struct Link {
    pub url: String,
    /// The file's name, the end of its address
    pub name: String,
}

#[cfg(target_arch = "wasm32")]
impl Link {
    /// The log at the address `typed`, none when it isn't one of the web
    pub fn typed(typed: &str) -> Option<Self> {
        Self::to(&web_sys::Url::new(typed.trim()).ok()?)
    }

    /// The file at `path` beside the app, as its examples
    pub fn beside(path: &str) -> Option<Self> {
        Self::to(&web_sys::Url::new_with_base(path, &page()?.href()).ok()?)
    }

    fn to(url: &web_sys::Url) -> Option<Self> {
        if !matches!(url.protocol().as_str(), "http:" | "https:") {
            return None;
        }
        let path = url.pathname();
        let end = path.rsplit('/').next().unwrap_or_default();
        let name = js_sys::decode_uri_component(end).map_or_else(|_| end.to_owned(), String::from);
        Some(Link {
            name: if name.is_empty() { url.host() } else { name },
            url: url.href(),
        })
    }
}

/// The parameter of the page's address that links to a log
#[cfg(target_arch = "wasm32")]
const LINK: &str = "url";

/// The address of the page
#[cfg(target_arch = "wasm32")]
fn page() -> Option<web_sys::Url> {
    web_sys::Url::new(&web_sys::window()?.location().href().ok()?).ok()
}

/// The log of the page's `?url=`, absolute or relative to the page: none without one, an error
/// when it isn't the address of a file
#[cfg(target_arch = "wasm32")]
pub fn linked() -> Option<Result<Link, String>> {
    let page = page()?;
    let asked = page.search_params().get(LINK)?;
    let asked = asked.trim();
    if asked.is_empty() {
        return None;
    }
    let link = web_sys::Url::new_with_base(asked, &page.href())
        .ok()
        .and_then(|url| Link::to(&url));
    Some(link.ok_or_else(|| format!("{asked} isn't the web address of a log.")))
}

/// Makes the page's address link to the open log, to share it or load it again; `None` for a
/// file of the user's, which has no address
#[cfg(target_arch = "wasm32")]
pub fn show_link(url: Option<&str>) {
    let Some(page) = page() else {
        return;
    };
    let asked = page.search_params();
    if asked.get(LINK).as_deref() == url {
        return;
    }
    match url {
        Some(url) => asked.set(LINK, url),
        None => asked.delete(LINK),
    }
    if let Some(history) = web_sys::window().and_then(|window| window.history().ok()) {
        let state = wasm_bindgen::JsValue::NULL;
        // Refused only when asked too often: the address then stays as it was
        let _ = history.replace_state_with_url(&state, "", Some(&page.href()));
    }
}

/// Downloads a linked log. The browser doesn't tell a site that is down from one that keeps its
/// files from other sites' pages.
#[cfg(target_arch = "wasm32")]
pub async fn download(link: Link) -> Result<Source, String> {
    let Link { url, name } = link;
    let response = ehttp::fetch_async(ehttp::Request::get(&url))
        .await
        .map_err(|_| {
            format!(
                "Could not download {name}. Its site can't be reached, or doesn't let other \
                 sites read its files (CORS). Download it yourself, then open the file here."
            )
        })?;
    if !response.ok {
        return Err(format!(
            "Could not download {name}: its site answered with the error {}.",
            response.status
        ));
    }
    Ok(Source {
        name,
        bytes: response.bytes,
    })
}

/// Asks the user for logs, any number of them
#[cfg(not(target_arch = "wasm32"))]
pub fn pick_logs(library: &str) -> impl Future<Output = Vec<PathBuf>> {
    let dialog = rfd::AsyncFileDialog::new().set_title(format!("Add flights to {library}"));
    async move {
        let files = dialog.pick_files().await.unwrap_or_default();
        files.iter().map(|file| file.path().to_owned()).collect()
    }
}

/// Asks the user for a folder. `None` when the dialog was closed.
#[cfg(not(target_arch = "wasm32"))]
pub fn pick_folder(title: &str) -> impl Future<Output = Option<PathBuf>> {
    let dialog = rfd::AsyncFileDialog::new().set_title(title);
    async move { Some(dialog.pick_folder().await?.path().to_owned()) }
}

/// The files given, and those in the folders given and inside them that `wanted` takes by their
/// name. Hidden files and links are left out, as what can't be listed.
#[cfg(not(target_arch = "wasm32"))]
pub fn inside(given: Vec<PathBuf>, wanted: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut folders = Vec::new();
    for path in given {
        match path.is_dir() {
            true => folders.push(path),
            false => files.push(path),
        }
    }
    while let Some(folder) = folders.pop() {
        let mut entries: Vec<_> = (std::fs::read_dir(folder).into_iter().flatten().flatten())
            .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
            .collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(entry.path()),
                Ok(kind) if kind.is_file() && wanted(&entry.file_name().to_string_lossy()) => {
                    files.push(entry.path());
                }
                _ => {}
            }
        }
    }
    files
}

/// The app's own folder for what the user keeps in it, which no other computer shares
#[cfg(not(target_arch = "wasm32"))]
pub fn data_folder() -> Option<PathBuf> {
    let from = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let absolute = |path: &PathBuf| path.is_absolute();
    let base = if cfg!(target_os = "macos") {
        from("HOME")?.join("Library/Application Support")
    } else if cfg!(windows) {
        from("LOCALAPPDATA")?
    } else {
        let set = from("XDG_DATA_HOME").filter(absolute);
        set.or_else(|| Some(from("HOME")?.join(".local/share")))?
    };
    absolute(&base).then(|| base.join("com.dronerefly.app"))
}

/// The app's own folder for what can be had again: the system may empty it
#[cfg(not(target_arch = "wasm32"))]
pub fn cache_folder() -> Option<PathBuf> {
    let from = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let absolute = |path: &PathBuf| path.is_absolute();
    let folder = if cfg!(target_os = "macos") {
        from("HOME")?.join("Library/Caches/com.dronerefly.app")
    } else if cfg!(windows) {
        from("LOCALAPPDATA")?.join("com.dronerefly.app/cache")
    } else {
        let set = from("XDG_CACHE_HOME").filter(absolute);
        let base = set.or_else(|| Some(from("HOME")?.join(".cache")))?;
        base.join("com.dronerefly.app")
    };
    absolute(&folder).then_some(folder)
}

/// Shows a folder in the system's file manager
#[cfg(not(target_arch = "wasm32"))]
pub fn show_folder(folder: &std::path::Path) -> Result<(), String> {
    let program = match std::env::consts::OS {
        "macos" => "open",
        "windows" => "explorer",
        _ => "xdg-open",
    };
    run(program, |command| command.arg(folder).spawn().map(drop))
        .map_err(|error| format!("could not show {}: {error}", folder.display()))
}

/// What the file manager is called, on the button that shows a folder in it
#[cfg(not(target_arch = "wasm32"))]
pub const SHOW_FOLDER: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else {
    "Show the folder"
};

/// The name the user gave this computer, else its name on the network
#[cfg(not(target_arch = "wasm32"))]
pub fn computer_name() -> String {
    let said = |program: &str, args: &[&str]| {
        let output = run(program, |command| command.args(args).output()).ok()?;
        let name = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        (output.status.success() && !name.is_empty()).then_some(name)
    };
    let name = match std::env::consts::OS {
        "macos" => said("/usr/sbin/scutil", &["--get", "ComputerName"]),
        "windows" => std::env::var("COMPUTERNAME").ok(),
        _ => said("uname", &["-n"]),
    };
    name.unwrap_or_else(|| "this computer".to_owned())
}

#[cfg(not(target_arch = "wasm32"))]
fn run<T>(
    program: &str,
    with: impl FnOnce(&mut std::process::Command) -> std::io::Result<T>,
) -> std::io::Result<T> {
    #[expect(
        clippy::disallowed_methods,
        reason = "the system's own programs, here only"
    )]
    let mut command = std::process::Command::new(program);
    with(&mut command)
}

/// Saves a screenshot as PNG
#[cfg(not(target_arch = "wasm32"))]
pub fn write_png(path: &std::path::Path, image: &egui::ColorImage) -> Result<(), String> {
    let fail =
        |error: &dyn std::fmt::Display| format!("could not write {}: {error}", path.display());
    #[expect(clippy::disallowed_types, reason = "files are written here only")]
    let file = std::fs::File::create(path).map_err(|e| fail(&e))?;
    let [width, height] = image.resolution();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let pixels: Vec<u8> = image.pixels().iter().flat_map(|c| c.to_array()).collect();
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixels))
        .map_err(|e| fail(&e))
}
