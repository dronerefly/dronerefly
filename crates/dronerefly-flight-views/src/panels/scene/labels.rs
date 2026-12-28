//! The names of the map over the scene: the map's view places them and writes them in the
//! viewer's fonts, and the scene's renderer draws them over the scene's image.

use std::sync::OnceLock;

use dronerefly_map::labels::Names;
use dronerefly_map_text::Typeface;
use dronerefly_map_wgpu::Renderer;
use egui::Rect;

use crate::theme;

/// The fonts of the names, the same for every map
pub(super) fn typeface() -> Typeface {
    static SHARED: OnceLock<Typeface> = OnceLock::new();
    SHARED
        .get_or_init(|| Typeface::with_providers(theme::map_faces(), theme::font_providers()))
        .clone()
}

/// Draws the names of the map, as its view wrote them, over the scene `id` in `rect`
pub(super) fn paint(painter: &egui::Painter, rect: Rect, id: u64, names: Names) {
    painter.add(egui_wgpu::Callback::new_paint_callback(
        rect,
        NamesCallback { id, names },
    ));
}

/// Puts the names on the GPU in `prepare`, then draws them over the scene's image in `paint`
struct NamesCallback {
    id: u64,
    names: Names,
}

impl egui_wgpu::CallbackTrait for NamesCallback {
    #[profiling::function]
    fn prepare(
        &self,
        device: &egui_wgpu::wgpu::Device,
        queue: &egui_wgpu::wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut egui_wgpu::wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<egui_wgpu::wgpu::CommandBuffer> {
        if let Some(renderer) = resources.get_mut::<Renderer>() {
            renderer.write(device, queue, self.id, &self.names);
        }
        Vec::new()
    }

    #[profiling::function]
    fn paint(
        &self,
        info: egui::PaintCallbackInfo,
        render_pass: &mut egui_wgpu::wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(renderer) = resources.get::<Renderer>() {
            super::whole_viewport(&info, render_pass);
            renderer.paint_names(render_pass, self.id);
        }
    }
}
