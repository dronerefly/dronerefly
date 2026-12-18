//! The map's platform in the viewer: tiles from their servers, natively and in the browser,
//! its work run as the viewer's jobs, and a frame of egui when something came.

use std::sync::Arc;
use std::time::Duration;

use dronerefly_map::platform::{Failure, Fetching, Platform, Work};
#[cfg(target_arch = "wasm32")]
use dronerefly_map::{geo::TileId, platform::Decoding, raster::Raster};

use crate::jobs;

/// The viewer as the map's platform, drawing in a context of egui
pub(crate) struct ViewerPlatform(egui::Context);

impl ViewerPlatform {
    pub(crate) fn of(ctx: &egui::Context) -> Arc<dyn Platform> {
        Arc::new(ViewerPlatform(ctx.clone()))
    }
}

impl Platform for ViewerPlatform {
    fn fetch(&self, url: String) -> Fetching {
        Box::pin(get(url))
    }

    fn spawn(&self, work: Work) {
        jobs::run(work);
    }

    fn wake(&self, after: Duration) {
        if after.is_zero() {
            self.0.request_repaint();
        } else {
            self.0.request_repaint_after(after);
        }
    }

    /// Where the host decodes, else in the work: on the page's thread, between the frames
    #[cfg(target_arch = "wasm32")]
    fn decode(&self, raster: Raster, id: TileId, bytes: Vec<u8>) -> Decoding {
        match DECODER.with_borrow(Clone::clone) {
            Some(decoder) => decoder(raster, id, bytes),
            None => Box::pin(async move { dronerefly_map::raster::decode(raster, id, &bytes) }),
        }
    }
}

/// What decodes the images of the tiles apart from the page's thread: workers of the page
#[cfg(target_arch = "wasm32")]
pub type Decoder = std::rc::Rc<dyn Fn(Raster, TileId, Vec<u8>) -> Decoding>;

#[cfg(target_arch = "wasm32")]
thread_local! {
    static DECODER: std::cell::RefCell<Option<Decoder>> = const { std::cell::RefCell::new(None) };
}

/// Has the images of the tiles decoded by `decoder`, for every map of the page from then on.
/// Without one they are decoded between the frames, which a turning map waits for.
#[cfg(target_arch = "wasm32")]
pub fn set_tile_decoder(decoder: Decoder) {
    DECODER.set(Some(decoder));
}

/// What came of a request, by its status
fn outcome(status: u16, reason: &str, body: Vec<u8>) -> Result<Vec<u8>, Failure> {
    match status {
        204 | 404 | 410 => Err(Failure::Missing),
        200..=299 => Ok(body),
        _ => Err(Failure::Failed(format!("{status} {reason}"))),
    }
}

/// Fetches an address, in a job
#[cfg(target_arch = "wasm32")]
async fn get(url: String) -> Result<Vec<u8>, Failure> {
    match ehttp::fetch_async(ehttp::Request::get(url)).await {
        Ok(response) => outcome(response.status, &response.status_text, response.bytes),
        Err(error) => Err(Failure::Failed(error)),
    }
}

/// Fetches an address, in a job: through one agent for all, which keeps its connections open,
/// so that a tile doesn't wait for a connection and its handshake of its own
#[cfg(not(target_arch = "wasm32"))]
async fn get(url: String) -> Result<Vec<u8>, Failure> {
    static AGENT: std::sync::LazyLock<ureq::Agent> = std::sync::LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .http_status_as_error(false)
            .max_idle_connections_per_host(dronerefly_map::platform::PARALLEL)
            .build()
            .into()
    });
    let mut response = AGENT
        .get(&url)
        .call()
        .map_err(|error| Failure::Failed(error.to_string()))?;
    let status = response.status();
    let body = response
        .body_mut()
        .with_config()
        .limit(64 << 20)
        .read_to_vec()
        .map_err(|error| Failure::Failed(error.to_string()))?;
    outcome(
        status.as_u16(),
        status.canonical_reason().unwrap_or(""),
        body,
    )
}
