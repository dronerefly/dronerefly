//! Files in and out of the viewer: the file picker, dropped files, the exports and, natively, the
//! paths given at launch and the screenshots, or on the web the logs the page's address links to. The rest of the viewer never touches the file system.

use std::future::Future;
use std::path::PathBuf;

use dronerefly_flight_log::Source;

/// A file the user gave, read once it is needed
#[derive(Clone)]
pub enum Given {
    /// Where it is on this computer. It may be a folder.
    #[cfg(not(target_arch = "wasm32"))]
    Path(PathBuf),
    #[cfg(target_arch = "wasm32")]
    Picked(rfd::FileHandle),
    #[cfg(target_arch = "wasm32")]
    Dropped(egui::DroppedFileHandle),
    /// Downloaded from its address
    #[cfg(target_arch = "wasm32")]
    Linked(Link),
}

impl std::fmt::Debug for Given {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Given").field(&self.name()).finish()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl From<PathBuf> for Given {
    fn from(path: PathBuf) -> Given {
        Given::Path(path)
    }
}

impl From<rfd::FileHandle> for Given {
    fn from(file: rfd::FileHandle) -> Given {
        #[cfg(not(target_arch = "wasm32"))]
        return Given::Path(file.path().to_owned());
        #[cfg(target_arch = "wasm32")]
        Given::Picked(file)
    }
}

impl From<egui::DroppedFileHandle> for Given {
    fn from(file: egui::DroppedFileHandle) -> Given {
        #[cfg(not(target_arch = "wasm32"))]
        return Given::Path(file.path().to_owned());
        #[cfg(target_arch = "wasm32")]
        Given::Dropped(file)
    }
}

impl Given {
    pub fn name(&self) -> String {
        let last = |path: &std::path::Path| {
            let name = path.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Given::Path(path) => last(path),
            #[cfg(target_arch = "wasm32")]
            Given::Picked(file) => file.file_name(),
            #[cfg(target_arch = "wasm32")]
            Given::Dropped(file) => last(file.path()),
            #[cfg(target_arch = "wasm32")]
            Given::Linked(link) => link.name.clone(),
        }
    }

    /// Its address on the web, if that is where it comes from
    pub fn link(&self) -> Option<&str> {
        match self {
            #[cfg(target_arch = "wasm32")]
            Given::Linked(link) => Some(&link.url),
            _ => None,
        }
    }

    /// Never known on the web, where a folder fails when it is read
    pub fn is_folder(&self) -> bool {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Given::Path(path) => path.is_dir(),
            #[cfg(target_arch = "wasm32")]
            _ => false,
        }
    }

    pub async fn read(self) -> Result<Source, String> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Given::Path(path) => read(path).await,
            #[cfg(target_arch = "wasm32")]
            Given::Picked(file) => Ok(Source {
                name: file.file_name(),
                bytes: file.read().await,
            }),
            #[cfg(target_arch = "wasm32")]
            Given::Dropped(ref file) => {
                let name = self.name();
                let bytes = file.bytes_async().await;
                let bytes = bytes.map_err(|error| format!("could not read {name}: {error}"))?;
                Ok(Source { name, bytes })
            }
            #[cfg(target_arch = "wasm32")]
            Given::Linked(link) => fetch(link).await.map_err(|why| why.to_string()),
        }
    }
}

/// Asks the user for a log, or for any number of them. None when the dialog was closed.
pub fn pick(title: &str, several: bool) -> impl Future<Output = Vec<Given>> {
    // Any file: some logs have no extension, which a filter can't let through
    let dialog = rfd::AsyncFileDialog::new().set_title(title);
    async move {
        let files = match several {
            true => dialog.pick_files().await.unwrap_or_default(),
            false => dialog.pick_file().await.into_iter().collect(),
        };
        files.into_iter().map(Given::from).collect()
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
pub async fn write_new(
    folder: &std::path::Path,
    name: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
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

/// Gives a file of any kind to the browser, as [`save`] does
#[cfg(target_arch = "wasm32")]
pub async fn save_any(name: String, bytes: Vec<u8>) -> Result<Option<String>, String> {
    save(name, "", "", bytes).await
}

/// Where the browser puts what it downloads, which no page can choose
#[cfg(target_arch = "wasm32")]
pub fn pick_folder(_title: &str) -> impl Future<Output = Option<PathBuf>> {
    async { Some(PathBuf::from("your downloads")) }
}

/// Gives one of several files to the browser
#[cfg(target_arch = "wasm32")]
pub async fn write_new(
    _folder: &std::path::Path,
    name: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    save(name.to_owned(), "", "", bytes.to_vec()).await?;
    // It lets go of those that come all at once
    pause(200).await;
    Ok(PathBuf::from(name))
}

/// Lets the page draw and answer, between two parts of a long work
pub async fn breathe() {
    #[cfg(target_arch = "wasm32")]
    pause(10).await;
}

#[cfg(target_arch = "wasm32")]
pub async fn pause(milliseconds: i32) {
    let after = js_sys::Promise::new(&mut |done, _| {
        if let Some(window) = web_sys::window() {
            let _ =
                window.set_timeout_with_callback_and_timeout_and_arguments_0(&done, milliseconds);
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(after).await;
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
#[derive(Clone)]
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

/// The parameter of the page's address that links to a log. It may be there several times.
#[cfg(target_arch = "wasm32")]
const LINK: &str = "url";

/// The address of the page
#[cfg(target_arch = "wasm32")]
pub fn page() -> Option<web_sys::Url> {
    web_sys::Url::new(&web_sys::window()?.location().href().ok()?).ok()
}

/// What the address of the page links to, as it is written there
#[cfg(target_arch = "wasm32")]
fn written(page: &web_sys::Url) -> Vec<String> {
    let all = page.search_params().get_all(LINK);
    let all = all.iter().filter_map(|link| link.as_string());
    all.filter(|link| !link.trim().is_empty()).collect()
}

/// The log at an address absolute or relative to the page
#[cfg(target_arch = "wasm32")]
fn resolved(written: &str, page: &web_sys::Url) -> Option<Link> {
    Link::to(&web_sys::Url::new_with_base(written.trim(), &page.href()).ok()?)
}

/// The logs that the address of the page links to, each once, and what there isn't the address of
/// a file
#[cfg(target_arch = "wasm32")]
pub fn linked() -> (Vec<Link>, Vec<String>) {
    let Some(page) = page() else {
        return Default::default();
    };
    let (mut links, mut wrong) = (Vec::<Link>::new(), Vec::new());
    for written in written(&page) {
        match resolved(&written, &page) {
            Some(link) if links.iter().any(|other| other.url == link.url) => {}
            Some(link) => links.push(link),
            None => wrong.push(written),
        }
    }
    (links, wrong)
}

/// Makes the address of the page link to these alone
#[cfg(target_arch = "wasm32")]
fn write_links(page: &web_sys::Url, links: &[String]) {
    let asked = page.search_params();
    asked.delete(LINK);
    for link in links {
        asked.append(LINK, link);
    }
    if let Some(history) = web_sys::window().and_then(|window| window.history().ok()) {
        let state = wasm_bindgen::JsValue::NULL;
        // Refused only when asked too often: the address then stays as it was
        let _ = history.replace_state_with_url(&state, "", Some(&page.href()));
    }
}

/// Makes the address of the page link to a log that was opened, to share it or load it again. With
/// `others`, those already there stay: the library has them too.
#[cfg(target_arch = "wasm32")]
pub fn show_link(url: &str, others: bool) {
    let Some(page) = page() else {
        return;
    };
    let mut links = written(&page);
    let is_it = |link: &String| resolved(link, &page).is_some_and(|link| link.url == url);
    if links.iter().any(is_it) {
        return;
    }
    if !others {
        links.clear();
    }
    links.push(url.to_owned());
    write_links(&page, &links);
}

/// The address of the page no longer links to those that `gone` tells
#[cfg(target_arch = "wasm32")]
pub fn drop_links(gone: impl Fn(&str) -> bool) {
    let Some(page) = page() else {
        return;
    };
    let mut links = written(&page);
    let before = links.len();
    links.retain(|link| !resolved(link, &page).is_some_and(|link| gone(&link.url)));
    if links.len() < before {
        write_links(&page, &links);
    }
}

/// Why a linked log couldn't be downloaded
#[cfg(target_arch = "wasm32")]
enum NoDownload {
    /// The browser doesn't tell a site that is down from one that keeps its files from the pages
    /// of other sites
    Site,
    Status(u16),
}

#[cfg(target_arch = "wasm32")]
impl std::fmt::Display for NoDownload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoDownload::Site => f.write_str(
                "its site can't be reached, or doesn't let other sites read its files (CORS)",
            ),
            NoDownload::Status(status) => write!(f, "its site answered with the error {status}"),
        }
    }
}

#[cfg(target_arch = "wasm32")]
async fn fetch(link: Link) -> Result<Source, NoDownload> {
    let response = ehttp::fetch_async(ehttp::Request::get(&link.url)).await;
    let response = response.map_err(|_| NoDownload::Site)?;
    if !response.ok {
        return Err(NoDownload::Status(response.status));
    }
    Ok(Source {
        name: link.name,
        bytes: response.bytes,
    })
}

/// Downloads a linked log
#[cfg(target_arch = "wasm32")]
pub async fn download(link: Link) -> Result<Source, String> {
    let name = link.name.clone();
    fetch(link).await.map_err(|why| {
        let said = format!("Could not download {name}: {why}.");
        match why {
            NoDownload::Site => {
                format!("{said} Download it yourself, then open the file here.")
            }
            NoDownload::Status(_) => said,
        }
    })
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
pub fn inside(given: Vec<Given>, wanted: impl Fn(&str) -> bool) -> Vec<Given> {
    let mut files = Vec::new();
    let mut folders = Vec::new();
    for Given::Path(path) in given {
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
    files.into_iter().map(Given::Path).collect()
}

/// The files given: a page can't look inside folders
#[cfg(target_arch = "wasm32")]
pub fn inside(given: Vec<Given>, _wanted: impl Fn(&str) -> bool) -> Vec<Given> {
    given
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
