//! What is told in place of the map where it can't be drawn.

use nsh_core::prelude::*;

use crate::icons::{self, icon};
use crate::look::{self, CONTENT, INK};

#[cfg(target_arch = "wasm32")]
fn why() -> &'static str {
    "The map requires WebGPU or WebGL 2, and neither is available in this browser. Try turning on \
     hardware acceleration, or a recent version of Chrome, Edge, Firefox or Safari."
}

#[cfg(not(target_arch = "wasm32"))]
fn why() -> &'static str {
    "The map couldn't be displayed on this computer. Try updating the graphics driver, then \
     restart DroneRefly."
}

/// Over the map and its buttons, once its GPU view has failed
pub fn missing(failed: Signal<bool>) -> AnyElement {
    when(failed, told).into_element()
}

fn told() -> View {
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
            text(why())
                .max_w(px(380.0))
                .text_center()
                .text_color(look::ink_2()),
        )
}
