//! In the browser, the images of the tiles decoded in a few workers rather than between the
//! frames. What they can't decode, or all of it where they don't start, is decoded in the page.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dronerefly_map::geo::TileId;
use dronerefly_map::raster::{Raster, RasterTile, decode, pack, unpack};
use js_sys::{Array, Function, Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{MessageEvent, Worker};

use crate::worker::{self, get, object};

/// At most, whatever the machine has
const MOST: f64 = 4.0;

/// In a worker: the tile in an image, packed for the page; none if it isn't one
#[wasm_bindgen(js_name = decodeTile)]
pub fn decode_tile(raster: u8, z: u8, x: u32, y: u32, bytes: &[u8]) -> Option<Vec<u8>> {
    let tile = decode(Raster::from_number(raster)?, TileId { z, x, y }, bytes)?;
    Some(pack(&tile))
}

struct Pool {
    workers: Vec<(Worker, Cell<usize>)>,
    /// The tiles asked for: by which worker, and what takes the answer
    waiting: RefCell<HashMap<u32, (usize, Function)>>,
    next: Cell<u32>,
    broken: Cell<bool>,
}

thread_local! {
    static POOL: Option<Rc<Pool>> = Pool::start().ok().flatten();
}

impl Pool {
    fn start() -> Result<Option<Rc<Pool>>, JsValue> {
        let Some(window) = web_sys::window() else {
            return Ok(None);
        };
        // One processor is left to the page
        let count = (window.navigator().hardware_concurrency() - 1.0).clamp(1.0, MOST) as usize;
        let workers = worker::start(count)?;
        if workers.is_empty() {
            return Ok(None);
        }
        let workers = workers.into_iter().map(|w| (w, Cell::new(0))).collect();
        let pool = Rc::new(Pool {
            workers,
            waiting: RefCell::default(),
            next: Cell::new(0),
            broken: Cell::new(false),
        });
        let (told, failed) = (pool.clone(), pool.clone());
        // They last as long as the page
        let told = Closure::<dyn Fn(MessageEvent)>::new(move |event: MessageEvent| {
            told.answered(&event.data());
        })
        .into_js_value();
        let failed = Closure::<dyn Fn()>::new(move || failed.stop()).into_js_value();
        for (worker, _) in &pool.workers {
            worker.set_onmessage(Some(told.unchecked_ref()));
            worker.set_onerror(Some(failed.unchecked_ref()));
        }
        Ok(Some(pool))
    }

    fn answered(&self, answer: &JsValue) {
        if get(answer, "ready").is_some() {
            return;
        }
        let Some(n) = get(answer, "n").and_then(|n| n.as_f64()) else {
            return self.stop();
        };
        let asked = self.waiting.borrow_mut().remove(&(n as u32));
        if let Some((worker, resolve)) = asked {
            let busy = &self.workers[worker].1;
            busy.set(busy.get() - 1);
            let tile = get(answer, "answer").unwrap_or(JsValue::UNDEFINED);
            drop(resolve.call1(&JsValue::NULL, &tile));
        }
    }

    /// Nothing more goes to the workers, and what they had goes to the page
    fn stop(&self) {
        self.broken.set(true);
        for (_, (_, resolve)) in self.waiting.take() {
            drop(resolve.call0(&JsValue::NULL));
        }
    }

    /// The tile packed, null for an image that isn't one; undefined when no worker decoded it
    fn ask(&self, raster: Raster, id: TileId, bytes: &[u8]) -> Result<Promise, JsValue> {
        let n = self.next.replace(self.next.get().wrapping_add(1));
        let idle = self.workers.iter().enumerate();
        let (index, (worker, busy)) = idle
            .min_by_key(|(_, (_, busy))| busy.get())
            .ok_or(JsValue::UNDEFINED)?;
        let bytes = Uint8Array::from(bytes);
        let args = Array::of5(
            &raster.number().into(),
            &id.z.into(),
            &id.x.into(),
            &id.y.into(),
            &bytes,
        );
        let message = object(&[
            ("n", &n.into()),
            ("call", &"decodeTile".into()),
            ("args", &args),
        ])?;
        worker.post_message_with_transfer(&message, &Array::of1(&bytes.buffer()))?;
        busy.set(busy.get() + 1);
        Ok(Promise::new(&mut |resolve, _| {
            self.waiting.borrow_mut().insert(n, (index, resolve));
        }))
    }
}

pub async fn decoded(raster: Raster, id: TileId, bytes: Vec<u8>) -> Option<RasterTile> {
    let pool = POOL.with(Clone::clone).filter(|pool| !pool.broken.get());
    let asked = pool.and_then(|pool| pool.ask(raster, id, &bytes).ok());
    let answer = match asked {
        Some(promise) => JsFuture::from(promise).await.ok(),
        None => None,
    };
    match answer {
        Some(answer) if answer.is_null() => None,
        Some(answer) if answer.is_instance_of::<Uint8Array>() => {
            unpack(raster, id, &answer.unchecked_into::<Uint8Array>().to_vec())
        }
        _ => decode(raster, id, &bytes),
    }
}
