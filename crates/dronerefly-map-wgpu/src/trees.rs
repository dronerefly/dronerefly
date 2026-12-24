//! The trees: one shape drawn for each of them, a grove at a time, those the view doesn't see left
//! out and those far from the eye in a coarser shape.

use std::ops::Range;

use super::gpu::Buffers;
use super::view::BuildingsGpu;
use super::Renderer;
use dronerefly_map::geo::Placement;
use dronerefly_map::math::{self, Mat4, Vec3};
use dronerefly_map::trees::{self, Grove, Tree, Trees, FEWEST, SOWN};
use dronerefly_map::Frame;
use wgpu::util::DeviceExt as _;

/// The meters from the eye, over which a tree is drawn in the middle shape, and in the coarsest
const COARSER: [f32; 2] = [220.0, 750.0];
/// The meters of a pixel of the shadows over which the trees cast theirs from the coarsest shape
const COARSE_CAST: f32 = 0.5;

/// The shape of the trees on the GPU: its triangles from the coarsest to the finest
pub(super) struct Shapes {
    mesh: Buffers,
    ranges: [Range<u32>; 3],
}

impl Shapes {
    pub(super) fn new(device: &wgpu::Device) -> Shapes {
        let (mesh, ranges) = trees::shapes();
        Shapes {
            mesh: Buffers::of(device, &mesh),
            ranges,
        }
    }
}

pub(super) fn instances(device: &wgpu::Device, trees: &Trees) -> Option<wgpu::Buffer> {
    (!trees.list.is_empty()).then(|| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("dronerefly-map trees"),
            contents: bytemuck::cast_slice(&trees.list),
            usage: wgpu::BufferUsages::VERTEX,
        })
    })
}

/// How the trees of a frame fade, as [`trees::fade`] has it: to nothing where its style leaves
/// them out
pub(super) fn fade(frame: &Frame) -> [f32; 4] {
    let [from, end, fewer, size] = trees::fade(frame.camera.distance);
    [from, end, fewer, if frame.style.trees { size } else { 0.0 }]
}

/// What tells which trees of a set to draw
pub(super) struct Sight<'a> {
    pub(super) view_proj: &'a Mat4,
    /// On the globe, where a grove is bent away from where it is told to be: all are drawn
    pub(super) globe: bool,
    /// From the eye to the camera's target
    pub(super) target: Vec3,
    /// As [`trees::fade`] has it
    pub(super) fade: [f32; 4],
}

/// How many of the trees of a wood are left that far from the target, as a rank: as the shader
/// has it
fn left(fade: [f32; 4], away: f32) -> f32 {
    let t = ((away - fade[2]) / (fade[1] - fade[2]).max(1.0)).clamp(0.0, 1.0);
    let left = 1.0 + (FEWEST - 1.0) * (t * t * (3.0 - 2.0 * t));
    SOWN + (1.0 - SOWN) * left
}

/// Whether a ball reaches into what a camera sees: its sides, its bottom and its top
fn seen(view_proj: &Mat4, middle: Vec3, radius: f32) -> bool {
    let m = &view_proj.0;
    [(0, 1.0), (0, -1.0), (1, 1.0), (1, -1.0)]
        .iter()
        .all(|&(row, sign)| {
            let plane = [0, 1, 2, 3].map(|c: usize| m[c][3] + sign * m[c][row]);
            let normal = [plane[0], plane[1], plane[2]];
            math::dot(normal, middle) + plane[3] >= -radius * math::length(normal)
        })
}

/// The trees of a grove to draw, from where its middle is from the eye
fn drawn(grove: &Grove, list: &[Tree], away: f32, fade: [f32; 4]) -> Range<u32> {
    let near = (away - grove.radius).max(0.0);
    if near >= fade[1] {
        return 0..0;
    }
    let rank = left(fade, near);
    let trees = &list[grove.range.start as usize..grove.range.end as usize];
    let count = trees.partition_point(|tree| tree.rank <= rank) as u32;
    grove.range.start..grove.range.start + count
}

/// The meters on the level between two places
fn level(a: Vec3, b: Vec3) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Renderer {
    /// Draws the trees of a set, its uniforms bound, placed from the eye
    pub(super) fn draw_trees(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        gpu: &BuildingsGpu,
        from_eye: &Mat4,
        sight: &Sight,
    ) {
        let Some(buffer) = &gpu.trees else {
            return;
        };
        let trees = &gpu.of.trees;
        for grove in &trees.groves {
            let [x, y, z, _] = from_eye.transform(grove.middle);
            let middle = [x, y, z];
            if !sight.globe && !seen(sight.view_proj, middle, grove.radius) {
                continue;
            }
            let range = drawn(grove, &trees.list, level(middle, sight.target), sight.fade);
            if range.is_empty() {
                continue;
            }
            let near = math::length(middle) - grove.radius;
            let shape = match near {
                _ if near > COARSER[1] => 0,
                _ if near > COARSER[0] => 1,
                _ => 2,
            };
            let triangles = self.tree_shapes.ranges[shape].clone();
            let stride = std::mem::size_of::<Tree>() as u64;
            self.tree_shapes
                .mesh
                .draw_each(pass, triangles, buffer, stride, range);
        }
    }

    /// Draws the trees of a set into the shadows, those up to `reach` meters from the camera's
    /// target
    pub(super) fn cast_trees(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        gpu: &BuildingsGpu,
        placed: Placement,
        target: [f64; 3],
        (reach, pixel): (f32, f32),
        fade: [f32; 4],
    ) {
        let Some(buffer) = &gpu.trees else {
            return;
        };
        let trees = &gpu.of.trees;
        let shape = usize::from(pixel < COARSE_CAST);
        for grove in &trees.groves {
            let away = level(
                placed.apply(grove.middle),
                [target[0] as f32, target[1] as f32, 0.0],
            );
            // A little farther than what is lit: they shade it from there
            if away - grove.radius > reach * 1.6 {
                continue;
            }
            let range = drawn(grove, &trees.list, away, fade);
            if !range.is_empty() {
                let triangles = self.tree_shapes.ranges[shape].clone();
                let stride = std::mem::size_of::<Tree>() as u64;
                self.tree_shapes
                    .mesh
                    .draw_each(pass, triangles, buffer, stride, range);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grove_out_of_the_view_is_left_out() {
        let look = Mat4::look_at([0.0; 3], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        let view = Mat4::perspective(0.8, 1.5, 1.0, 5000.0).mul(&look);
        assert!(seen(&view, [0.0, 500.0, 0.0], 10.0));
        assert!(!seen(&view, [0.0, -500.0, 0.0], 10.0));
        assert!(!seen(&view, [800.0, 500.0, 0.0], 10.0));
        // Its middle out of the view, a part of it in
        assert!(seen(&view, [330.0, 500.0, 0.0], 60.0));
    }

    #[test]
    fn fewer_trees_of_a_wood_are_drawn_far_away_never_those_placed() {
        let tree = |rank: f32| Tree {
            foot: [0.0; 3],
            height: 10.0,
            radius: 3.0,
            own: 0.0,
            rank,
            color: [0; 4],
            needles: 0.0,
        };
        let list = [0.0, 0.0, 0.2, 0.5, 0.95].map(tree);
        let grove = Grove {
            range: 0..5,
            middle: [0.0; 3],
            radius: 50.0,
        };
        let fade = trees::fade(300.0);
        assert_eq!(drawn(&grove, &list, 0.0, fade), 0..5);
        assert_eq!(drawn(&grove, &list, fade[1], fade), 0..3);
        assert!(drawn(&grove, &list, fade[1] + 51.0, fade).is_empty());
    }
}
