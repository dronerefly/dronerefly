//! What the app is, who made it, and which copy this one is.

use std::rc::Rc;

use nsh_core::prelude::*;
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, GpuViewExt, wgpu};

use crate::app::Tabs;
use crate::controls::link;
use crate::icons::logo;
use crate::look::{self, rule, small};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// Written by `build.rs`
const COMMIT: &str = env!("DRONEREFLY_COMMIT");
const TARGET: &str = env!("DRONEREFLY_TARGET");

/// The words of the site's home page
const TAGLINE: &str = "Refly every flight. On your machine.";
const PITCH: &str = "Replay your drone logs in 3D and understand everything they hold, from DJI, \
                     ArduPilot, Betaflight, Parrot and more. Open source, nothing uploaded.";
/// The first asked by the license of the map in the app, with which the local time of a flight is
/// found. The makers are named for the logs the app reads.
const NOTES: [&str; 2] = [
    "Time zones: © OpenStreetMap contributors, under the ODbL.",
    "Not affiliated with DJI or any other drone maker.",
];

/// Without one, the maps are not drawn
const NO_RENDERER: &str = if cfg!(target_arch = "wasm32") {
    "WebGPU and WebGL 2 unavailable"
} else {
    "Unavailable"
};

/// Opens where the code is, in the browser
pub fn source() {
    drop(open_url(REPOSITORY));
}

pub fn show(tabs: &Rc<Tabs>) {
    tabs.dialogs.show("About DroneRefly", 460.0, content);
}

/// Draws nothing, and tells what it would be drawn with
#[derive(Default)]
struct Probe(Option<String>);

impl GpuRenderer for Probe {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        self.0 = cx.adapter().map(|adapter| renderer(&adapter.get_info()));
    }

    fn render(&mut self, out: &mut GpuFrame<'_>) {
        if let Some(name) = self.0.take() {
            out.emit("renderer", name.into());
        }
    }
}

/// What the maps are drawn with, and the graphics card where it is known: browsers keep it
fn renderer(info: &wgpu::AdapterInfo) -> String {
    let backend = match info.backend {
        wgpu::Backend::BrowserWebGpu => "WebGPU",
        wgpu::Backend::Gl if cfg!(target_arch = "wasm32") => "WebGL 2",
        wgpu::Backend::Gl => "OpenGL",
        wgpu::Backend::Metal => "Metal",
        wgpu::Backend::Vulkan => "Vulkan",
        wgpu::Backend::Dx12 => "Direct3D 12",
        wgpu::Backend::Noop => "None",
    };
    match info.name.trim() {
        "" => backend.to_owned(),
        card => format!("{backend}, {card}"),
    }
}

fn content() -> View {
    let drawn_with = signal(String::new());
    let probe = gpu_view()
        .renderer(Probe::default)
        .on_native_event(move |event: &NativeEvent| {
            if let Some(name) = event.data.as_str() {
                drawn_with.set(name.to_owned());
            }
        })
        .on_error(move |_: &GpuViewErrorEvent| drawn_with.set(NO_RENDERER.to_owned()))
        .absolute()
        .size(px(1.0));
    let version = match COMMIT {
        "" => VERSION.to_owned(),
        commit => format!("{VERSION} ({commit})"),
    };
    let said = |(name, value): (&'static str, String)| fact(name, text(value));
    let drawn_with = text(move || SharedString::from(drawn_with.get()));
    let copy = [("Version", version), ("Platform", TARGET.to_owned())].map(said);
    let made = [
        ("Author", authors(env!("CARGO_PKG_AUTHORS"))),
        ("License", env!("CARGO_PKG_LICENSE").to_owned()),
    ];
    let made = made.into_iter().filter(|(_, value)| !value.is_empty());
    let rows = copy.into_iter().chain([fact("Renderer", drawn_with)]);
    let rows = rows.chain(made.map(said)).enumerate();
    let rows = rows.map(|(index, row)| {
        let line = (index > 0).then(rule);
        view().children(line).child(row)
    });
    view()
        .px(px(20.0))
        .pt(px(8.0))
        .pb(px(24.0))
        .gap(px(24.0))
        .child(probe)
        .child(
            view()
                .flex_row()
                .gap(px(20.0))
                .child(logo().size(px(56.0)).flex_none())
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap(px(6.0))
                        .child(
                            text(TAGLINE)
                                .text_size(px(15.0))
                                .line_height(px(20.0))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(text(PITCH).text_color(look::ink_2()))
                        .child(
                            view()
                                .flex_row()
                                .mt(px(8.0))
                                .child(link("View on GitHub", source)),
                        ),
                ),
        )
        .child(view().children(rows))
        .child(view().gap(px(4.0)).children(NOTES.map(small)))
}

fn fact(name: &'static str, value: Text) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(20.0))
        .h(px(36.0))
        .child(text(name).flex_none().text_color(look::ink_2()))
        .child(value.selectable(true).number_of_lines(1u32))
}

/// Their names, without their emails: `Name <email>:Other` as Cargo gives them
fn authors(given: &str) -> String {
    let names = given.split(':').filter_map(|one| one.split('<').next());
    let names = names.map(str::trim).filter(|name| !name.is_empty());
    names.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authors_are_told_without_their_emails() {
        assert_eq!(authors("Ada <a@b.c>:Bo"), "Ada, Bo");
        assert_eq!(authors(""), "");
    }
}
