//! The names of the map over the scene: `dronerefly_scene::labels` places them and writes
//! them in the viewer's fonts, and the scene's renderer draws them over the scene's image.

use std::sync::OnceLock;

use dronerefly_scene::geo::TileId;
use dronerefly_scene::globe::Globe;
use dronerefly_scene::labels::{Labels, Names, Sight};
use dronerefly_scene::vector::drawing::Label;
use dronerefly_scene::vector::style::Palette;
use dronerefly_scene::OrbitCamera;
use dronerefly_scene_text::Typeface;
use dronerefly_scene_wgpu::Renderer;
use egui::Rect;

use crate::theme;

/// The fonts of the names, the same for every map
pub(super) fn typeface() -> Typeface {
    static SHARED: OnceLock<Typeface> = OnceLock::new();
    SHARED
        .get_or_init(|| Typeface::new(theme::map_faces()))
        .clone()
}

/// Draws the names of the map over the scene `id` in `rect`: see [`Labels::place`]. Gives
/// whether to draw again: some are still fading, or wait to be placed.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    labels: &mut Labels,
    painter: &egui::Painter,
    rect: Rect,
    id: u64,
    camera: &OrbitCamera,
    globe: &Globe,
    height_at: &dyn Fn([f64; 2]) -> Option<f32>,
    fog: [f32; 2],
    palette: Palette,
    names: &[(TileId, Label)],
    now: f64,
) -> bool {
    let sight = Sight {
        origin: rect.min.into(),
        size: [rect.width(), rect.height()],
        scale: painter.ctx().pixels_per_point(),
        camera,
        globe,
        height_at,
        fog,
        palette,
    };
    let placed = labels.place(&sight, names, now);
    painter.add(egui_wgpu::Callback::new_paint_callback(
        rect,
        NamesCallback {
            id,
            names: labels.write(&sight, &placed),
        },
    ));
    placed.again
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
        _info: egui::PaintCallbackInfo,
        render_pass: &mut egui_wgpu::wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(renderer) = resources.get::<Renderer>() {
            renderer.paint_names(render_pass, self.id);
        }
    }
}
