//! What is told in place of the map where the browser can't draw it.

use js_sys::{Function, Promise, Reflect};
use nsh_core::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::icons::{self, icon};
use crate::look::{self, CONTENT, INK};

#[derive(Clone, Copy, PartialEq)]
enum Missing {
    /// Browsers keep WebGPU from the pages that came without encryption
    Insecure,
    /// The browser has none, or no graphics card for it
    WebGpu,
}

impl Missing {
    fn says(self) -> &'static str {
        match self {
            Missing::Insecure => {
                "The map requires WebGPU, which browsers only allow on secure pages. Open this \
                 page over HTTPS."
            }
            Missing::WebGpu => {
                "The map requires WebGPU, which this browser doesn't support. Try a recent \
                 version of Chrome, Edge or Safari with hardware acceleration enabled."
            }
        }
    }
}

/// Over the map and its buttons, once it is known that nothing will be drawn
pub fn missing() -> AnyElement {
    let missing = signal(None::<Missing>);
    spawn(async move {
        if !has_adapter().await.unwrap_or(false) {
            let secure = web_sys::window().is_none_or(|window| window.is_secure_context());
            missing.set(Some(match secure {
                true => Missing::WebGpu,
                false => Missing::Insecure,
            }));
        }
    });
    dynamic(move || missing.get().map(told)).into_element()
}

async fn has_adapter() -> Result<bool, JsValue> {
    let navigator = Reflect::get(&js_sys::global(), &"navigator".into())?;
    let gpu = Reflect::get(&navigator, &"gpu".into())?;
    if gpu.is_undefined() || gpu.is_null() {
        return Ok(false);
    }
    let ask: Function = Reflect::get(&gpu, &"requestAdapter".into())?.dyn_into()?;
    let adapter = JsFuture::from(Promise::from(ask.call0(&gpu)?)).await?;
    Ok(!adapter.is_null() && !adapter.is_undefined())
}

fn told(missing: Missing) -> View {
    view()
        .test_id("no-map")
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .p(px(20.0))
        .bg(CONTENT)
        .child(icon(icons::MAP).size(px(24.0)).text_color(look::ink_3()))
        .child(
            text("Map unavailable")
                .font_weight(FontWeight::SEMIBOLD)
                .text_center()
                .text_color(INK),
        )
        .child(
            text(missing.says())
                .max_w(px(380.0))
                .text_center()
                .text_color(look::ink_2()),
        )
}
