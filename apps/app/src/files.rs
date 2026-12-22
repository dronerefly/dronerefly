//! Files in and out of the viewer: the file picker, dropped files, the exports and, natively, the
//! paths given at launch and the screenshots, or on the web the log the page's address links to. The rest of the viewer never touches the file system.

use std::future::Future;

use dronerefly_convert::Source;

/// Asks the user for a log. `None` when the dialog was closed.
pub fn pick() -> impl Future<Output = Option<Source>> {
    let dialog = rfd::AsyncFileDialog::new()
        .set_title("Open a flight log")
        .add_filter(
            "Flight log",
            &[
                "txt", "csv", "log", "tsv", "pud", "json", "gutma", "bin", "BIN", "bbl", "BBL",
                "bfl", "BFL", "refly",
            ],
        );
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

/// Asks where to save a file named `name`, then writes it: on the web, the browser downloads it.
/// The name it was saved as, `None` when the dialog was closed.
pub fn save(
    name: String,
    kind: &'static str,
    extension: &'static str,
    bytes: Vec<u8>,
) -> impl Future<Output = Result<Option<String>, String>> {
    let dialog = rfd::AsyncFileDialog::new()
        .set_title("Export the flight")
        .set_file_name(&name)
        .add_filter(kind, &[extension]);
    async move {
        let Some(file) = dialog.save_file().await else {
            return Ok(None);
        };
        file.write(&bytes)
            .await
            .map_err(|error| format!("could not write {}: {error}", file.file_name()))?;
        Ok(Some(file.file_name()))
    }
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
