//! Plain geometry, as every part of the scene makes it: vertices and the triangles between them.

use crate::math::{self, Vec3};

/// A vertex of a lit model, or of something flat with `normal` zero
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SolidVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// sRGB, alpha not premultiplied
    pub color: [u8; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mesh<V> {
    pub vertices: Vec<V>,
    pub indices: Vec<u32>,
}

impl<V> Default for Mesh<V> {
    fn default() -> Self {
        Mesh {
            vertices: Vec::new(),
            indices: Vec::new(),
        }
    }
}

/// A box around a center, `half` its half sizes, lit, in a color
pub fn add_box(mesh: &mut Mesh<SolidVertex>, center: Vec3, half: Vec3, color: [u8; 4]) {
    let faces: [(Vec3, Vec3, Vec3); 6] = [
        ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ([-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ];
    for (normal, u, v) in faces {
        let first = mesh.vertices.len() as u32;
        let c = math::add(center, mul(normal, half));
        for (su, sv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let p = math::add(
                c,
                math::add(math::scale(mul(u, half), su), math::scale(mul(v, half), sv)),
            );
            mesh.vertices.push(SolidVertex {
                position: p,
                normal,
                color,
            });
        }
        mesh.indices
            .extend(ring_indices(1).iter().map(|i| i + first));
    }
}

fn mul(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}

/// The indices of quads of four vertices, two triangles each
pub fn quad_indices(quads: usize) -> Vec<u32> {
    (0..quads as u32)
        .flat_map(|q| {
            let i = q * 4;
            [i, i + 1, i + 2, i + 2, i + 1, i + 3]
        })
        .collect()
}

/// The indices of quads whose vertices go around them
pub fn ring_indices(quads: usize) -> Vec<u32> {
    (0..quads as u32)
        .flat_map(|q| {
            let i = q * 4;
            [i, i + 1, i + 2, i, i + 2, i + 3]
        })
        .collect()
}
