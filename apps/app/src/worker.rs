//! The workers of the browser: each runs a copy of the app's own wasm, which the page compiled, and
//! calls what it exports. What NSH gives the wasm does nothing there, where nothing is shown.

use std::cell::OnceCell;

use js_sys::{Array, JSON, Object, Reflect};
use wasm_bindgen::prelude::*;
use web_sys::{Blob, BlobPropertyBag, Url, Worker, WorkerOptions, WorkerType};

/// It answers `{n, answer}` to `{n, call, args}`, `{n}` when the call fails. It says `{ready}` once
/// it can be called, `{broken}` if it never will.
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
      return glue;
    });
    ready.then(() => postMessage({ ready: true }), () => postMessage({ broken: true }));
    return;
  }
  const { n, call, args } = data;
  try {
    const answer = (await (await ready)[call](...args)) ?? null;
    postMessage({ n, answer }, answer ? [answer.buffer] : []);
  } catch {
    postMessage({ n });
  }
};
"#;

pub fn get(from: &JsValue, name: &str) -> Option<JsValue> {
    let value = Reflect::get(from, &name.into()).ok()?;
    (!value.is_undefined()).then_some(value)
}

pub fn object(fields: &[(&str, &JsValue)]) -> Result<Object, JsValue> {
    let object = Object::new();
    for (name, value) in fields {
        Reflect::set(&object, &(*name).into(), value)?;
    }
    Ok(object)
}

/// An address beside the page
pub fn beside(path: &str) -> Option<String> {
    let base = web_sys::window()?.document()?.base_uri().ok()??;
    Some(Url::new_with_base(path, &base).ok()?.href())
}

/// The address of the JS of the app's wasm, which the page of the package tells
fn glue() -> Option<String> {
    let document = web_sys::window()?.document()?;
    let app = document.get_element_by_id("nsh-app")?.text_content()?;
    beside(&get(&JSON::parse(&app).ok()?, "glue")?.as_string()?)
}

/// The address of their script, one for the life of the page
fn script() -> Result<String, JsValue> {
    thread_local!(static ADDRESS: OnceCell<String> = const { OnceCell::new() });
    ADDRESS.with(|address| {
        if let Some(address) = address.get() {
            return Ok(address.clone());
        }
        let kind = BlobPropertyBag::new();
        kind.set_type("text/javascript");
        let script = Blob::new_with_str_sequence_and_options(&Array::of1(&SCRIPT.into()), &kind)?;
        let made = Url::create_object_url_with_blob(&script)?;
        Ok(address.get_or_init(|| made).clone())
    })
}

/// Starts as many workers as asked; none where the page doesn't tell its wasm
pub fn start(count: usize) -> Result<Vec<Worker>, JsValue> {
    let Some(glue) = glue() else {
        return Ok(Vec::new());
    };
    let script = script()?;
    let options = WorkerOptions::new();
    options.set_type(WorkerType::Module);
    let start = object(&[("wasm", &wasm_bindgen::module()), ("glue", &glue.into())])?;
    (0..count)
        .map(|_| {
            let worker = Worker::new_with_options(&script, &options)?;
            worker.post_message(&start)?;
            Ok(worker)
        })
        .collect()
}
