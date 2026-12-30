//! What the map asks of its platform. The map fetches nothing and starts no thread, so that it
//! runs alike in an app, in the browser and without a window: its platform fetches the tiles,
//! runs its work off the UI thread where there are threads, and draws a frame when asked to.
//! Whoever shows the map gives it one.

use std::future::Future;
use std::pin::Pin;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use crate::geo::TileId;
use crate::raster::{self, Raster, RasterTile};

/// Requests at once to a tile server
pub const PARALLEL: usize = 16;

/// Why a tile didn't come
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The server has no such tile: asking again gives the same
    Missing,
    /// The request failed, for now
    Failed(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Missing => f.write_str("no such tile"),
            Failure::Failed(error) => f.write_str(error),
        }
    }
}

/// What goes to the scene's work: `Send` on native targets, anything on the web, where there
/// are no threads
#[cfg(not(target_arch = "wasm32"))]
pub trait MaybeSend: Send {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Send> MaybeSend for T {}
#[cfg(target_arch = "wasm32")]
pub trait MaybeSend {}
#[cfg(target_arch = "wasm32")]
impl<T> MaybeSend for T {}

/// What the scene's work shares: `Sync` on native targets, anything on the web
#[cfg(not(target_arch = "wasm32"))]
pub trait MaybeSync: Sync {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Sync> MaybeSync for T {}
#[cfg(target_arch = "wasm32")]
pub trait MaybeSync {}
#[cfg(target_arch = "wasm32")]
impl<T> MaybeSync for T {}

/// Work of the scene, which ends by itself
#[cfg(not(target_arch = "wasm32"))]
pub type Work = Pin<Box<dyn Future<Output = ()> + Send>>;
#[cfg(target_arch = "wasm32")]
pub type Work = Pin<Box<dyn Future<Output = ()>>>;

/// What is at an address, on its way
#[cfg(not(target_arch = "wasm32"))]
pub type Fetching = Pin<Box<dyn Future<Output = Result<Vec<u8>, Failure>> + Send>>;
#[cfg(target_arch = "wasm32")]
pub type Fetching = Pin<Box<dyn Future<Output = Result<Vec<u8>, Failure>>>>;

/// A tile's image on its way to be decoded
#[cfg(not(target_arch = "wasm32"))]
pub type Decoding = Pin<Box<dyn Future<Output = Option<RasterTile>> + Send>>;
#[cfg(target_arch = "wasm32")]
pub type Decoding = Pin<Box<dyn Future<Output = Option<RasterTile>>>>;

/// The platform of the map
pub trait Platform: MaybeSend + MaybeSync {
    /// What is at an address: awaited in work given to [`Platform::spawn`]
    fn fetch(&self, url: String) -> Fetching;

    /// Runs work to its end off the UI thread: on a thread where there are threads, else
    /// between the frames
    fn spawn(&self, work: Work);

    /// Awaited here and there in long work given to [`Platform::spawn`]: lets the frames through
    /// where that work holds them up, as on the web, and does nothing where it is on a thread
    fn pause(&self) -> Work {
        Box::pin(std::future::ready(()))
    }

    /// Asks for a frame after a while, at once for none: something came, or is to be asked
    /// for again
    fn wake(&self, after: Duration);

    /// Decodes a tile's image, in work given to [`Platform::spawn`]: there by default. Where
    /// that work holds up the frames, as on the web, elsewhere: the frames of a turning map
    /// waited for the images of the tiles coming in sight.
    fn decode(&self, raster: Raster, id: TileId, bytes: Vec<u8>) -> Decoding {
        Box::pin(async move { raster::decode(raster, id, &bytes) })
    }
}

/// How a job ended: its output, or why it failed
pub type Ended<T> = Result<T, String>;

/// Jobs the platform runs, each ending with one result, taken at a frame by who started it: a job
/// that panics, or that the platform drops, ends with an error instead
pub struct Jobs<T> {
    platform: Arc<dyn Platform>,
    sender: Sender<Ended<T>>,
    receiver: Receiver<Ended<T>>,
    running: usize,
}

impl<T: MaybeSend + 'static> Jobs<T> {
    pub fn new(platform: &Arc<dyn Platform>) -> Self {
        let (sender, receiver) = channel();
        Jobs {
            platform: platform.clone(),
            sender,
            receiver,
            running: 0,
        }
    }

    /// Whether a job is running
    pub fn is_busy(&self) -> bool {
        self.running > 0
    }

    /// Runs `future`; its output comes back through [`Jobs::poll`], or an error if it panics
    pub fn spawn<F>(&mut self, future: F)
    where
        F: Future<Output = T> + MaybeSend + 'static,
    {
        self.start(future, Err);
    }

    /// Like [`Jobs::spawn`], but a panic ends the job with what `failed` makes of its message
    pub fn spawn_or<F, E>(&mut self, future: F, failed: E)
    where
        F: Future<Output = T> + MaybeSend + 'static,
        E: FnOnce(String) -> T + MaybeSend + 'static,
    {
        self.start(future, move |message| Ok(failed(message)));
    }

    fn start<F, E>(&mut self, future: F, failed: E)
    where
        F: Future<Output = T> + MaybeSend + 'static,
        E: FnOnce(String) -> Ended<T> + MaybeSend + 'static,
    {
        self.running += 1;
        let mut end = End {
            to: Some((self.sender.clone(), failed)),
            platform: self.platform.clone(),
        };
        self.platform.spawn(Box::pin(async move {
            let ended = Caught(Box::pin(future)).await;
            end.with(ended);
        }));
    }

    /// The jobs that ended since the last poll
    pub fn poll(&mut self) -> Vec<Ended<T>> {
        let ended: Vec<_> = self.receiver.try_iter().collect();
        self.running -= ended.len();
        ended
    }
}

/// The end of a job: its result goes to the scene once, whatever becomes of its work
struct End<T, E: FnOnce(String) -> Ended<T>> {
    to: Option<(Sender<Ended<T>>, E)>,
    platform: Arc<dyn Platform>,
}

impl<T, E: FnOnce(String) -> Ended<T>> End<T, E> {
    fn with(&mut self, ended: Ended<T>) {
        if let Some((sender, failed)) = self.to.take() {
            // The receiver only goes away with its jobs
            let _ = sender.send(ended.or_else(failed));
            self.platform.wake(Duration::ZERO);
        }
    }
}

impl<T, E: FnOnce(String) -> Ended<T>> Drop for End<T, E> {
    fn drop(&mut self) {
        self.with(Err("the job was dropped before its end".to_owned()));
    }
}

/// A future whose panic is its end, with its message (natively: on the web a panic stops the
/// app)
struct Caught<F>(Pin<Box<F>>);

impl<F: Future> Future for Caught<F> {
    type Output = Ended<F::Output>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            use std::panic::{catch_unwind, AssertUnwindSafe};

            match catch_unwind(AssertUnwindSafe(|| self.0.as_mut().poll(cx))) {
                Ok(polled) => polled.map(Ok),
                Err(panic) => Poll::Ready(Err(panic_message(panic.as_ref()))),
            }
        }
        #[cfg(target_arch = "wasm32")]
        self.0.as_mut().poll(cx).map(Ok)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    let message = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown cause");
    format!("the job failed: {message}")
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::sync::Mutex;

    /// A platform that fetches only what it is given and runs its work when told to, on the thread of the test
    #[derive(Default)]
    pub(crate) struct Still {
        work: Mutex<Vec<Work>>,
        /// What is at some addresses; nothing is at the others
        pub(crate) answers: Mutex<std::collections::HashMap<String, Vec<u8>>>,
        /// The addresses asked for
        pub(crate) asked: Mutex<Vec<String>>,
        /// The frames asked for, each after how long
        pub(crate) woken: Mutex<Vec<Duration>>,
        /// Drops the work given rather than keep it
        pub(crate) dropping: bool,
    }

    impl Still {
        #[cfg_attr(
            target_arch = "wasm32",
            expect(
                clippy::arc_with_non_send_sync,
                reason = "on the web the work is not Send, and its platform is shared all the same"
            )
        )]
        pub(crate) fn shared() -> Arc<Still> {
            Arc::new(Still::default())
        }

        pub(crate) fn platform() -> Arc<dyn Platform> {
            Still::shared()
        }

        /// Runs the work given so far to its end
        pub(crate) fn run(&self) {
            let work = std::mem::take(&mut *self.work.lock().unwrap());
            for mut job in work {
                let mut cx = Context::from_waker(std::task::Waker::noop());
                assert!(job.as_mut().poll(&mut cx).is_ready(), "the job waits");
            }
        }
    }

    impl Platform for Still {
        fn fetch(&self, url: String) -> Fetching {
            let answer = self.answers.lock().unwrap().get(&url).cloned();
            self.asked.lock().unwrap().push(url);
            Box::pin(async { answer.ok_or_else(|| Failure::Failed("no network".to_owned())) })
        }

        fn spawn(&self, work: Work) {
            if !self.dropping {
                self.work.lock().unwrap().push(work);
            }
        }

        fn wake(&self, after: Duration) {
            self.woken.lock().unwrap().push(after);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Still;
    use super::*;

    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            clippy::arc_with_non_send_sync,
            reason = "on the web the work is not Send, and its platform is shared all the same"
        )
    )]
    fn jobs<T: MaybeSend + 'static>(still: Still) -> (Arc<Still>, Jobs<T>) {
        let still = Arc::new(still);
        let platform: Arc<dyn Platform> = still.clone();
        (still, Jobs::new(&platform))
    }

    #[test]
    fn a_job_ends_with_its_output_and_asks_for_a_frame() {
        let (still, mut jobs) = jobs(Still::default());
        jobs.spawn(async { 40 + 2 });
        assert!(jobs.is_busy());
        assert!(jobs.poll().is_empty());
        still.run();
        assert_eq!(*still.woken.lock().unwrap(), [Duration::ZERO]);
        assert_eq!(jobs.poll(), vec![Ok(42)]);
        assert!(!jobs.is_busy());
    }

    #[test]
    fn a_panic_ends_the_job_with_an_error_or_its_failure_value() {
        let (still, mut jobs) = jobs::<String>(Still::default());
        jobs.spawn(async { panic!("boom") });
        jobs.spawn_or(async { panic!("boom") }, |message| {
            format!("failed: {message}")
        });
        still.run();
        let ended = jobs.poll();
        assert!(ended[0].as_ref().unwrap_err().contains("boom"));
        assert!(ended[1].as_ref().unwrap().starts_with("failed: "));
        assert!(!jobs.is_busy());
    }

    #[test]
    fn a_job_the_platform_drops_ends_with_an_error() {
        let mut still = Still::default();
        still.dropping = true;
        let (_, mut jobs) = jobs::<u8>(still);
        jobs.spawn(async { 1 });
        let ended = jobs.poll();
        assert_eq!(ended.len(), 1);
        assert!(ended[0].as_ref().unwrap_err().contains("dropped"));
        assert!(!jobs.is_busy());
    }
}
