//! The shadows the buildings cast away from the sun, or the moon: how far the light goes, drawn
//! as a depth from its side of the sky, twice in one texture, sharp around the camera's target
//! and coarser farther; the land and the buildings read there whether they are lit. Drawn again
//! only as the light, the land looked at or the buildings change: a camera that turns around its
//! target keeps it.

use std::sync::Arc;

use super::gpu::DEPTH;
use super::view::View;
use super::Renderer;
use dronerefly_map::buildings::Buildings;
use dronerefly_map::frame::Frame;
use dronerefly_map::geo::Local;
use dronerefly_map::math::{self, Vec3};

/// The meters around the camera's target each of the two covers, in shares of the camera's
/// distance, and the least
const REACH: [f32; 2] = [0.9, 3.6];
const LEAST: f32 = 80.0;
/// The pixels of a side of each; fewer in browsers, phones among them
const SIDE: u32 = if cfg!(target_arch = "wasm32") {
    1024
} else {
    2048
};
/// The step their middle moves by, in shares of their reach: whole pixels, so that the edges of
/// the shadows stay still, and wide enough that a target that moves a little keeps them
const STEP: f64 = 1.0 / 8.0;
/// The meters of the light's way held on each side of the middle, past the reach: a building
/// casts its shadow from as far as it is high, many times over under a low sun
const DEEP: f64 = 4000.0;
/// The most the light turns, in radians, before they are drawn again: the sun does in five
/// seconds, and the end of a long shadow moves by less than a meter or so
const TURNED: f32 = 3.5e-4;
/// The camera's distances between which the shadows fade: past them, buildings are specks
const FADE: (f32, f32) = (4000.0, 6000.0);
/// The share of the sun's shadows the moon's have
const MOON: f32 = 0.45;

/// Where a depth looks: its middle in the view's frame, and the meters around it
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    middle: [f64; 3],
    reach: f32,
}

/// What a texture of depths shows
#[derive(Debug, Clone)]
struct Key {
    local: Local,
    /// The way to the light, east, north and up
    toward: Vec3,
    areas: [Area; 2],
    /// The buildings, and how far each set has risen
    casting: Vec<(Arc<Buildings>, f32)>,
    /// Whether their trees cast theirs too
    trees: bool,
}

impl Key {
    /// What a frame's shadows need, the light where it was if it hardly turned since; none
    /// where the style leaves them out, without a building standing, too far to tell them, or on the globe
    fn of(frame: &Frame, last: Option<&Key>) -> Option<Key> {
        let camera = &frame.camera;
        if !frame.style.shadows || frame.globe > 0.0 || camera.distance >= FADE.1 {
            return None;
        }
        let casting: Vec<_> = frame
            .buildings
            .iter()
            .filter(|(buildings, risen)| *risen > 0.0 && !buildings.is_empty())
            .map(|(buildings, risen)| (buildings.clone(), risen.clamp(0.0, 1.0)))
            .collect();
        if casting.is_empty() {
            return None;
        }
        let toward = math::normalize(frame.style.light.toward);
        if toward[2] <= 0.0 {
            return None;
        }
        let toward = last
            .map(|last| last.toward)
            .filter(|last| math::length(math::sub(*last, toward)) < TURNED)
            .unwrap_or(toward);
        let areas = REACH.map(|share| Area::around(camera.target, camera.distance * share, toward));
        Some(Key {
            local: frame.local,
            toward,
            areas,
            casting,
            trees: frame.style.trees,
        })
    }

    fn same(&self, other: &Key) -> bool {
        self.local == other.local
            && self.toward == other.toward
            && self.areas == other.areas
            && self.trees == other.trees
            && self.casting.len() == other.casting.len()
            && self
                .casting
                .iter()
                .zip(&other.casting)
                .all(|(a, b)| Arc::ptr_eq(&a.0, &b.0) && a.1 == b.1)
    }
}

/// The axes of the light's view: right, up, and toward the light
fn axes(toward: Vec3) -> [Vec3; 3] {
    // Straight up, any right does
    let right = if toward[0].hypot(toward[1]) > 1e-3 {
        math::normalize(math::cross([0.0, 0.0, 1.0], toward))
    } else {
        [1.0, 0.0, 0.0]
    };
    [right, math::cross(toward, right), toward]
}

fn along(axis: Vec3, at: [f64; 3]) -> f64 {
    (0..3).map(|k| f64::from(axis[k]) * at[k]).sum()
}

impl Area {
    /// At least `reach` meters around a point, in steps of both
    fn around(target: [f64; 3], reach: f32, toward: Vec3) -> Area {
        // From a reach to the next, half as wide again or so; the middle is up to half a step
        // off the target
        let reach = reach.max(LEAST) * (1.0 + STEP as f32);
        let reach = 2f32.powf((reach.log2() * 2.0).ceil() / 2.0);
        let step = f64::from(reach) * STEP;
        let mut middle = [0.0; 3];
        for axis in axes(toward) {
            let at = (along(axis, target) / step).round() * step;
            for k in 0..3 {
                middle[k] += f64::from(axis[k]) * at;
            }
        }
        Area { middle, reach }
    }

    /// From a point seen from the eye to its place in the depths: -1 to 1 across them, and 0 to
    /// 1 away from the light
    fn matrix(&self, eye: [f64; 3], toward: Vec3) -> [[f32; 4]; 4] {
        let reach = f64::from(self.reach);
        let [right, up, light] = axes(toward);
        let rows = [
            (right, 1.0 / reach, 0.0),
            (up, 1.0 / reach, 0.0),
            (light, -0.5 / (reach + DEEP), 0.5),
        ];
        let from_middle = [0, 1, 2].map(|k| eye[k] - self.middle[k]);
        let mut matrix = [[0.0, 0.0, 0.0, 1.0]; 4];
        for (r, (axis, scale, offset)) in rows.into_iter().enumerate() {
            for c in 0..3 {
                matrix[c][r] = (f64::from(axis[c]) * scale) as f32;
                matrix[c][3] = 0.0;
            }
            matrix[3][r] = (along(axis, from_middle) * scale + offset) as f32;
        }
        matrix
    }
}

/// What the land and the buildings read, laid out as in the shader
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Cast {
    areas: [[[f32; 4]; 4]; 2],
    /// The way to the light, and how much the shadows show, from 0 to 1
    toward: [f32; 4],
    /// The meters of a pixel of each, and the share of the texture's width and height of one
    pixel: [f32; 4],
}

/// The shadows of a view on the GPU
pub(super) struct CastGpu {
    depth: wgpu::TextureView,
    side: u32,
    values: wgpu::Buffer,
    /// For what reads them
    pub(super) group: wgpu::BindGroup,
    /// The matrix each is drawn with
    casters: [(wgpu::Buffer, wgpu::BindGroup); 2],
    /// What the texture shows, and whether it is still to draw
    key: Option<Key>,
    stale: bool,
}

/// The layout of what reads the shadows
pub(super) fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    };
    let fragment = wgpu::ShaderStages::FRAGMENT;
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("dronerefly-map shadows"),
        entries: &[
            entry(
                0,
                fragment,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
            entry(
                1,
                fragment,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            ),
            entry(
                2,
                fragment,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
            ),
        ],
    })
}

/// The texture of depths, `side` pixels high and twice as wide, and the group that reads it
fn depths(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    side: u32,
) -> (wgpu::TextureView, wgpu::Buffer, wgpu::BindGroup) {
    let depth = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("dronerefly-map shadows"),
            size: wgpu::Extent3d {
                width: side * 2,
                height: side,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default());
    let values = buffer(device, std::mem::size_of::<Cast>());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("dronerefly-map shadows"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        compare: Some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("dronerefly-map shadows"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: values.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&depth),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });
    (depth, values, group)
}

/// A buffer of uniforms, all zeros until written
fn buffer(device: &wgpu::Device, size: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("dronerefly-map shadows"),
        size: size as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// What a view without shadows reads: values all zeros, by which none shows
pub(super) fn none(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> wgpu::BindGroup {
    depths(device, layout, 1).2
}

impl CastGpu {
    fn new(renderer: &Renderer, device: &wgpu::Device) -> CastGpu {
        let side = SIDE.min(renderer.max_size / 2);
        let (depth, values, group) = depths(device, &renderer.cast_layout, side);
        let casters = [(); 2].map(|()| {
            let buffer = buffer(device, std::mem::size_of::<[[f32; 4]; 4]>());
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("dronerefly-map shadows"),
                layout: &renderer.uniform_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            (buffer, group)
        });
        CastGpu {
            depth,
            side,
            values,
            group,
            casters,
            key: None,
            stale: false,
        }
    }
}

impl View {
    /// Readies the shadows of a frame: where they are from its eye, and whether they are to
    /// draw again
    pub(super) fn sync_cast(
        &mut self,
        renderer: &Renderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &Frame,
    ) {
        let last = self.cast.as_ref().and_then(|cast| cast.key.as_ref());
        let Some(key) = Key::of(frame, last) else {
            self.cast = None;
            return;
        };
        let cast = self
            .cast
            .get_or_insert_with(|| CastGpu::new(renderer, device));
        cast.stale = !cast.key.as_ref().is_some_and(|last| last.same(&key));
        let eye = frame.camera.eye();
        let areas = key.areas.map(|area| area.matrix(eye, key.toward));
        let distance = frame.camera.distance;
        let near = 1.0 - ((distance - FADE.0) / (FADE.1 - FADE.0)).clamp(0.0, 1.0);
        let shown = near * (1.0 + (MOON - 1.0) * frame.style.light.night.clamp(0.0, 1.0));
        let [x, y, z] = key.toward;
        let side = cast.side as f32;
        let [sharp, coarse] = key.areas.map(|area| 2.0 * area.reach / side);
        let values = Cast {
            areas,
            toward: [x, y, z, shown],
            pixel: [sharp, coarse, 0.5 / side, 1.0 / side],
        };
        queue.write_buffer(&cast.values, 0, bytemuck::bytes_of(&values));
        for ((buffer, _), matrix) in cast.casters.iter().zip(&areas) {
            queue.write_buffer(buffer, 0, bytemuck::bytes_of(matrix));
        }
        cast.key = Some(key);
    }

    /// Draws the shadows where they are to, once the uniforms of the buildings are written
    pub(super) fn draw_cast(
        &self,
        renderer: &Renderer,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame,
    ) {
        let Some(cast) = self.cast.as_ref().filter(|cast| cast.stale) else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("dronerefly-map shadows"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &cast.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let side = cast.side as f32;
        let target = frame.camera.target;
        let fade = super::trees::fade(frame);
        for (k, (_, group)) in cast.casters.iter().enumerate() {
            pass.set_viewport(side * k as f32, 0.0, side, side, 0.0, 1.0);
            pass.set_pipeline(&renderer.caster);
            pass.set_bind_group(1, group, &[]);
            for (gpu, (_, risen)) in self.buildings.iter().zip(&frame.buildings) {
                if *risen > 0.0 {
                    pass.set_bind_group(0, &gpu.slot.group, &[]);
                    gpu.mesh.draw(&mut pass, u32::MAX);
                }
            }
            let Some(area) = cast.key.as_ref().map(|key| key.areas[k]) else {
                continue;
            };
            let reach = (area.reach, 2.0 * area.reach / side);
            pass.set_pipeline(&renderer.tree_caster);
            for (gpu, (buildings, risen)) in self.buildings.iter().zip(&frame.buildings) {
                if *risen > 0.0 && gpu.trees.is_some() && fade[3] > 0.0 {
                    let placed = frame.local.place(&buildings.origin);
                    pass.set_bind_group(0, &gpu.slot.group, &[]);
                    renderer.cast_trees(&mut pass, gpu, placed, target, reach, fade);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dronerefly_map::math::Mat4;

    /// Where a point of the view's frame is in the depths, from an eye
    fn seen(area: &Area, toward: Vec3, eye: [f64; 3], at: [f64; 3]) -> [f32; 3] {
        let from_eye = math::between(eye, at);
        let [x, y, z, w] = Mat4(area.matrix(eye, toward)).transform(from_eye);
        assert_eq!(w, 1.0);
        [x, y, z]
    }

    #[test]
    fn a_shadow_falls_away_from_the_light_wherever_the_eye_is() {
        // Far from the frame's origin, a sun in the south-west, 45 degrees high
        let target = [250_000.0, -90_000.0, 120.0];
        let toward = math::normalize([-0.5, -0.5, 0.5f32.sqrt()]);
        let area = Area::around(target, 300.0, toward);
        assert!(area.reach >= 300.0);
        let eye = [target[0] - 400.0, target[1], 500.0];
        // The top of a building 30 meters high, and the ground 30 meters to the north-east
        let off = 30.0 * 0.5f64.sqrt();
        let top = seen(&area, toward, eye, [target[0], target[1], 150.0]);
        let ground = [target[0] + off, target[1] + off, 120.0];
        let shadow = seen(&area, toward, eye, ground);
        assert!((top[0] - shadow[0]).abs() < 1e-3 && (top[1] - shadow[1]).abs() < 1e-3);
        assert!(top[2] < shadow[2]);
        assert!(top.iter().all(|v| (-1.0..=1.0).contains(v)) && top[2] >= 0.0);
        // The same from another eye
        let other = seen(&area, toward, [target[0] + 90.0, target[1], 300.0], ground);
        assert!((0..3).all(|k| (other[k] - shadow[k]).abs() < 1e-4));
    }

    #[test]
    fn a_target_that_moves_a_little_keeps_the_shadows() {
        let toward = math::normalize([0.3, -0.6, 0.7]);
        let from = Area::around([0.0; 3], 300.0, toward);
        assert_eq!(from, Area::around([3.0, 2.0, 0.0], 304.0, toward));
        // Farther, by whole pixels, and the target always well inside
        for step in 0..60 {
            let target = [f64::from(step) * 17.0, f64::from(step) * -31.0, 5.0];
            let area = Area::around(target, 300.0, toward);
            let pixel = 2.0 * f64::from(area.reach) / f64::from(SIDE);
            for axis in axes(toward) {
                let pixels = along(axis, area.middle) / pixel;
                assert!((pixels - pixels.round()).abs() < 1e-2, "{pixels}");
            }
            let [x, y, _] = seen(&area, toward, target, target);
            assert!(x.abs() < 0.07 && y.abs() < 0.07);
        }
        // A light straight up has its axes too
        let up = axes([0.0, 0.0, 1.0]);
        assert_eq!(up, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    }
}
