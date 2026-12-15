//! A flight as models and symbols on the map: the aircraft with its camera and the obstacles
//! around it, its home point and the photos it took, in the colors their host gives.

use std::f32::consts::FRAC_PI_2;
use std::ops::Range;
use std::sync::Arc;

use dronerefly_map::math::{Mat4, Vec3};
use dronerefly_map::{Disc, Mesh, Model, ModelLook, ModelSize, Part, SolidVertex, Stem, Symbol};

use crate::models::{self, AircraftColors, CAMERA_DEPTH};
use crate::photos::{Photos, Shot};
use crate::pose::Pose;

/// The opacity of the aircraft as a ghost
const GHOST_OPACITY: f32 = 0.45;
/// The opacity of a photo's pinhole, but for the last photo taken
const PHOTO_OPACITY: f32 = 0.45;
/// Meters over the land from which the aircraft has a stem down to it
const STEM_FROM: f32 = 0.5;
/// The stem's width, in pixels
const STEM_WIDTH: f32 = 1.5;
/// The radius of a photo's mark and the width of the ring around it, in points, and its
/// opacity; then the last photo's, in full
const MARK: (f32, f32, f32) = (3.0, 1.0, 0.7);
const LAST_MARK: (f32, f32, f32) = (4.5, 1.5, 1.0);
/// The size of a unit of the home point's model, in the aircraft's
const HOME_SIZE: f32 = 1.6;

/// The colors of a flight's models, in sRGB
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colors {
    pub aircraft: AircraftColors,
    /// The camera's pinhole
    pub camera: [u8; 4],
    /// The camera's pinhole while it records; clear: as when it doesn't
    pub recording: [u8; 4],
    /// The pinholes of the photos taken, and their marks from far: set apart from the camera's
    pub photo: [u8; 4],
    /// The ring around a photo's mark, to stand out on the track
    pub mark_ring: [u8; 4],
    pub home: [u8; 4],
    /// The line from the aircraft down to the ground
    pub stem: [u8; 4],
}

/// The models of a flight in their colors, made once: the same meshes from a frame to the
/// next
#[derive(Debug)]
pub struct Look {
    colors: Colors,
    aircraft: Arc<Mesh<SolidVertex>>,
    camera: Arc<Mesh<SolidVertex>>,
    recording: Arc<Mesh<SolidVertex>>,
    photo: Arc<Mesh<SolidVertex>>,
    home: Arc<Mesh<SolidVertex>>,
    arc: Arc<Mesh<SolidVertex>>,
    /// The photos as last made into models, and into marks
    photos: Option<(PhotosKey, Arc<[Model]>)>,
    marks: Option<(MarksKey, Arc<[Symbol]>)>,
}

/// What the models of the photos are made from: the photos, those shown, the last one, their
/// size and how much they show
type PhotosKey = (Arc<[Shot]>, Range<usize>, Option<usize>, ModelSize, f32);
/// What the marks of the photos are made from: the photos, those shown, the last one and the
/// pixels of a point
type MarksKey = (Arc<[Shot]>, Range<usize>, Option<usize>, f32);

impl Look {
    pub fn new(colors: Colors) -> Look {
        let camera = |color| Arc::new(models::camera_mesh(color, CAMERA_DEPTH));
        Look {
            colors,
            aircraft: Arc::new(models::aircraft_mesh(colors.aircraft)),
            camera: camera(colors.camera),
            recording: camera(colors.recording),
            photo: camera(colors.photo),
            home: Arc::new(models::home_mesh(colors.home)),
            arc: Arc::new(models::arc_mesh()),
            photos: None,
            marks: None,
        }
    }

    pub fn colors(&self) -> Colors {
        self.colors
    }

    /// The aircraft as it is at a time, over everything: with its camera turned by the gimbal,
    /// the arcs of the obstacles around it and a stem down to the land; a ghost where its pose
    /// is guessed. `size` is for a unit of its model, which is about two wide.
    pub fn aircraft(&self, pose: &Pose, size: ModelSize) -> Model {
        let attitude = [pose.yaw, pose.pitch, pose.roll];
        let body = turned(attitude);
        let mut parts = vec![Part {
            mesh: self.aircraft.clone(),
            placed: body,
            tint: None,
        }];
        if let Some((pitch, heading)) = pose.gimbal {
            // In red while it records
            let mesh = if pose.recording && self.colors.recording[3] > 0 {
                &self.recording
            } else {
                &self.camera
            };
            parts.push(Part {
                mesh: mesh.clone(),
                placed: pinhole(&body, pitch, heading),
                tint: None,
            });
        }
        // Each arc turned to its side, clockwise from the nose
        for (side, color) in pose.obstacles.into_iter().enumerate() {
            if let Some(color) = color {
                parts.push(Part {
                    mesh: self.arc.clone(),
                    placed: body.mul(&Mat4::rotation_z(-(side as f32) * FRAC_PI_2)),
                    tint: Some(color),
                });
            }
        }
        let high = pose.position[2] - pose.floor > STEM_FROM;
        Model {
            position: pose.position,
            size,
            look: if pose.ghost {
                ModelLook::Ghost(GHOST_OPACITY)
            } else {
                ModelLook::Solid
            },
            over: true,
            stem: (high && !pose.ghost).then_some(Stem {
                floor: pose.floor,
                color: self.colors.stem,
                width: STEM_WIDTH,
            }),
            parts,
        }
    }

    /// The home point at a place, on the land and among what stands on it, whatever its
    /// distance: `pixels` are those of a unit of the aircraft's model
    pub fn home(&self, at: Vec3, pixels: f32) -> Model {
        Model {
            position: at,
            size: ModelSize::Pixels(pixels * HOME_SIZE),
            look: ModelLook::Solid,
            over: false,
            stem: None,
            parts: vec![Part {
                mesh: self.home.clone(),
                placed: Mat4::IDENTITY,
                tint: None,
            }],
        }
    }

    /// The photos shown as pinholes, each where it was taken and turned as the camera was, at
    /// the aircraft's size: the last one taken in full, the others faint, all of them `shown`
    /// from 0 to 1. Made again only when they change.
    pub fn photos(&mut self, photos: &Photos, size: ModelSize, shown: f32) -> Arc<[Model]> {
        if let Some(((shots, range, last, sized, opacity), models)) = &self.photos {
            if Arc::ptr_eq(shots, &photos.shots)
                && *range == photos.shown
                && *last == photos.last
                && *sized == size
                && *opacity == shown
            {
                return models.clone();
            }
        }
        let shots = photos.shots.get(photos.shown.clone()).unwrap_or_default();
        let models: Arc<[Model]> = shots
            .iter()
            .zip(photos.shown.clone())
            .map(|(shot, index)| {
                let last = photos.last == Some(index);
                let opacity = if last { 1.0 } else { PHOTO_OPACITY } * shown.clamp(0.0, 1.0);
                Model {
                    position: shot.position,
                    size,
                    look: ModelLook::Clear(opacity),
                    over: true,
                    stem: None,
                    parts: vec![Part {
                        mesh: self.photo.clone(),
                        placed: pinhole(&turned(shot.attitude), shot.pitch, shot.heading),
                        tint: None,
                    }],
                }
            })
            .collect();
        let key = (
            photos.shots.clone(),
            photos.shown.clone(),
            photos.last,
            size,
            shown,
        );
        self.photos = Some((key, models.clone()));
        models
    }

    /// The photos shown as marks on the track, from far, where pinholes would cover each
    /// other: discs in the photos' color, ringed, the last one taken larger, in full and over
    /// the others. `scale` is the pixels of a point. Made again only when they change.
    pub fn marks(&mut self, photos: &Photos, scale: f32) -> Arc<[Symbol]> {
        if let Some(((shots, range, last, scaled), marks)) = &self.marks {
            if Arc::ptr_eq(shots, &photos.shots)
                && *range == photos.shown
                && *last == photos.last
                && *scaled == scale
            {
                return marks.clone();
            }
        }
        let [r, g, b, a] = self.colors.photo;
        let mark = |shot: &Shot, (radius, ring, opacity): (f32, f32, f32)| Symbol {
            position: shot.position,
            icon: Disc {
                radius: radius * scale,
                color: [r, g, b, (f32::from(a) * opacity).round() as u8],
                ring_width: ring * scale,
                ring: self.colors.mark_ring,
            },
        };
        let shots = photos.shots.get(photos.shown.clone()).unwrap_or_default();
        let last = photos
            .last
            .filter(|last| photos.shown.contains(last))
            .and_then(|last| photos.shots.get(last));
        let marks: Arc<[Symbol]> = shots
            .iter()
            .zip(photos.shown.clone())
            .filter(|(_, index)| photos.last != Some(*index))
            .map(|(shot, _)| mark(shot, MARK))
            .chain(last.map(|shot| mark(shot, LAST_MARK)))
            .collect();
        let key = (
            photos.shots.clone(),
            photos.shown.clone(),
            photos.last,
            scale,
        );
        self.marks = Some((key, marks.clone()));
        marks
    }
}

/// The aircraft's model turned as the aircraft is: its roll, its pitch, then its heading
fn turned([yaw, pitch, roll]: [f32; 3]) -> Mat4 {
    Mat4::rotation_z(-yaw)
        .mul(&Mat4::rotation_x(pitch))
        .mul(&Mat4::rotation_y(roll))
}

/// The camera's pinhole on an aircraft turned by `body`: at its lens, but turned by the gimbal
/// alone
fn pinhole(body: &Mat4, pitch: f32, heading: f32) -> Mat4 {
    let lens = body.transform(models::LENS);
    Mat4::translation([lens[0], lens[1], lens[2]])
        .mul(&Mat4::rotation_z(-heading))
        .mul(&Mat4::rotation_x(pitch.clamp(-1.6, 1.6)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> Look {
        Look::new(Colors {
            aircraft: AircraftColors {
                front: [255, 0, 0, 255],
                rear: [128; 4],
                body: [40; 4],
                edge: [200; 4],
            },
            camera: [255; 4],
            recording: [255, 0, 0, 255],
            photo: [0, 0, 255, 255],
            mark_ring: [10, 10, 10, 255],
            home: [255, 200, 0, 255],
            stem: [240; 4],
        })
    }

    fn pose() -> Pose {
        Pose {
            position: [0.0, 0.0, 130.0],
            floor: 100.0,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            gimbal: Some((-0.5, 0.0)),
            ghost: false,
            obstacles: [None; 4],
            recording: false,
        }
    }

    const SIZE: ModelSize = ModelSize::Pixels(24.0);

    #[test]
    fn the_aircraft_has_its_camera_at_the_lens_and_a_stem_while_it_flies() {
        let look = look();
        let model = look.aircraft(&pose(), SIZE);
        assert!(model.over);
        assert_eq!(model.look, ModelLook::Solid);
        assert_eq!(model.stem.map(|stem| stem.floor), Some(100.0));
        assert_eq!(model.parts.len(), 2);
        let [x, y, z, _] = model.parts[1].placed.transform([0.0; 3]);
        assert_eq!([x, y, z], models::LENS);
        assert!(Arc::ptr_eq(&model.parts[1].mesh, &look.camera));
        // On the ground, no stem; recording, the camera in its color
        let landed = Pose {
            position: [0.0, 0.0, 100.2],
            recording: true,
            ..pose()
        };
        let model = look.aircraft(&landed, SIZE);
        assert_eq!(model.stem, None);
        assert!(Arc::ptr_eq(&model.parts[1].mesh, &look.recording));
        // Without a gimbal, no camera
        let bare = Pose {
            gimbal: None,
            ..pose()
        };
        assert_eq!(look.aircraft(&bare, SIZE).parts.len(), 1);
    }

    #[test]
    fn a_guessed_aircraft_is_a_ghost_without_a_stem() {
        let guessed = Pose {
            ghost: true,
            ..pose()
        };
        let model = look().aircraft(&guessed, SIZE);
        assert_eq!(model.look, ModelLook::Ghost(GHOST_OPACITY));
        assert_eq!(model.stem, None);
    }

    #[test]
    fn each_obstacle_is_an_arc_in_its_color_turned_to_its_side() {
        let red = [255, 0, 0, 255];
        let near = Pose {
            obstacles: [None, Some(red), None, None],
            ..pose()
        };
        let model = look().aircraft(&near, SIZE);
        let arc = model.parts.last().unwrap();
        assert_eq!(arc.tint, Some(red));
        // What is ahead on the arc, to the north, is on the aircraft's right, to the east
        let [x, y, _, _] = arc.placed.transform([0.0, 1.0, 0.0]);
        assert!((x - 1.0).abs() < 1e-6 && y.abs() < 1e-6, "{x} {y}");
    }

    #[test]
    fn the_photos_are_made_again_only_when_they_change() {
        let shot = |t: f64| Shot {
            t,
            position: [t as f32, 0.0, 120.0],
            floor: 100.0,
            pitch: -1.0,
            heading: 0.5,
            attitude: [0.5, 0.0, 0.0],
        };
        let shots: Arc<[Shot]> = vec![shot(1.0), shot(2.0), shot(3.0)].into();
        let mut look = look();
        let photos = Photos {
            shots: shots.clone(),
            shown: 0..2,
            last: Some(1),
        };
        let models = look.photos(&photos, SIZE, 1.0);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].look, ModelLook::Clear(PHOTO_OPACITY));
        assert_eq!(models[1].look, ModelLook::Clear(1.0));
        assert_eq!(models[1].position, [2.0, 0.0, 120.0]);
        assert!(Arc::ptr_eq(&models, &look.photos(&photos, SIZE, 1.0)));
        let more = Photos {
            shown: 0..3,
            last: Some(2),
            ..photos
        };
        assert_eq!(look.photos(&more, SIZE, 0.5).len(), 3);
        assert_eq!(look.photos(&more, SIZE, 0.5)[2].look, ModelLook::Clear(0.5));
    }

    #[test]
    fn the_marks_of_the_photos_end_with_the_last_one_taken_larger_and_in_full() {
        let shot = |t: f64| Shot {
            t,
            position: [t as f32, 0.0, 120.0],
            floor: 100.0,
            pitch: -1.0,
            heading: 0.0,
            attitude: [0.0; 3],
        };
        let shots: Arc<[Shot]> = vec![shot(1.0), shot(2.0), shot(3.0)].into();
        let mut look = look();
        let photos = Photos {
            shots,
            shown: 0..3,
            last: Some(1),
        };
        // At two pixels per point
        let marks = look.marks(&photos, 2.0);
        let places: Vec<f32> = marks.iter().map(|mark| mark.position[0]).collect();
        assert_eq!(places, [1.0, 3.0, 2.0]);
        assert_eq!(marks[0].icon.radius, 6.0);
        assert_eq!(marks[0].icon.color, [0, 0, 255, 179]);
        assert_eq!(marks[2].icon.radius, 9.0);
        assert_eq!(marks[2].icon.ring_width, 3.0);
        assert_eq!(marks[2].icon.color, [0, 0, 255, 255]);
        assert!(Arc::ptr_eq(&marks, &look.marks(&photos, 2.0)));
        // The last one taken not among those shown: none larger
        let before = Photos {
            shown: 2..3,
            ..photos
        };
        let marks = look.marks(&before, 2.0);
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].icon.radius, 6.0);
    }
}
