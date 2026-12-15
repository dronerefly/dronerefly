//! The map's platform in the viewer: tiles from their servers, natively and in the browser,
//! its work run as the viewer's jobs, and a frame of egui when something came.

use std::sync::Arc;
use std::time::Duration;

use dronerefly_map::platform::{Failure, Fetching, Platform, Work};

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
