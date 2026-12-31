//! The map's platform in the app: its tiles from their servers, its work off the engine's thread
//! where there are threads, and a frame when something came.

use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::time::Duration;

use dronerefly_map::platform::{Failure, Fetching, Platform, Work};
#[cfg(target_arch = "wasm32")]
use dronerefly_map::{geo::TileId, platform::Decoding, raster::Raster};

/// Asks for a frame of the map: rung from any thread, heard on the engine's
#[derive(Default)]
pub struct Bell(Mutex<Rung>);

#[derive(Default)]
struct Rung {
    /// The soonest frame asked for since the last one heard
    after: Option<Duration>,
    listener: Option<Waker>,
}

impl Bell {
    pub fn ring(&self, after: Duration) {
        let mut rung = self.0.lock().unwrap();
        rung.after = Some(rung.after.map_or(after, |before| before.min(after)));
        if let Some(listener) = rung.listener.take() {
            listener.wake();
        }
    }

    /// Waits until it is rung: how long to wait then before the frame
    pub async fn heard(&self) -> Duration {
        std::future::poll_fn(|cx| {
            let mut rung = self.0.lock().unwrap();
            match rung.after.take() {
                Some(after) => Poll::Ready(after),
                None => {
                    rung.listener = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    }

    /// Waits until a frame is due. One asked for later doesn't hold back what comes before it: a
    /// tile that failed is asked for again after seconds, and the others come meanwhile.
    pub async fn due<T: Future>(&self, timer: impl Fn(Duration) -> T) {
        let mut after = self.heard().await;
        while !after.is_zero() {
            let (mut waited, mut heard) = (pin!(timer(after)), pin!(self.heard()));
            after = std::future::poll_fn(|cx| match waited.as_mut().poll(cx) {
                Poll::Ready(_) => Poll::Ready(Duration::ZERO),
                Poll::Pending => heard.as_mut().poll(cx),
            })
            .await;
        }
    }
}

/// The app as the map's platform
pub struct Host(Arc<Bell>);

impl Host {
    pub fn shared(bell: Arc<Bell>) -> Arc<dyn Platform> {
        Arc::new(Host(bell))
    }
}

impl Platform for Host {
    fn fetch(&self, url: String) -> Fetching {
        Box::pin(get(url))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn spawn(&self, work: Work) {
        workers::run(work);
    }

    #[cfg(target_arch = "wasm32")]
    fn spawn(&self, work: Work) {
        wasm_bindgen_futures::spawn_local(work);
    }

    fn wake(&self, after: Duration) {
        self.0.ring(after);
    }

    /// The browser draws and answers the user before the next timer
    #[cfg(target_arch = "wasm32")]
    fn pause(&self) -> Work {
        use js_sys::{Function, Promise};
        let next = Promise::new(&mut |resolve: Function, _| {
            let later = web_sys::window().map(|w| w.set_timeout_with_callback(&resolve));
            if !matches!(later, Some(Ok(_))) {
                drop(resolve.call0(&wasm_bindgen::JsValue::NULL));
            }
        });
        Box::pin(async {
            drop(wasm_bindgen_futures::JsFuture::from(next).await);
        })
    }

    #[cfg(target_arch = "wasm32")]
    fn decode(&self, raster: Raster, id: TileId, bytes: Vec<u8>) -> Decoding {
        Box::pin(crate::decoder::decoded(raster, id, bytes))
    }
}

/// The threads of the map's work, each on one piece of it at a time
#[cfg(not(target_arch = "wasm32"))]
mod workers {
    use std::sync::{Arc, LazyLock, Mutex, mpsc};

    use dronerefly_map::platform::{PARALLEL, Work};

    static QUEUE: LazyLock<mpsc::Sender<Work>> = LazyLock::new(|| {
        let (sender, receiver) = mpsc::channel::<Work>();
        let receiver = Arc::new(Mutex::new(receiver));
        for _ in 0..PARALLEL {
            let receiver = receiver.clone();
            std::thread::spawn(move || {
                loop {
                    let work = receiver.lock().unwrap().recv();
                    match work {
                        Ok(work) => pollster::block_on(work),
                        Err(_) => return,
                    }
                }
            });
        }
        sender
    });

    pub fn run(work: Work) {
        // The threads never end, so there is always one to take it
        let _ = QUEUE.send(work);
    }
}

/// What came of a request, by its status
fn outcome(status: u16, body: Vec<u8>) -> Result<Vec<u8>, Failure> {
    match status {
        204 | 404 | 410 => Err(Failure::Missing),
        200..=299 => Ok(body),
        _ => Err(Failure::Failed(format!("status {status}"))),
    }
}

async fn get(url: String) -> Result<Vec<u8>, Failure> {
    let (status, body) = ask(url).await.map_err(Failure::Failed)?;
    outcome(status, body)
}

/// The tests reach no server: the land is flat, nothing is on it, and one token is good
#[cfg(test)]
pub async fn ask(url: String) -> Result<(u16, Vec<u8>), String> {
    if let Some((_, token)) = url.split_once("access_token=") {
        return Ok((if token == "pk.good" { 200 } else { 401 }, Vec::new()));
    }
    if !url.contains("mapterhorn") {
        return Ok((404, Vec::new()));
    }
    let flat = image::RgbImage::from_pixel(8, 8, image::Rgb([128, 100, 0]));
    let mut tile = std::io::Cursor::new(Vec::new());
    let written = flat.write_to(&mut tile, image::ImageFormat::WebP);
    written.map_err(|error| error.to_string())?;
    Ok((200, tile.into_inner()))
}

/// The status and the body an address answers with
#[cfg(all(target_arch = "wasm32", not(test)))]
pub async fn ask(url: String) -> Result<(u16, Vec<u8>), String> {
    let response = ehttp::fetch_async(ehttp::Request::get(url)).await?;
    Ok((response.status, response.bytes))
}

/// The status and the body an address answers with, through one agent for all, which keeps its
/// connections open. It holds its thread meanwhile
#[cfg(all(not(target_arch = "wasm32"), not(test)))]
pub async fn ask(url: String) -> Result<(u16, Vec<u8>), String> {
    static AGENT: std::sync::LazyLock<ureq::Agent> = std::sync::LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .max_idle_connections_per_host(dronerefly_map::platform::PARALLEL)
            .build()
            .into()
    });
    let failed = |error: ureq::Error| error.to_string();
    let mut response = AGENT.get(&url).call().map_err(failed)?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(64 << 20)
        .read_to_vec()
        .map_err(failed)?;
    Ok((status, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bell_rung_twice_is_heard_once_for_the_soonest() {
        let bell = Bell::default();
        bell.ring(Duration::from_secs(2));
        bell.ring(Duration::ZERO);
        assert_eq!(pollster::block_on(bell.heard()), Duration::ZERO);
        assert_eq!(bell.0.lock().unwrap().after, None);
    }

    #[test]
    fn a_tile_that_comes_is_not_held_back_by_one_to_ask_for_again() {
        let bell = Bell::default();
        let mut cx = std::task::Context::from_waker(Waker::noop());
        let mut due = pin!(bell.due(|_| std::future::pending::<()>()));
        bell.ring(Duration::from_secs(4));
        assert!(due.as_mut().poll(&mut cx).is_pending());
        bell.ring(Duration::ZERO);
        assert!(due.as_mut().poll(&mut cx).is_ready());

        // Alone, it is waited for
        bell.ring(Duration::from_secs(4));
        pollster::block_on(bell.due(|after| {
            assert_eq!(after, Duration::from_secs(4));
            std::future::ready(())
        }));
    }

    #[test]
    fn a_missing_tile_is_no_failure_to_try_again() {
        assert_eq!(outcome(404, Vec::new()), Err(Failure::Missing));
        assert_eq!(outcome(200, vec![1]), Ok(vec![1]));
        assert!(matches!(outcome(500, Vec::new()), Err(Failure::Failed(_))));
    }
}
