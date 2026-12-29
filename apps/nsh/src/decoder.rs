//! In the browser, the images of the tiles decoded in a few workers rather than between the
//! frames: the page compiled the wasm, and each worker only instantiates its module. What they
//! can't decode, or all of it where they don't start, is decoded in the page.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dronerefly_map::geo::TileId;
use dronerefly_map::raster::{Raster, RasterTile, decode, pack, unpack};
use js_sys::{Array, Function, JSON, Object, Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, BlobPropertyBag, MessageEvent, Url, Worker, WorkerOptions, WorkerType};

/// At most, whatever the machine has
const MOST: f64 = 4.0;

/// What each worker runs: the app's own wasm, without the player of NSH. What the player gives
/// the wasm does nothing here, where only the tiles are decoded.
const SCRIPT: &str = r#"
let ready;
onmessage = async ({ data }) => {
  if (data.wasm) {
    ready = import(data.glue).then(async (glue) => {
      const imports = glue.__nsh_imports();
      for (const { module, name, kind } of WebAssembly.Module.imports(data.wasm)) {
        if (kind === "function") (imports[module] ??= {})[name] ??= () => 0;
      }
      glue.__nsh_finalize(await WebAssembly.instantiate(data.wasm, imports), data.wasm);
      return glue.decodeTile;
    });
    ready.catch(() => postMessage({ broken: true }));
    return;
  }
  const { n, raster, z, x, y, bytes } = data;
  try {
    const tile = (await ready)(raster, z, x, y, bytes) ?? null;
    postMessage({ n, tile }, tile ? [tile.buffer] : []);
  } catch {
    postMessage({ n });
  }
};
"#;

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

fn get(from: &JsValue, name: &str) -> Option<JsValue> {
    let value = Reflect::get(from, &name.into()).ok()?;
    (!value.is_undefined()).then_some(value)
}

fn object(fields: &[(&str, &JsValue)]) -> Result<Object, JsValue> {
    let object = Object::new();
    for (name, value) in fields {
        Reflect::set(&object, &(*name).into(), value)?;
    }
    Ok(object)
}

/// The address of the JS of the app's wasm, which the page of the package tells
fn glue() -> Option<String> {
    let document = web_sys::window()?.document()?;
    let app = document.get_element_by_id("nsh-app")?.text_content()?;
    let glue = get(&JSON::parse(&app).ok()?, "glue")?.as_string()?;
    let base = document.base_uri().ok()??;
    Some(Url::new_with_base(&glue, &base).ok()?.href())
}

impl Pool {
    fn start() -> Result<Option<Rc<Pool>>, JsValue> {
        let (Some(window), Some(glue)) = (web_sys::window(), glue()) else {
            return Ok(None);
        };
        let kind = BlobPropertyBag::new();
        kind.set_type("text/javascript");
        let script = Blob::new_with_str_sequence_and_options(&Array::of1(&SCRIPT.into()), &kind)?;
        let script = Url::create_object_url_with_blob(&script)?;
        let options = WorkerOptions::new();
        options.set_type(WorkerType::Module);
        // One processor is left to the page
        let count = (window.navigator().hardware_concurrency() - 1.0).clamp(1.0, MOST) as usize;
        let start = object(&[("wasm", &wasm_bindgen::module()), ("glue", &glue.into())])?;
        let mut workers = Vec::new();
        for _ in 0..count {
            let worker = Worker::new_with_options(&script, &options)?;
            worker.post_message(&start)?;
            workers.push((worker, Cell::new(0)));
        }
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
        let Some(n) = get(answer, "n").and_then(|n| n.as_f64()) else {
            return self.stop();
        };
        let asked = self.waiting.borrow_mut().remove(&(n as u32));
        if let Some((worker, resolve)) = asked {
            let busy = &self.workers[worker].1;
            busy.set(busy.get() - 1);
            let tile = get(answer, "tile").unwrap_or(JsValue::UNDEFINED);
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
        let message = object(&[
            ("n", &n.into()),
            ("raster", &raster.number().into()),
            ("z", &id.z.into()),
            ("x", &id.x.into()),
            ("y", &id.y.into()),
            ("bytes", &bytes),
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
