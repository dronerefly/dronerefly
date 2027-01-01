//! The classes wasm-bindgen gives JavaScript: what `js/index.js` writes the API of
//! `js/index.d.ts` with. Options and settings go as JSON, merged and checked here.

mod along;
mod canvas;
mod gpu;
mod map;
mod page;
mod paint;
mod state;
mod tiles;
mod view;
mod wake;

use dronerefly_flight_drawing::map::scene::Scene;
use dronerefly_flight_drawing::time::shown;
use dronerefly_format::FileError;
use dronerefly_model::json;
use dronerefly_session::{Call, Dispatched};
use serde_json::Value;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::options::{self, Kind};
use crate::settings;
use gpu::Gpu;
use page::{has_page, js_error, selection, start, to_js, with_page, Slot};

fn destroyed() -> JsValue {
    js_error("destroyed", "this viewer was destroyed")
}

/// What JavaScript gave, as JSON: none for `undefined`
fn from_js(value: JsValue) -> Result<Value, JsValue> {
    if value.is_undefined() || value.is_null() {
        return Ok(Value::Object(Default::default()));
    }
    serde_wasm_bindgen::from_value(value).map_err(|error| js_error("options", &error.to_string()))
}

/// A viewer: its flight, its clock and its views. The page's engine starts with the first.
#[wasm_bindgen(js_name = createViewer)]
pub async fn create_viewer(given: JsValue) -> Result<Viewer, JsValue> {
    let mut given = from_js(given)?;
    let elevation =
        settings::take_elevation(&mut given).map_err(|error| js_error("options", &error))?;
    let backend =
        settings::take_backend(&mut given).map_err(|error| js_error("options", &error))?;
    let merged = options::merge(&settings::defaults(), &given);
    let checked = settings::check(&merged).map_err(|error| js_error("options", &error))?;
    if !has_page() {
        // A panic says where in the console, before the trap
        std::panic::set_hook(Box::new(|info| {
            web_sys::console::error_1(&info.to_string().into())
        }));
        let gpu = Gpu::new(backend)
            .await
            .map_err(|error| js_error("no_gpu", &error))?;
        if let Err(error) = paint::load_fonts().await {
            web_sys::console::warn_2(&"the fonts of the views didn't load".into(), &error);
        }
        start(gpu);
    } else if let Some(asked) = backend {
        // One engine draws the page: the first viewer chose
        let drawn = with_page(|page| page.backend()).unwrap_or(asked);
        if drawn != asked {
            let warning = format!("the page already draws with {}", drawn.name());
            web_sys::console::warn_1(&warning.into());
        }
    }
    let id = with_page(|page| page.add(merged, checked, elevation));
    id.map(|id| Viewer { id }).ok_or_else(destroyed)
}

#[wasm_bindgen]
pub struct Viewer {
    id: u32,
}

impl Viewer {
    fn with<R>(&self, f: impl FnOnce(&mut Slot) -> R) -> Result<R, JsValue> {
        with_page(|page| page.slot(self.id).map(f))
            .flatten()
            .ok_or_else(destroyed)
    }
}

#[wasm_bindgen]
impl Viewer {
    /// Replaces the flight with that of a `.refly`; `utc_offset` for a file that doesn't tell
    pub fn open(&self, refly: &[u8], utc_offset: Option<f64>) -> Result<(), JsValue> {
        let mut flight = dronerefly_format::read(refly).map_err(|error| {
            let code = match error {
                FileError::NotAFlight => "unknown_format",
                FileError::TooRecent { .. } => "unsupported_version",
                _ => "damaged",
            };
            js_error(code, &error.to_string())
        })?;
        if let (None, Some(offset)) = (flight.meta.utc_offset, utc_offset) {
            flight.meta.utc_offset = Some(offset.round() as i32);
        }
        self.with(|slot| {
            slot.state.open(flight);
            slot.all_due();
        })
    }

    pub fn close(&self) -> Result<(), JsValue> {
        self.with(|slot| {
            slot.state.close();
            slot.all_due();
        })
    }

    /// The flight's `meta`, `summary` and `events`, as `@dronerefly/flight-log` gives them
    pub fn flight(&self) -> Result<JsValue, JsValue> {
        self.with(|slot| {
            let flight = slot.state.session.flight();
            flight.map_or(JsValue::NULL, |flight| {
                to_js(&serde_json::json!({
                    "meta": json::meta(&flight.meta),
                    "summary": json::summary(&flight.summary),
                    "events": json::events(flight),
                }))
            })
        })
    }

    /// Its `analysis`: the ground, once known, gives the altitude the log lacks
    pub fn analysis(&self) -> Result<JsValue, JsValue> {
        self.with(|slot| {
            let analysis = slot.state.session.analysis();
            analysis.map_or(JsValue::NULL, |analysis| to_js(&json::analysis(&analysis)))
        })
    }

    /// Runs a command of the session that answers at once: its result as JSON
    pub fn call(&self, id: &str, params: JsValue) -> Result<JsValue, JsValue> {
        let call = Call::new(id, from_js(params)?);
        let result = self.with(|slot| {
            let t = slot.state.session.playhead();
            let result = match slot.state.session.dispatch(call) {
                Dispatched::Done(result) => {
                    result.map_err(|e| js_error("internal", &e.for_people()))
                }
                Dispatched::Work(_) => {
                    Err(js_error("internal", "this command doesn't answer at once"))
                }
            };
            // The page moved it: the charts show where
            if slot.state.session.playhead() != t {
                slot.state.follow();
            }
            slot.all_due();
            result
        })?;
        result.map(|value| to_js(&value))
    }

    /// "webgpu" or "webgl": what the page's views are drawn with
    #[wasm_bindgen(getter)]
    pub fn backend(&self) -> String {
        with_page(|page| page.backend().name())
            .unwrap_or("webgpu")
            .to_string()
    }

    #[wasm_bindgen(getter, js_name = hasFlight)]
    pub fn has_flight(&self) -> bool {
        self.with(|slot| slot.state.session.flight().is_some())
            .unwrap_or(false)
    }

    #[wasm_bindgen(getter)]
    pub fn time(&self) -> f64 {
        self.with(|slot| slot.state.session.playhead())
            .unwrap_or(0.0)
    }

    #[wasm_bindgen(getter)]
    pub fn playing(&self) -> bool {
        self.with(|slot| slot.state.session.is_playing())
            .unwrap_or(false)
    }

    #[wasm_bindgen(getter)]
    pub fn speed(&self) -> f64 {
        self.with(|slot| slot.state.session.speed()).unwrap_or(1.0)
    }

    /// `[from, to]`, or null
    #[wasm_bindgen(getter)]
    pub fn selection(&self) -> JsValue {
        self.with(|slot| selection(&slot.state))
            .unwrap_or(JsValue::NULL)
    }

    /// `[from, to]`, the time the charts and the states show, or null without a flight
    #[wasm_bindgen(getter)]
    pub fn range(&self) -> JsValue {
        let range = self.with(|slot| {
            let has_flight = slot.state.session.flight().is_some();
            has_flight.then_some(slot.state.range)
        });
        range.ok().flatten().map_or(JsValue::NULL, |(from, to)| {
            js_sys::Array::of2(&from.into(), &to.into()).into()
        })
    }

    /// Shows the time between two, kept within the flight
    pub fn show(&self, from: f64, to: f64) -> Result<(), JsValue> {
        if !(from.is_finite() && to.is_finite() && from < to) {
            let error = "the range is two times, the first before the second";
            return Err(js_error("options", error));
        }
        self.with(|slot| {
            slot.state.range = shown(from, to, slot.state.session.end());
            slot.all_due();
        })
    }

    /// Every setting, with its default if not given
    pub fn settings(&self) -> Result<JsValue, JsValue> {
        self.with(|slot| to_js(&slot.settings))
    }

    /// Settings merged over the current ones: none changes if one is wrong
    pub fn set(&self, given: JsValue) -> Result<(), JsValue> {
        let given = from_js(given)?;
        self.with(|slot| {
            let merged = options::merge(&slot.settings, &given);
            slot.state.settings = settings::check(&merged)?;
            slot.state.changes += 1;
            slot.settings = merged;
            slot.all_due();
            Ok(())
        })?
        .map_err(|error: String| js_error("options", &error))
    }

    /// Draws a view in a canvas, sized by the page: its id
    pub fn mount(
        &self,
        canvas: HtmlCanvasElement,
        kind: &str,
        given: JsValue,
    ) -> Result<u32, JsValue> {
        let Some(of_kind) = Kind::from_name(kind) else {
            return Err(js_error("options", &format!("no view `{kind}`")));
        };
        let given = from_js(given)?;
        let mounted = with_page(|page| page.mount(self.id, canvas, of_kind, &given));
        mounted
            .ok_or_else(destroyed)?
            .map_err(|error| js_error("options", &error))
    }

    /// Leaves the canvas of a view to the page
    pub fn unmount(&self, view: u32) {
        with_page(|page| page.unmount(self.id, view));
    }

    /// Every option of a view, with its default if not given
    pub fn options(&self, view: u32) -> Result<JsValue, JsValue> {
        let read = self.with(|slot| slot.read(view))?;
        read.map(|options| to_js(&options)).ok_or_else(destroyed)
    }

    /// Options merged over those of a view: none changes if one is wrong
    #[wasm_bindgen(js_name = setOptions)]
    pub fn set_options(&self, view: u32, given: JsValue) -> Result<(), JsValue> {
        let given = from_js(given)?;
        self.with(|slot| slot.set_options(view, &given))?
            .map_err(|error| js_error("options", &error))
    }

    /// A map back to the whole flight
    pub fn fit(&self, view: u32) -> Result<(), JsValue> {
        self.scene(view, Scene::fit)
    }

    /// A map nearer for a factor above 1
    #[wasm_bindgen(js_name = zoomBy)]
    pub fn zoom_by(&self, view: u32, factor: f32) -> Result<(), JsValue> {
        if !(factor.is_finite() && factor > 0.0) {
            return Err(js_error("options", "the factor is a number above 0"));
        }
        // The scene's own factor is that of the distance
        self.scene(view, |scene| scene.zoom(1.0 / factor))
    }

    /// What the flight and its ground can show, for the host's menus: null with no flight
    #[wasm_bindgen(getter)]
    pub fn available(&self) -> Result<JsValue, JsValue> {
        self.with(|slot| match slot.state.session.channels() {
            Some(channels) => to_js(&options::available(&channels)),
            None => JsValue::NULL,
        })
    }

    /// What hears the viewer's events, called with their type and value: one at a time
    #[wasm_bindgen(js_name = onEvent)]
    pub fn on_event(&self, listener: Option<js_sys::Function>) -> Result<(), JsValue> {
        self.with(|slot| slot.listener = listener)
    }

    /// Leaves every canvas, and frees the flight
    pub fn destroy(&self) {
        with_page(|page| page.slots.retain(|slot| slot.id != self.id));
    }
}

impl Viewer {
    fn scene(&self, view: u32, f: impl FnOnce(&mut Scene)) -> Result<(), JsValue> {
        self.with(|slot| {
            let map = slot.canvas(view).and_then(|canvas| canvas.view.map());
            if let Some(scene) = map.and_then(|map| map.scene()) {
                f(scene);
                slot.all_due();
            }
        })
    }
}
