//! The map of `dronerefly-map` on the GPU, with wgpu. Each view of the map draws what its
//! [`Frame`] says into its own image, with its own depth, in [`Renderer::prepare`];
//! [`Renderer::paint`] then copies that image into the host's frame, in the viewport the host
//! set. The host keeps one renderer per device, and needs no UI framework for it.

use std::collections::HashMap;

mod cast;
mod draw;
mod gpu;
mod map;
mod names;
mod pipelines;
mod trees;
mod view;

use dronerefly_map::labels::Names;
use dronerefly_map::Frame;
use view::View;

/// Frames of the host after which an image of a view nobody draws is freed
const FORGET_AFTER: u64 = 300;

/// The values every draw reads, laid out as in the shader
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    color: [f32; 4],
    light: [f32; 4],
    viewport: [f32; 4],
    fog_color: [f32; 4],
    fog: [f32; 4],
    tint: [f32; 4],
    /// The terrain: the area of it drawn, in its texture coordinates, west, north, east, south
    clip: [f32; 4],
    /// The terrain: the area of it its texture covers, the same way
    skin: [f32; 4],
    /// The frame of what is drawn, to bend it onto the globe: its place on the world's square,
    /// the share of it a meter of the frame is, and 1 if it is bent; 0, already placed
    origin: [f32; 4],
    /// How far the view is on the globe, the sine and cosine of the latitude of its frame, and
    /// its frame's place east on the world's square
    globe: [f32; 4],
    /// The eye in the view's frame, and the Earth's radius
    eye: [f32; 4],
    /// The air around the globe: the height of its shell, how much it shows (0 without a
    /// sky), the height over which its density falls by a third; and its blue when thin
    air: [f32; 4],
    air_color: [f32; 4],
    /// A tile of land: its width in meters, how deep its skirts hang and how far out they lean,
    /// and meters of its frame for the whole world's square
    tile: [f32; 4],
    /// A tile of land: where its north-west corner is on its elevation tile and its width, in
    /// shares of the elevation tile, and the cells of its grid on a side
    dem: [f32; 4],
    /// The light from the sun, linear, and how much the stars show through the air
    sun: [f32; 4],
    /// The light of the sky all around, linear, and how much a draw is lit by day whatever
    /// the hour, from 0 to 1
    ambient: [f32; 4],
    /// The air's color thick, toward the horizon, linear
    air_pale: [f32; 4],
    /// The thick air's color toward the sun low over the horizon, linear, and how much of it
    /// shows
    glow: [f32; 4],
}

/// A model drawn as one among many of its mesh, as the shader reads an instance: where its
/// mesh is from the eye, by columns, and its opacity
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    model: [[f32; 4]; 4],
    opacity: f32,
}

/// A symbol's disc, as the shader reads an instance
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SymbolInstance {
    /// Where it is from the eye
    at: [f32; 3],
    /// In pixels, to the middle of its ring
    radius: f32,
    /// In sRGB, as its ring's
    color: [u8; 4],
    ring: [u8; 4],
    /// In pixels
    ring_width: f32,
}

pub struct Renderer {
    /// The land: the tiles drawn whole, and those drawn in part
    terrain: [wgpu::RenderPipeline; 2],
    solid: wgpu::RenderPipeline,
    curtain: wgpu::RenderPipeline,
    /// The edge of a line, under it: it leaves the depth to the line. As the line, for its
    /// segments drawn whole, and for those that leave pixels out
    casing: [wgpu::RenderPipeline; 2],
    line: [wgpu::RenderPipeline; 2],
    /// The buildings, opaque: a line shows faintly where they hide it
    buildings: wgpu::RenderPipeline,
    /// The depth of the buildings from the light, for the shadows they cast, and of the trees
    caster: wgpu::RenderPipeline,
    tree_caster: wgpu::RenderPipeline,
    trees: wgpu::RenderPipeline,
    tree_shapes: trees::Shapes,
    /// The shade of the buildings on the ground: how much light it leaves, in the image's
    /// alpha, then the land darkened by it
    shade: wgpu::RenderPipeline,
    shaded: wgpu::RenderPipeline,
    /// A line where something hides it
    hidden: [wgpu::RenderPipeline; 2],
    /// A model as a ghost: its depth, then its color where it is the nearest, so that its
    /// parts don't show through each other
    ghost_depth: wgpu::RenderPipeline,
    ghost: wgpu::RenderPipeline,
    /// The marks of a model, each in its color, hidden by the model where it is nearer
    tinted: wgpu::RenderPipeline,
    /// The models that are one among many of their mesh, an instance each
    instanced: wgpu::RenderPipeline,
    /// The symbols, a square on the screen each: over everything
    symbols: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    /// The names of the map, over the image of a view in the host's frame
    names: wgpu::RenderPipeline,
    /// The sky, behind everything
    sky: wgpu::RenderPipeline,
    /// The stars behind the globe, one instance each, over the sky
    stars: wgpu::RenderPipeline,
    /// The stars and how many they are, put on the GPU by the first frame that draws them: a
    /// view that never leaves the land has none
    star_instances: std::sync::OnceLock<(wgpu::Buffer, u32)>,
    uniform_layout: wgpu::BindGroupLayout,
    image_layout: wgpu::BindGroupLayout,
    /// The heights of an elevation tile, for the terrain
    heights_layout: wgpu::BindGroupLayout,
    /// The shadows, for what is lit
    cast_layout: wgpu::BindGroupLayout,
    /// No shadow
    uncast: wgpu::BindGroup,
    /// The heights of the land without elevation: at sea level
    sea_level: wgpu::BindGroup,
    sampler: wgpu::Sampler,
    /// The texture of the land without imagery
    blank: wgpu::BindGroup,
    max_size: u32,
    /// Paints the tiles of the map
    map: map::MapPainter,
    views: HashMap<u64, View>,
}

impl Renderer {
    /// Draws a view of the scene into its own image, to be copied by [`Renderer::paint`]. `id`
    /// names the view; `host_frame` counts the host's frames, to free the views nobody draws.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        id: u64,
        host_frame: u64,
        frame: &Frame,
    ) {
        self.views
            .retain(|_, view| view.last_frame + FORGET_AFTER >= host_frame);
        let size = [
            frame.size[0].clamp(1, self.max_size),
            frame.size[1].clamp(1, self.max_size),
        ];
        // Taken out of the renderer while it is drawn with it
        let mut view = self
            .views
            .remove(&id)
            .unwrap_or_else(|| View::new(self, device));
        view.last_frame = host_frame;
        // The image it has is the one of this frame: nothing to draw
        let drawn = view.target.is_some() && view.drawn.as_ref().is_some_and(|d| d.same(frame));
        if !drawn {
            view.sync(self, device, queue, encoder, frame, size);
            view.sync_cast(self, device, queue, frame);
            self.draw(&view, device, encoder, frame, size);
            view.drawn = Some(frame.clone());
        }
        self.views.insert(id, view);
    }

    /// Draws a frame over the whole of an image, its names too: all a host with one view needs
    pub fn show(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        frame: &Frame,
        names: Option<&Names>,
    ) {
        const ONLY: u64 = 0;
        // Counted: what the last frames don't draw is freed
        let last = self.views.get(&ONLY).map_or(0, |view| view.last_frame);
        self.prepare(device, queue, encoder, ONLY, last + 1, frame);
        if let Some(names) = names {
            self.write(device, queue, ONLY, names);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("map"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        self.paint(&mut pass, ONLY);
        if names.is_some() {
            self.paint_names(&mut pass, ONLY);
        }
    }

    /// Copies the image of a view into the host's frame, over the viewport the host set
    pub fn paint(&self, pass: &mut wgpu::RenderPass<'_>, id: u64) {
        let Some(target) = self.views.get(&id).and_then(|v| v.target.as_ref()) else {
            return;
        };
        pass.set_pipeline(&self.blit);
        pass.set_bind_group(1, &target.copy, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
pub(crate) mod shader_tests {
    /// A shader valid, and each of its entry points written for WebGL 2: the GLSL it has is
    /// narrower than what WebGPU takes
    pub(crate) fn check(source: &str) {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{error:?}"));
        let options = naga::back::glsl::Options {
            version: naga::back::glsl::Version::Embedded {
                version: 300,
                is_webgl: true,
            },
            ..Default::default()
        };
        for entry in &module.entry_points {
            let pipeline = naga::back::glsl::PipelineOptions {
                shader_stage: entry.stage,
                entry_point: entry.name.clone(),
                multiview: None,
            };
            let mut glsl = String::new();
            naga::back::glsl::Writer::new(
                &mut glsl,
                &module,
                &info,
                &options,
                &pipeline,
                naga::proc::BoundsCheckPolicies::default(),
            )
            .and_then(|mut writer| writer.write())
            .unwrap_or_else(|error| panic!("{} for WebGL: {error}", entry.name));
        }
    }

    #[test]
    fn the_shaders_are_valid_for_webgpu_and_webgl() {
        check(include_str!("scene.wgsl"));
    }
}
