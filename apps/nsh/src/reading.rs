//! Logs read into flights, away from what is drawn: on a thread, or in the browser in a worker
//! made for one log. The worker gives back its memory with its end, and a damaged log that stops the
//! wasm stops only the worker.

use std::sync::Arc;

use dronerefly_flight_log::{
    Error, ErrorCode, KeychainProvider, Keychains, KeychainsRequest, Log, find_local_time,
    needs_local_time,
};
use dronerefly_model::Flight;

use crate::held::NO_KEYS;

/// What came of a log
pub enum Read {
    Flight(Arc<Flight>),
    /// Its keychains must be asked for first
    Encrypted(Vec<KeychainsRequest>),
    /// In words for people
    Failed(String),
}

fn damaged(name: &str) -> String {
    format!("{name} can't be read: its data is damaged.")
}

pub fn unknown(name: &str) -> String {
    format!("{name} is not a flight log DroneRefly reads.")
}

fn told(name: &str, error: Error) -> String {
    match error.code {
        ErrorCode::UnknownFormat => unknown(name),
        _ => error.message,
    }
}

/// The flight of a log, or what it needs first
fn flight(name: &str, bytes: Vec<u8>, keychains: Option<Keychains>) -> Result<Flight, Read> {
    let failed = |error| Read::Failed(told(name, error));
    let log = Log::new(name, bytes).map_err(failed)?;
    if keychains.is_none() {
        let requests = log.requests().map_err(failed)?;
        if !requests.is_empty() {
            return Err(Read::Encrypted(requests));
        }
    }
    log.import(keychains).map_err(failed)
}

/// Reads a log, and asks DJI for its keychains when it is encrypted and none are given: they come
/// back with the flight
pub async fn read(
    name: &str,
    bytes: Arc<[u8]>,
    mut keychains: Option<Keychains>,
) -> Result<(Arc<Flight>, Option<Keychains>), String> {
    loop {
        match here::read(name.to_owned(), bytes.clone(), keychains.clone()).await {
            Read::Flight(flight) => return Ok((flight, keychains)),
            Read::Encrypted(requests) if keychains.is_none() => {
                keychains = Some(here::keychains(name, requests).await?);
            }
            Read::Encrypted(_) => return Err(damaged(name)),
            Read::Failed(why) => return Err(why),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod here {
    use dronerefly_flight_log::TimeZones;
    use nsh_core::element::blocking;

    use super::*;

    pub async fn read(name: String, bytes: Arc<[u8]>, keychains: Option<Keychains>) -> Read {
        let broken = damaged(&name);
        let reading = blocking(move || match flight(&name, bytes.to_vec(), keychains) {
            Ok(mut flight) => {
                if needs_local_time(&flight) {
                    find_local_time(&mut flight, TimeZones::bundled());
                }
                Read::Flight(flight.into())
            }
            Err(read) => read,
        });
        // A reader that panicked
        reading.await.unwrap_or(Read::Failed(broken))
    }

    pub async fn keychains(
        name: &str,
        requests: Vec<KeychainsRequest>,
    ) -> Result<Keychains, String> {
        if !crate::key::is_set() {
            return Err(format!("{name} is encrypted. {NO_KEYS}"));
        }
        let keys = crate::key::provider();
        let fetch = move || pollster::block_on(keys.fetch(&requests));
        let fetched = blocking(fetch).await;
        let fetched =
            fetched.map_err(|_| format!("DJI could not be asked for the keys of {name}."))?;
        fetched.map_err(|error| format!("{name}: {}", Error::from(error).message))
    }
}

#[cfg(target_arch = "wasm32")]
mod here {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use dronerefly_flight_log::{DjiApi, TimeZones};
    use js_sys::{Array, Function, Promise, Reflect, Uint8Array};
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::{JsFuture, future_to_promise};
    use web_sys::{MessageEvent, Response, Worker};

    use crate::packed::{pack, unpack};
    use crate::worker::{self, get, object};

    use super::*;

    /// The kinds of answers of a worker, as their first byte
    const FLIGHT: u8 = 0;
    const ENCRYPTED: u8 = 1;
    const FAILED: u8 = 2;

    /// In a worker: reads a log, for the page to take with [`taken`]
    #[wasm_bindgen(js_name = readLog)]
    pub fn read_log(name: String, bytes: Vec<u8>, keychains: Option<String>) -> Vec<u8> {
        let keychains = keychains.and_then(|json| serde_json::from_str(&json).ok());
        let answer = |kind: u8, rest: Vec<u8>| [vec![kind], rest].concat();
        match flight(&name, bytes, keychains) {
            Ok(flight) => answer(FLIGHT, pack(&flight.data())),
            Err(Read::Encrypted(_)) => answer(ENCRYPTED, Vec::new()),
            Err(Read::Failed(why)) => answer(FAILED, why.into_bytes()),
            Err(Read::Flight(_)) => Vec::new(),
        }
    }

    fn taken(answer: &[u8], name: &str, log: &[u8]) -> Option<Read> {
        let (kind, rest) = answer.split_first()?;
        Some(match *kind {
            FLIGHT => Read::Flight(Flight::try_new(unpack(rest)?).ok()?.into()),
            // The worker found them without harm: a small read of the start of the log
            ENCRYPTED => Read::Encrypted(Log::new(name, log.to_vec()).ok()?.requests().ok()?),
            _ => Read::Failed(String::from_utf8(rest.to_vec()).ok()?),
        })
    }

    /// The map of the time zones, a file beside the app
    enum Zones {
        /// Its bytes, asked for by the first flight that needs them
        Asked(Promise),
        Here(Rc<TimeZones>),
    }

    thread_local! {
        /// Had once, for all the flights: a worker would ask for it at each log
        static ZONES: RefCell<Option<Zones>> = const { RefCell::new(None) };
    }

    async fn zones() -> Option<Rc<TimeZones>> {
        let asked = ZONES.with_borrow_mut(|zones| match zones {
            Some(Zones::Here(zones)) => Err(zones.clone()),
            Some(Zones::Asked(bytes)) => Ok(bytes.clone()),
            None => {
                let bytes = future_to_promise(async {
                    let url = worker::beside("timezones.tzb").ok_or(JsValue::UNDEFINED)?;
                    fetched(&url).await
                });
                *zones = Some(Zones::Asked(bytes.clone()));
                Ok(bytes)
            }
        });
        let bytes = match asked {
            Ok(bytes) => JsFuture::from(bytes).await,
            Err(zones) => return Some(zones),
        };
        ZONES.with_borrow_mut(|zones| {
            // Another flight waited for it too
            if let Some(Zones::Here(zones)) = zones {
                return Some(zones.clone());
            }
            let read = bytes.ok().and_then(|bytes| {
                let bytes = Uint8Array::new(&bytes).to_vec();
                TimeZones::from_bytes(bytes).ok().map(Rc::new)
            });
            // Asked for again by the next flight if it couldn't be had
            *zones = read.clone().map(Zones::Here);
            read
        })
    }

    /// Without the map of the time zones, the dates stay in UTC
    async fn with_local_time(read: Read) -> Read {
        match read {
            Read::Flight(mut flight) if needs_local_time(&flight) => {
                if let Some(zones) = zones().await {
                    find_local_time(Arc::make_mut(&mut flight), &zones);
                }
                Read::Flight(flight)
            }
            read => read,
        }
    }

    async fn fetched(url: &str) -> Result<JsValue, JsValue> {
        let global = js_sys::global();
        let fetch: Function = Reflect::get(&global, &"fetch".into())?.dyn_into()?;
        let response = Promise::from(fetch.call1(&global, &url.into())?);
        let response: Response = JsFuture::from(response).await?.dyn_into()?;
        if !response.ok() {
            return Err(JsValue::UNDEFINED);
        }
        JsFuture::from(response.array_buffer()?).await
    }

    /// Ends with what waits for its answer
    struct Running {
        worker: Worker,
        _listeners: [Closure<dyn Fn(MessageEvent)>; 2],
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.worker.terminate();
        }
    }

    enum Answer {
        Read(Read),
        /// The log stopped it
        Stopped,
        /// It can't run here
        NoWorker,
    }

    async fn in_a_worker(
        name: &str,
        bytes: &[u8],
        keychains: Option<&Keychains>,
    ) -> Result<Answer, JsValue> {
        let Some(worker) = worker::start(1)?.pop() else {
            return Ok(Answer::NoWorker);
        };
        let ready = Rc::new(Cell::new(false));
        let mut settle = None;
        let answered = Promise::new(&mut |resolve, _| settle = Some(resolve));
        let settle = settle.ok_or(JsValue::UNDEFINED)?;
        let (told, done) = (ready.clone(), settle.clone());
        let told = Closure::<dyn Fn(MessageEvent)>::new(move |event: MessageEvent| {
            let message = event.data();
            if get(&message, "ready").is_some() {
                return told.set(true);
            }
            let answer = get(&message, "answer").unwrap_or(JsValue::UNDEFINED);
            drop(done.call1(&JsValue::NULL, &answer));
        });
        let failed = Closure::<dyn Fn(MessageEvent)>::new(move |_| {
            drop(settle.call0(&JsValue::NULL));
        });
        worker.set_onmessage(Some(told.as_ref().unchecked_ref()));
        worker.set_onerror(Some(failed.as_ref().unchecked_ref()));
        let running = Running {
            worker,
            _listeners: [told, failed],
        };
        let log = Uint8Array::from(bytes);
        let text = |text: Option<String>| text.map_or(JsValue::UNDEFINED, JsValue::from);
        let keychains = keychains.and_then(|kept| serde_json::to_string(kept).ok());
        let args = Array::of3(&name.into(), &log, &text(keychains));
        let message = object(&[
            ("n", &0.into()),
            ("call", &"readLog".into()),
            ("args", &args),
        ])?;
        let moved = Array::of1(&log.buffer());
        (running.worker).post_message_with_transfer(&message, &moved)?;
        let answer = JsFuture::from(answered).await?;
        drop(running);
        Ok(match answer.dyn_into::<Uint8Array>() {
            Ok(answer) => {
                taken(&answer.to_vec(), name, bytes).map_or(Answer::Stopped, Answer::Read)
            }
            Err(_) if ready.get() => Answer::Stopped,
            Err(_) => Answer::NoWorker,
        })
    }

    pub async fn read(name: String, bytes: Arc<[u8]>, keychains: Option<Keychains>) -> Read {
        let read = match in_a_worker(&name, &bytes, keychains.as_ref()).await {
            Ok(Answer::Read(read)) => read,
            Ok(Answer::Stopped) => Read::Failed(damaged(&name)),
            Ok(Answer::NoWorker) | Err(_) => match flight(&name, bytes.to_vec(), keychains) {
                Ok(flight) => Read::Flight(flight.into()),
                Err(read) => read,
            },
        };
        with_local_time(read).await
    }

    /// DJI refuses the pages of other sites: the app's own server asks, with its key. Why it
    /// didn't is of no help to who opens the log.
    pub async fn keychains(
        name: &str,
        requests: Vec<KeychainsRequest>,
    ) -> Result<Keychains, String> {
        let api = DjiApi::new("").with_endpoint("/dji-api/keychains");
        let fetched = api.fetch(&requests).await;
        fetched.map_err(|_| format!("{name} is encrypted. {NO_KEYS}"))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");
        std::fs::read(format!("{folder}/{name}")).unwrap()
    }

    #[test]
    fn a_log_gives_its_flight() {
        let flight = flight("v11_spark.txt", fixture("v11_spark.txt"), None);
        assert!(flight.is_ok_and(|flight| flight.summary.duration > 0.0));
    }

    #[test]
    fn an_encrypted_log_asks_for_its_keychains() {
        let name = "v14_mini4pro.txt";
        let asked = flight(name, fixture(name), None);
        assert!(matches!(asked, Err(Read::Encrypted(requests)) if !requests.is_empty()));
        let keychains = fixture("v14_mini4pro.keychains.json");
        let keychains = serde_json::from_slice(&keychains).unwrap();
        assert!(flight(name, fixture(name), Some(keychains)).is_ok());
    }

    #[test]
    fn a_file_that_is_no_log_is_told_by_its_name() {
        let Err(Read::Failed(why)) = flight("notes.md", b"# Notes".to_vec(), None) else {
            panic!("not a log");
        };
        assert_eq!(why, "notes.md is not a flight log DroneRefly reads.");
    }
}
