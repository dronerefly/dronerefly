//! Models over the map: meshes at a place, turned, at a size on the screen or in meters. A
//! model is one thing, of one or more parts: it is hidden by the globe, sized and faded as a
//! whole.

use std::sync::Arc;

use crate::geo::Local;
use crate::math::{Mat4, Vec3};
use crate::mesh::{self, Mesh, SolidVertex};

/// Models over the map, in a frame of their own, each drawn over those before it
#[derive(Debug, Clone)]
pub struct ModelLayer {
    /// The frame their places are in
    pub origin: Local,
    /// Shared, so that a layer of many that stay as they are is made once, not at each frame
    pub models: Arc<[Model]>,
}

impl ModelLayer {
    /// Whether another layer draws the very same models
    pub fn same(&self, other: &ModelLayer) -> bool {
        self.origin == other.origin
            && (Arc::ptr_eq(&self.models, &other.models)
                || (self.models.len() == other.models.len()
                    && self
                        .models
                        .iter()
                        .zip(&*other.models)
                        .all(|(a, b)| a.same(b))))
    }
}

/// A model over the map: its parts at a place, at a size
#[derive(Debug, Clone)]
pub struct Model {
    /// In its layer's frame, its height above the sea
    pub position: Vec3,
    pub size: ModelSize,
    pub look: ModelLook,
    /// Over the land, the buildings and the lines, none of which hides it; else among them,
    /// hidden by what is nearer
    pub over: bool,
    /// A line from it down to the land under it
    pub stem: Option<Stem>,
    pub parts: Vec<Part>,
}

impl Model {
    fn same(&self, other: &Model) -> bool {
        self.position == other.position
            && self.size == other.size
            && self.look == other.look
            && self.over == other.over
            && self.stem == other.stem
            && self.parts.len() == other.parts.len()
            && self.parts.iter().zip(&other.parts).all(|(a, b)| a.same(b))
    }
}

/// A part of a model: a mesh on it
#[derive(Debug, Clone)]
pub struct Part {
    /// Told from another by itself, not by its vertices: the same mesh for the same part from
    /// a frame to the next, which is sent to the GPU once
    pub mesh: Arc<Mesh<SolidVertex>>,
    /// Where the mesh is on the model and how it is turned, in the model's units: east, north
    /// and up
    pub placed: Mat4,
    /// A color, in sRGB, the mesh is drawn in whatever its own, by its opacity alone: unlit,
    /// as a mark, over the model's other parts
    pub tint: Option<[u8; 4]>,
}

impl Part {
    fn same(&self, other: &Part) -> bool {
        Arc::ptr_eq(&self.mesh, &other.mesh)
            && self.placed == other.placed
            && self.tint == other.tint
    }
}

/// The size of a model
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModelSize {
    /// Pixels on the screen for a unit of its meshes, whatever its distance
    Pixels(f32),
    /// Meters for a unit of its meshes: at its size, small far away and large near, never
    /// under `least` pixels for a unit, not to be lost
    Meters { unit: f32, least: f32 },
}

impl ModelSize {
    /// Meters for a unit of the model's meshes where a pixel covers `per_pixel` meters
    pub fn unit(&self, per_pixel: f32) -> f32 {
        match *self {
            ModelSize::Pixels(pixels) => per_pixel * pixels,
            ModelSize::Meters { unit, least } => unit.max(per_pixel * least),
        }
    }
}

/// How a model shows
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModelLook {
    /// In its colors, hiding what is behind it
    Solid,
    /// Faint, at an opacity from 0 to 1, and pale, its parts not showing through each other:
    /// what is only guessed
    Ghost(f32),
    /// In its colors, at an opacity from 0 to 1, its parts not showing through each other: on
    /// its way into sight or out of it
    Faded(f32),
    /// Unlit, at an opacity from 0 to 1, hiding nothing: one among many
    Clear(f32),
}

/// A line from a model down to the land under it, hidden by what is nearer even under a model
/// that nothing hides
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stem {
    /// The height of the land under the model, above the sea
    pub floor: f32,
    /// In sRGB
    pub color: [u8; 4],
    /// In pixels
    pub width: f32,
}

/// A column one wide and one high from its base at the origin: a stem, widened and raised by
/// what draws it
pub fn stem_mesh(color: [u8; 4]) -> Mesh<SolidVertex> {
    let mut mesh = Mesh::default();
    mesh::add_box(&mut mesh, [0.0, 0.0, 0.5], [0.5, 0.5, 0.5], color);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(mesh: &Arc<Mesh<SolidVertex>>) -> Model {
        Model {
            position: [10.0, 20.0, 300.0],
            size: ModelSize::Pixels(24.0),
            look: ModelLook::Solid,
            over: true,
            stem: None,
            parts: vec![Part {
                mesh: mesh.clone(),
                placed: Mat4::IDENTITY,
                tint: None,
            }],
        }
    }

    #[test]
    fn a_stem_is_a_closed_column_from_its_base() {
        let mesh = stem_mesh([255; 4]);
        assert_eq!(mesh.indices.len(), 36);
        assert!(mesh
            .indices
            .iter()
            .all(|&i| (i as usize) < mesh.vertices.len()));
        assert!(mesh
            .vertices
            .iter()
            .all(|v| (0.0..=1.0).contains(&v.position[2]) && v.position[0].abs() == 0.5));
    }

    #[test]
    fn a_model_keeps_its_size_on_the_screen_or_its_own_down_to_a_least() {
        // Where a pixel covers half a meter
        assert_eq!(ModelSize::Pixels(24.0).unit(0.5), 12.0);
        let real = ModelSize::Meters {
            unit: 0.2,
            least: 4.0,
        };
        assert_eq!(real.unit(0.01), 0.2);
        assert_eq!(real.unit(0.5), 2.0);
    }

    #[test]
    fn a_layer_draws_the_same_with_the_same_meshes_placed_the_same_way() {
        let mesh = Arc::new(stem_mesh([255; 4]));
        let layer = |models: Vec<Model>| ModelLayer {
            origin: Local::new(45.0, 6.0),
            models: models.into(),
        };
        let one = layer(vec![model(&mesh)]);
        assert!(one.same(&one.clone()));
        // Made again as it was
        assert!(one.same(&layer(vec![model(&mesh)])));
        let mut moved = model(&mesh);
        moved.position[2] += 1.0;
        assert!(!one.same(&layer(vec![moved])));
        let mut faint = model(&mesh);
        faint.look = ModelLook::Ghost(0.5);
        assert!(!one.same(&layer(vec![faint])));
        // Told by the mesh itself: another of the same vertices is sent to the GPU again
        let other = Arc::new(Mesh::clone(&mesh));
        assert!(!one.same(&layer(vec![model(&other)])));
        assert!(!one.same(&layer(vec![model(&mesh), model(&mesh)])));
    }
}
