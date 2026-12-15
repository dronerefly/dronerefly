//! A frame of a view: the uniforms of each draw, then the draws.

use std::f32::consts::FRAC_PI_2;

use super::gpu::Slot;
use super::map::linear;
use super::view::View;
use super::{Renderer, Uniforms};
use dronerefly_scene::camera::OrbitCamera;
use dronerefly_scene::frame::{Frame, TrackShown};
use dronerefly_scene::geo::{Local, Placement, EARTH_RADIUS};
use dronerefly_scene::globe::Globe;
use dronerefly_scene::math::{self, Mat4, Vec3};
use dronerefly_scene::models;
use dronerefly_scene::stars;
use dronerefly_scene::tiles::Draped;
use wgpu::util::DeviceExt as _;

/// The opacity of the track where something hides it
const HIDDEN_OPACITY: f32 = 0.35;
/// The opacity of the aircraft as a ghost
const GHOST_OPACITY: f32 = 0.45;
/// The opacity of a photo's pinhole, but for the last photo taken
const PHOTO_OPACITY: f32 = 0.45;

/// Toward the sun: from the south-west, high
const SUN: Vec3 = [-0.45, -0.55, 0.7];
/// The air around the globe: the height of its shell, how much it shows (none without a sky),
/// and the height over which its density falls by a third
const AIR: [f32; 4] = [150_000.0, 1.0, 10_000.0, 0.0];
/// The deep blue of thin air, seen from space against black or over the land straight down
const HAZE: [u8; 4] = [0x2a, 0x5c, 0xd8, 0xff];
/// The meters to the farthest land a view sees from which the air starts to show over it, and
/// from which it shows in full: nearer, it would tint the land by a few hundredths at the
/// most, for a walk through it at each pixel
const AIR_FROM: (f32, f32) = (8_000.0, 24_000.0);

/// The share of the eye's height above the land under it that the nearest plane of the view
/// is at, at the most: the ground at the eye's feet stays in the view wherever it looks, on
/// slopes too
const NEAR_OF_HEIGHT: f32 = 0.5;

/// The nearest plane of a frame's view, in meters from the eye: the camera's, by how far it
/// looks, or nearer for an eye close to the land. A pilot's eyes look at an aircraft hundreds
/// of meters away from under two meters above the ground: the camera's plane would cut the
/// ground before them out of the view.
fn near_plane(frame: &Frame) -> f32 {
    let camera = &frame.camera;
    if frame.globe > 0.0 {
        return camera.near();
    }
    let eye = camera.eye();
    // The land under the eye, on the sharpest of its tiles
    let under = frame
        .land
        .iter()
        .filter_map(|piece| {
            let terrain = &piece.terrain;
            let [west, north, east, south] = frame.local.tile_edges(terrain.id);
            let (u, v) = (
                (eye[0] - west) / (east - west),
                (north - eye[1]) / (north - south),
            );
            ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v))
                .then(|| (terrain.id.z, terrain.height_at_uv(u as f32, v as f32)))
        })
        .max_by_key(|(zoom, _)| *zoom);
    near_above(camera.near(), under.map(|(_, land)| eye[2] as f32 - land))
}

/// The nearest plane of a view whose camera has it at `near`, for an eye that many meters
/// above the land under it, where there is some
fn near_above(near: f32, above: Option<f32>) -> f32 {
    match above {
        Some(above) => near.min((above * NEAR_OF_HEIGHT).max(0.1)),
        None => near,
    }
}

/// From 0 below `from` to 1 above `to`, smoothly
fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from).max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of the air a frame shows over its land, from 0 to 1: all of it on the globe, or
/// where the view sees far, to the horizon or to where the land fades; none where all the land
/// it sees is near, as over a flight seen whole, in 2D or tilted
fn air_shown(frame: &Frame, aspect: f32) -> f32 {
    if frame.style.sky.is_none() {
        return 0.0;
    }
    if frame.globe > 0.0 {
        return 1.0;
    }
    // Down to the lowest land drawn, or the target's level before any is
    let lowest = frame
        .land
        .iter()
        .map(|piece| piece.terrain.heights.0)
        .fold(frame.camera.target[2] as f32, f32::min);
    air_over(&frame.camera, aspect, lowest, frame.fog)
}

/// [`air_shown`] of a camera over land down to a height, that fades from a distance of its
/// target to another
fn air_over(camera: &OrbitCamera, aspect: f32, lowest: f32, fog: Option<[f32; 2]>) -> f32 {
    // The flattest ways of the view: through its top corners; how steeply down they go
    let down = [0.0, aspect]
        .map(|x| -camera.ray([x, 0.0], [aspect, 1.0])[2])
        .into_iter()
        .fold(f32::INFINITY, f32::min);
    if down <= 0.02 {
        return 1.0;
    }
    // No way of the view goes farther to the land
    let reach = (camera.eye()[2] as f32 - lowest).max(0.0) / down;
    let far = smoothstep(AIR_FROM.0, AIR_FROM.1, reach);
    // Where the land fades into the sky, in the view or nearly: the air it fades through
    let fading = fog.map_or(0.0, |[start, _]| {
        let across = camera.distance * camera.pitch.cos().abs() + reach;
        smoothstep(start * 0.5, start, across)
    });
    far.max(fading)
}

/// How much the stars show in a frame, from 0 to 1: none under a sky without them, and then
/// nothing of them is drawn
fn stars_shown(frame: &Frame, globe: &Globe, aspect: f32) -> f32 {
    let wanted = frame.style.sky.is_some_and(|sky| sky.stars > 0.0);
    if !wanted {
        return 0.0;
    }
    stars_past(globe, &frame.camera, aspect)
}

/// [`stars_shown`] of a camera over a globe: as far as the view is on the globe, where it sees
/// past it into space; none on the land seen flat, or where the globe fills the view
fn stars_past(globe: &Globe, camera: &OrbitCamera, aspect: f32) -> f32 {
    if globe.transition <= 0.0 || !globe.leaves_space(camera, aspect) {
        return 0.0;
    }
    globe.transition.min(1.0)
}

impl Renderer {
    /// Writes the uniforms of the frame's draws, then draws it into the view's image
    pub(super) fn draw(
        &self,
        view: &View,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame,
        size: [u32; 2],
    ) {
        let style = &frame.style;
        let camera = &frame.camera;
        let aspect = size[0] as f32 / size[1] as f32;
        // From the eye: each draw moved by the way from the eye to where its vertices are
        // from, worked out here in full precision, and widened from the scale of its own frame
        // to the camera's
        let view_proj = camera.view_projection_from(aspect, near_plane(frame));
        let eye = camera.eye();
        let placed = |placement: Placement| {
            let [x, y] = placement.offset;
            let k = placement.scale as f32;
            Mat4::translation(math::between(eye, [x, y, 0.0])).mul(&Mat4::scaling([k, k, 1.0]))
        };
        let from_eye = |origin: &Local| placed(frame.local.place(origin));
        // On the globe as far as the view has turned into it: what has a frame of its own is
        // bent in the shaders, the aircraft and the home point here
        let globe = Globe {
            local: frame.local,
            transition: frame.globe,
            at: [camera.target[0], camera.target[1]],
        };
        let bent = |origin: &Local| {
            let [x, y] = frame.local.nearest(origin.world());
            [x as f32, y as f32, (1.0 / origin.meters()) as f32, 1.0]
        };
        // The flight, in the frame of its track: the aircraft and the home point moved into
        // the camera's
        let layer = frame.flight.as_ref();
        let flown = layer.map_or(Mat4::IDENTITY, |layer| from_eye(&layer.track.origin));
        let into_view = |layer: &dronerefly_scene::frame::FlightLayer, at: Vec3| {
            frame.local.place(&layer.track.origin).apply(at)
        };
        let aircraft = layer.and_then(|layer| {
            let mut pose = layer.aircraft?;
            let at = into_view(layer, pose.position);
            if !globe.faces(camera, math::wide(at)) {
                return None;
            }
            pose.position = globe.bend_f32(at);
            // The stem down to the land under it, as bent
            let ground = globe.bend_f32([at[0], at[1], pose.floor]);
            pose.floor = ground[2] + (pose.position[2] - at[2]);
            Some(pose)
        });
        let home = layer.and_then(|layer| {
            let at = into_view(layer, layer.home?);
            globe
                .faces(camera, math::wide(at))
                .then(|| globe.bend_f32(at))
        });
        // Meters per pixel at a distance, so that a model keeps its size on the screen
        let per_pixel = |at: Vec3| {
            let distance = math::length(camera.from_eye(at)).max(0.1);
            2.0 * distance * (dronerefly_scene::camera::FOV_Y / 2.0).tan() / size[1] as f32
        };
        // The scale of the models at a place: the aircraft is about two units wide
        let model_scale = |at: Vec3| {
            let on_screen = per_pixel(at) * style.model_pixels;
            style
                .model_meters
                .map_or(on_screen, |meters| (meters / 2.0).max(on_screen / 6.0))
        };
        // The aircraft at a place and turned as it is, at a scale
        let body = |at: Vec3, [yaw, pitch, roll]: [f32; 3], k: f32| {
            Mat4::translation(camera.from_eye(at))
                .mul(&Mat4::rotation_z(-yaw))
                .mul(&Mat4::rotation_x(pitch))
                .mul(&Mat4::rotation_y(roll))
                .mul(&Mat4::scaling([k, k, k]))
        };
        // The camera's pinhole on an aircraft, at its lens, but turned by the gimbal alone
        let pinhole = |body: &Mat4, pitch: f32, heading: f32, k: f32| {
            let lens = body.transform(models::LENS);
            Mat4::translation([lens[0], lens[1], lens[2]])
                .mul(&Mat4::rotation_z(-heading))
                .mul(&Mat4::rotation_x(pitch.clamp(-1.6, 1.6)))
                .mul(&Mat4::scaling([k, k, k]))
        };
        // The photos' pinholes, each where it was taken and turned by the gimbal, at its size
        // on the screen: the last one taken in full, the others faint
        let photos: Vec<super::PhotoInstance> = layer
            .and_then(|layer| Some((layer, layer.photos.as_ref()?)))
            .map(|(layer, photos)| {
                let shown = style.track_shown.clamp(0.0, 1.0);
                let shots = photos.shots.get(photos.shown.clone()).unwrap_or_default();
                shots
                    .iter()
                    .zip(photos.shown.clone())
                    .filter_map(|(shot, index)| {
                        let at = into_view(layer, shot.position);
                        if !globe.faces(camera, math::wide(at)) {
                            return None;
                        }
                        let at = globe.bend_f32(at);
                        // As the aircraft's camera was then: on the aircraft, at its size
                        let k = model_scale(at);
                        let body = body(at, shot.attitude, k);
                        let model = pinhole(&body, shot.pitch, shot.heading, k);
                        let last = photos.last == Some(index);
                        Some(super::PhotoInstance {
                            model: model.to_cols_array(),
                            opacity: if last { 1.0 } else { PHOTO_OPACITY } * shown,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let sun = math::normalize(SUN);
        let land = frame.map.map_or(style.ground, |palette| palette.land());
        // From the camera's target, seen from the eye; none: so far that nothing fades
        let middle = math::between(eye, camera.target);
        let fog = match frame.fog {
            Some([start, end]) => [middle[0], middle[1], start, end.max(start + 1.0)],
            None => [middle[0], middle[1], 1e30, 2e30],
        };
        let air = air_shown(frame, aspect);
        let uniforms = |model: Mat4, color: [f32; 4], width: f32| Uniforms {
            view_proj: view_proj.to_cols_array(),
            model: model.to_cols_array(),
            color,
            light: [sun[0], sun[1], sun[2], 0.0],
            // The track's width at one point per pixel is 3.5: the dashes scale with it
            viewport: [
                size[0] as f32,
                size[1] as f32,
                width,
                style.line_width / 3.5,
            ],
            fog_color: linear(style.sky.map_or(style.background, |sky| sky.horizon)),
            fog,
            tint: linear(style.imagery_tint),
            clip: [0.0, 0.0, 1.0, 1.0],
            skin: [0.0, 0.0, 1.0, 1.0],
            origin: [0.0; 4],
            globe: globe.uniform(),
            eye: {
                let eye = globe.eye_from_touch(eye);
                [
                    eye[0] as f32,
                    eye[1] as f32,
                    eye[2] as f32,
                    EARTH_RADIUS as f32,
                ]
            },
            air: [AIR[0], AIR[1] * air, AIR[2], 0.0],
            air_color: linear(HAZE),
            tile: [0.0; 4],
            dem: [0.0; 4],
        };
        // Gathered, then sent at once: a write of its own each would ask a buffer of its own
        let writes = std::cell::RefCell::new(Vec::new());
        let write = |slot: &Slot, u: Uniforms| {
            writes.borrow_mut().push((slot.buffer.clone(), u));
        };
        let slots = &view.slots;
        let none = [0.0; 4];
        // Each part of the land, with its texture: the map has its own colors
        for (piece, slot) in frame.land.iter().zip(&view.pieces) {
            let mut u = uniforms(from_eye(&piece.terrain.origin), linear(land), 0.0);
            if let Some(skin) = &piece.skin {
                u.light[3] = 1.0;
                if matches!(skin, Draped::Map(_)) {
                    u.tint = [0.0; 4];
                }
            }
            u.clip = piece.rect();
            u.skin = piece.skin_rect();
            u.origin = bent(&piece.terrain.origin);
            let terrain = &piece.terrain;
            let (depth, out) = terrain.skirt();
            u.tile = [
                terrain.width() as f32,
                depth as f32,
                out as f32,
                terrain.origin.meters() as f32,
            ];
            let [x, y, scale] = terrain.on_dem();
            u.dem = [x as f32, y as f32, scale as f32, terrain.cells as f32];
            write(slot, u);
        }
        // The track's, bent from its frame
        let track_origin = layer.map_or([0.0; 4], |layer| bent(&layer.track.origin));
        // As high over the ground as the style has them
        let risen = style.track_risen.clamp(0.0, 1.0);
        let track_uniforms = |color: [f32; 4], width: f32| {
            let mut u = uniforms(flown, color, width);
            u.origin = track_origin;
            u.tint = [0.0, 0.0, 0.0, risen];
            u
        };
        // The curtain rises as the buildings do, by the light's last value
        let mut curtain = track_uniforms([0.0, 0.0, 0.0, style.curtain_shown], 0.0);
        curtain.light[3] = risen;
        write(&slots.curtain, curtain);
        // Lines take their opacity from the light's last value, below one
        let faded = |mut u: Uniforms, opacity: f32| {
            if opacity < 1.0 {
                u.light[3] = opacity.max(1e-3);
            }
            u
        };
        let shown = style.track_shown.clamp(0.0, 1.0);
        write(
            &slots.casing,
            faded(
                track_uniforms(linear(style.casing), style.line_width + 3.0),
                shown,
            ),
        );
        write(
            &slots.line,
            faded(track_uniforms(none, style.line_width), shown),
        );
        let mut hidden = track_uniforms(none, style.line_width * 0.7);
        hidden.light = [0.0, 0.0, 0.0, HIDDEN_OPACITY * shown.max(1e-3)];
        write(&slots.hidden, hidden);
        // The buildings' light turns with the view: from behind the viewer, on the left
        let (sy, cy) = frame.camera.yaw.sin_cos();
        let (back, left) = ([-sy, -cy], [-cy, sy]);
        let (s35, c35) = 0.6f32.sin_cos();
        // How far each set has risen, in the light's last value
        for (gpu, (buildings, risen)) in view.buildings.iter().zip(&frame.buildings) {
            // On a map, in its color
            let walls = frame.map.map_or(none, |palette| linear(palette.walls()));
            let mut lit = uniforms(from_eye(&buildings.origin), walls, 0.0);
            lit.origin = bent(&buildings.origin);
            lit.light = [
                back[0] * c35 + left[0] * s35,
                back[1] * c35 + left[1] * s35,
                0.0,
                risen.clamp(0.0, 1.0),
            ];
            write(&gpu.slot, lit);
        }
        let mut draw_aircraft = None;
        if let Some(pose) = aircraft {
            let k = model_scale(pose.position);
            let model = body(pose.position, [pose.yaw, pose.pitch, pose.roll], k);
            // A ghost takes its opacity from the light's last value
            let ghostly = |mut u: Uniforms| {
                if pose.ghost {
                    u.light[3] = GHOST_OPACITY;
                }
                u
            };
            write(&slots.aircraft, ghostly(uniforms(model, none, 0.0)));
            // Each arc turned to its side, clockwise from the nose
            for (side, (slot, color)) in slots.obstacles.iter().zip(pose.obstacles).enumerate() {
                if let Some(color) = color {
                    let turned = model.mul(&Mat4::rotation_z(-(side as f32) * FRAC_PI_2));
                    write(slot, uniforms(turned, linear(color), 0.0));
                }
            }
            if let Some((pitch, heading)) = pose.gimbal {
                let camera = pinhole(&model, pitch, heading, k);
                write(&slots.camera, ghostly(uniforms(camera, none, 0.0)));
            }
            let floor = pose.floor;
            let height = pose.position[2] - floor;
            if height > 0.5 && !pose.ghost {
                let w = per_pixel(pose.position) * 1.5;
                let stem =
                    Mat4::translation(camera.from_eye([pose.position[0], pose.position[1], floor]))
                        .mul(&Mat4::scaling([w, w, height]));
                write(&slots.stem, uniforms(stem, none, 0.0));
                draw_aircraft = Some(true);
            } else {
                draw_aircraft = Some(false);
            }
        }
        if let Some(home) = home {
            let k = per_pixel(home) * style.model_pixels * 1.6;
            let model = Mat4::translation(camera.from_eye(home)).mul(&Mat4::scaling([k, k, k]));
            write(&slots.home, uniforms(model, none, 0.0));
        }

        // The sky: the camera's right and up, to the edges of the view, and its forward
        if let Some(sky) = style.sky {
            let forward = math::normalize(math::between(eye, camera.target));
            let right = math::cross(forward, [0.0, 0.0, 1.0]);
            // Straight down, the right of its heading
            let right = if math::length(right) < 1e-4 {
                [camera.yaw.cos(), -camera.yaw.sin(), 0.0]
            } else {
                math::normalize(right)
            };
            let up = math::cross(right, forward);
            let half = (dronerefly_scene::camera::FOV_Y / 2.0).tan();
            let basis = Mat4([
                [
                    right[0] * half * aspect,
                    right[1] * half * aspect,
                    right[2] * half * aspect,
                    0.0,
                ],
                [up[0] * half, up[1] * half, up[2] * half, 0.0],
                [forward[0], forward[1], forward[2], 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ]);
            // The sky itself in full, wherever it shows
            let mut u = uniforms(basis, linear(sky.zenith), 0.0);
            u.air[1] = AIR[1];
            write(&slots.sky, u);
        }
        // The stars: their ways turned from the frame of the sky into the view's, east, north
        // and up where the globe touches the land
        let starry = stars_shown(frame, &globe, aspect);
        if let (Some(sky), true) = (style.sky, starry > 0.0) {
            let (lat, lon) = globe.place();
            let turn = stars::from_sky(lat, lon);
            write(
                &slots.stars,
                uniforms(turn, [1.0, 1.0, 1.0, starry], sky.stars),
            );
        }
        if !photos.is_empty() {
            write(&slots.photos, uniforms(Mat4::IDENTITY, none, 0.0));
        }
        let photos = (!photos.is_empty()).then(|| {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("dronerefly-scene photos"),
                contents: bytemuck::cast_slice(&photos),
                usage: wgpu::BufferUsages::VERTEX,
            });
            (buffer, photos.len() as u32)
        });

        send(device, encoder, &writes.into_inner());

        let (Some(target), Some(models)) = (&view.target, &view.models) else {
            return;
        };
        let [r, g, b, a] = linear(style.background);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("dronerefly-scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: f64::from(r),
                        g: f64::from(g),
                        b: f64::from(b),
                        a: f64::from(a),
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        // The tiles drawn whole first, with the pipeline that leaves no pixel out; then those
        // drawn in part
        for (pipeline, whole) in self.terrain.iter().zip([true, false]) {
            pass.set_pipeline(pipeline);
            let land = frame.land.iter().zip(&view.pieces).zip(&view.cells);
            for ((piece, slot), &cells) in land {
                if (piece.rect() == [0.0, 0.0, 1.0, 1.0]) != whole {
                    continue;
                }
                let terrain = &piece.terrain;
                let (north, south) = terrain.caps();
                let key = (cells, north, south);
                let Some((_, grid)) = view.grids.iter().find(|(k, _)| *k == key) else {
                    continue;
                };
                let heights = match &terrain.dem {
                    Some(dem) => {
                        let Some(gpu) = view
                            .dems
                            .iter()
                            .find(|d| std::sync::Arc::ptr_eq(&d.of, dem))
                        else {
                            continue;
                        };
                        &gpu.heights
                    }
                    None => &self.sea_level,
                };
                let skin = piece
                    .skin
                    .as_ref()
                    .and_then(|skin| view.skins.iter().find(|s| s.of.same(skin)));
                pass.set_bind_group(0, &slot.group, &[]);
                pass.set_bind_group(1, skin.map_or(&self.blank, |s| &s.image), &[]);
                pass.set_bind_group(2, heights, &[]);
                grid.draw(&mut pass, u32::MAX);
            }
        }
        // The sky after the land, where none of it is: under it, the walk through the air of
        // each of its pixels would be for nothing
        if style.sky.is_some() {
            pass.set_pipeline(&self.sky);
            pass.set_bind_group(0, &slots.sky.group, &[]);
            pass.draw(0..3, 0..1);
        }
        // The stars over the sky, where the land leaves it: sent to the GPU by the first frame
        // that draws them
        if starry > 0.0 {
            let (instances, count) = self.star_instances.get_or_init(|| {
                let instances = stars::instances();
                let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("dronerefly-scene stars"),
                    contents: bytemuck::cast_slice(&instances),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                (buffer, instances.len() as u32)
            });
            pass.set_pipeline(&self.stars);
            pass.set_bind_group(0, &slots.stars.group, &[]);
            pass.set_vertex_buffer(0, instances.slice(..));
            pass.draw(0..4, 0..*count);
        }

        // As thinned for this view: up to a time, to its last point kept before it
        let shown = layer
            .zip(view.track.as_ref())
            .and_then(|(layer, track)| match layer.shown {
                TrackShown::All => Some((track.shown()?, u32::MAX)),
                TrackShown::Until(t) => {
                    let track = track.shown()?;
                    Some((track, track.of.segments_until(Some(t)) as u32))
                }
                TrackShown::Trail { .. } => {
                    let trail = view.trail.as_ref()?;
                    Some((trail.gpu.shown()?, u32::MAX))
                }
                TrackShown::Hidden => None,
            });
        // The first segments of a track with a pair of pipelines: those drawn whole, then
        // those that leave pixels out, each with its own
        let lines = |pass: &mut wgpu::RenderPass<'_>,
                     pipelines: &[wgpu::RenderPipeline; 2],
                     slot: &Slot,
                     track: &super::view::TrackLevel,
                     segments: u32| {
            for (pipeline, (buffers, count)) in pipelines.iter().zip(track.lines(segments)) {
                if count > 0 {
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &slot.group, &[]);
                    buffers.draw(pass, count.saturating_mul(6));
                }
            }
        };
        if let Some((track, segments)) = shown {
            lines(&mut pass, &self.casing, &slots.casing, track, segments);
            lines(&mut pass, &self.line, &slots.line, track, segments);
        }

        pass.set_pipeline(&self.solid);
        if home.is_some() {
            pass.set_bind_group(0, &slots.home.group, &[]);
            models.home.draw(&mut pass, u32::MAX);
        }
        if draw_aircraft == Some(true) {
            pass.set_bind_group(0, &slots.stem.group, &[]);
            models.stem.draw(&mut pass, u32::MAX);
        }

        pass.set_pipeline(&self.buildings);
        for (gpu, (_, risen)) in view.buildings.iter().zip(&frame.buildings) {
            if *risen > 0.0 {
                pass.set_bind_group(0, &gpu.slot.group, &[]);
                gpu.mesh.draw(&mut pass, u32::MAX);
            }
        }
        // The track where the buildings or the terrain hide it
        if let Some((track, segments)) = shown {
            lines(&mut pass, &self.hidden, &slots.hidden, track, segments);
        }

        // Over everything opaque
        if let Some((track, segments)) = shown.filter(|_| style.curtain_shown > 0.0) {
            pass.set_pipeline(&self.curtain);
            pass.set_bind_group(0, &slots.curtain.group, &[]);
            track.curtain.draw(&mut pass, segments.saturating_mul(6));
        }
        drop(pass);

        // The aircraft, its camera and the photos last, over the whole scene: on a depth of
        // their own, so that neither the track nor the terrain hides them
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("dronerefly-scene aircraft"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.color,
                depth_slice: None,
                resolve_target: Some(&target.resolved),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        // The photos first, as the aircraft's camera: sized on the screen, they would sink into
        // the land under them
        if let Some((instances, count)) = &photos {
            let mesh = &models.photo;
            pass.set_pipeline(&self.photos);
            pass.set_bind_group(0, &slots.photos.group, &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_vertex_buffer(1, instances.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.count, 0, 0..*count);
        }
        if let (Some(pose), true) = (aircraft, draw_aircraft.is_some()) {
            let pipelines = if pose.ghost {
                vec![&self.ghost_depth, &self.ghost]
            } else {
                vec![&self.solid]
            };
            for pipeline in pipelines {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &slots.aircraft.group, &[]);
                models.aircraft.draw(&mut pass, u32::MAX);
                if pose.gimbal.is_some() {
                    // In red while it records
                    let camera = if pose.recording && style.recording[3] > 0 {
                        &models.recording
                    } else {
                        &models.camera
                    };
                    pass.set_bind_group(0, &slots.camera.group, &[]);
                    camera.draw(&mut pass, u32::MAX);
                }
            }
            // The arcs of the obstacles after it, so that it hides them where it is nearer
            pass.set_pipeline(&self.tinted);
            for (slot, color) in slots.obstacles.iter().zip(pose.obstacles) {
                if color.is_some() {
                    pass.set_bind_group(0, &slot.group, &[]);
                    models.arc.draw(&mut pass, u32::MAX);
                }
            }
        }
    }
}

/// Sends the uniforms of a frame into their buffers: all in one buffer, then copied from it
fn send(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    writes: &[(wgpu::Buffer, Uniforms)],
) {
    if writes.is_empty() {
        return;
    }
    let all: Vec<Uniforms> = writes.iter().map(|(_, u)| *u).collect();
    let upload = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("dronerefly-scene uniforms upload"),
        contents: bytemuck::cast_slice(&all),
        usage: wgpu::BufferUsages::COPY_SRC,
    });
    let size = std::mem::size_of::<Uniforms>() as u64;
    for (index, (buffer, _)) in writes.iter().enumerate() {
        encoder.copy_buffer_to_buffer(&upload, index as u64 * size, buffer, 0, size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dronerefly_scene::camera::TOP;

    #[test]
    fn the_nearest_plane_comes_nearer_for_an_eye_close_to_the_land() {
        // A pilot's eyes, looking at an aircraft 555 m away: the ground at their feet is seen
        assert_eq!(near_above(5.55, Some(1.7)), 0.85);
        // High over the land, or over none: the camera's
        assert_eq!(near_above(5.55, Some(300.0)), 5.55);
        assert_eq!(near_above(5.55, None), 5.55);
        // Under the land, as before it settles on it: never at the eye itself
        assert_eq!(near_above(5.55, Some(-3.0)), 0.1);
    }

    #[test]
    fn the_stars_show_only_from_the_globe_where_the_view_sees_past_it() {
        let local = Local::new(45.0, 6.0);
        let globe = |transition: f32| Globe {
            local,
            transition,
            at: [0.0; 2],
        };
        let aspect = 16.0 / 9.0;
        let whole = OrbitCamera::top([0.0; 3], 16_000_000.0);
        // The whole globe in space: all of them, and fewer as the view turns back to the land
        assert_eq!(stars_past(&globe(1.0), &whole, aspect), 1.0);
        assert_eq!(stars_past(&globe(0.25), &whole, aspect), 0.25);
        // Seen flat: none, wherever the camera looks
        assert_eq!(stars_past(&globe(0.0), &whole, aspect), 0.0);
        // The globe from side to side of the view: none to draw
        let filled = OrbitCamera::top([0.0; 3], 500_000.0);
        assert_eq!(stars_past(&globe(1.0), &filled, aspect), 0.0);
        // Tilted toward its horizon: over it
        let tilted = OrbitCamera {
            pitch: 0.3,
            ..filled
        };
        assert_eq!(stars_past(&globe(1.0), &tilted, aspect), 1.0);
    }

    #[test]
    fn the_air_shows_only_where_the_view_sees_far() {
        let camera = |pitch: f32, distance: f32| OrbitCamera {
            target: [0.0, 0.0, 200.0],
            yaw: 0.3,
            pitch,
            distance,
        };
        let (aspect, fog) = (16.0 / 9.0, Some([60_000.0, 90_000.0]));
        // A flight seen whole, from above or tilted: no air to walk through
        assert_eq!(air_over(&camera(TOP, 800.0), aspect, 150.0, fog), 0.0);
        assert_eq!(air_over(&camera(0.7, 800.0), aspect, 150.0, fog), 0.0);
        // Toward the horizon, or from far: all of it
        assert_eq!(air_over(&camera(0.1, 800.0), aspect, 150.0, fog), 1.0);
        assert_eq!(air_over(&camera(0.7, 200_000.0), aspect, 150.0, fog), 1.0);
        assert_eq!(air_over(&camera(TOP, 200_000.0), aspect, 150.0, None), 1.0);
        // In between, more of it the farther the view sees
        let shown = [3_000.0, 8_000.0, 12_000.0, 30_000.0]
            .map(|distance| air_over(&camera(0.7, distance), aspect, 150.0, fog));
        assert!(shown.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(shown[1] > 0.0 && shown[1] < 1.0, "{shown:?}");
    }
}
