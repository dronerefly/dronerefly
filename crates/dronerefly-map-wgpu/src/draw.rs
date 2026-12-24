//! A frame of a view: the uniforms of each draw, then the draws.

use std::ops::Range;

use super::gpu::{Buffers, Slot};
use super::map::linear;
use super::view::{BuildingsGpu, View};
use super::{Instance, Renderer, SymbolInstance, Uniforms};
use dronerefly_map::camera::OrbitCamera;
use dronerefly_map::frame::Frame;
use dronerefly_map::geo::{Local, Placement, EARTH_RADIUS};
use dronerefly_map::globe::Globe;
use dronerefly_map::math::{self, Mat4, Vec3};
use dronerefly_map::model::ModelLook;
use dronerefly_map::stars;
use wgpu::util::DeviceExt as _;

/// The air around the globe: the height of its shell, how much it shows (none without a sky),
/// and the height over which its density falls by a third
const AIR: [f32; 4] = [150_000.0, 1.0, 10_000.0, 0.0];
/// How far from straight up the sun must be, as the length of its way's level part, for the
/// buildings' light to come from its side of the sky
const SUN_LEVEL: f32 = 0.05;
/// The meters to the farthest land a view sees from which the air starts to show over it, and
/// from which it shows in full: nearer, it would tint the land by a few hundredths at the
/// most, for a walk through it at each pixel
const AIR_FROM: (f32, f32) = (8_000.0, 24_000.0);

/// The share of the eye's height above the land under it that the nearest plane of the view
/// is at, at the most: the ground at the eye's feet stays in the view wherever it looks, on
/// slopes too
const NEAR_OF_HEIGHT: f32 = 0.5;

/// The trees' crowns over the imagery, in sRGB: as dark as trees seen from the air, a little
/// lighter to tell them from those of the image
const CROWNS: [u8; 4] = [0x6f, 0x8a, 0x58, 0xff];

/// How pale a ghost is, from 0 in its colors to 1 gray
const GHOST_PALE: f32 = 0.6;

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
            let [west, north, east, south] = piece.edges(&frame.local);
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
/// nothing of them is drawn; past the globe in space, and from the land as much as the light
/// of the hour shows them
fn stars_shown(frame: &Frame, globe: &Globe, aspect: f32) -> f32 {
    let wanted = frame.style.sky.is_some_and(|sky| sky.stars > 0.0);
    if !wanted {
        return 0.0;
    }
    stars_past(globe, &frame.camera, aspect).max(frame.style.light.stars.clamp(0.0, 1.0))
}

/// [`stars_shown`] of a camera over a globe: as far as the view is on the globe, where it sees
/// past it into space; none on the land seen flat, or where the globe fills the view
fn stars_past(globe: &Globe, camera: &OrbitCamera, aspect: f32) -> f32 {
    if globe.transition <= 0.0 || !globe.leaves_space(camera, aspect) {
        return 0.0;
    }
    globe.transition.min(1.0)
}

/// A part of a model drawn with its own uniforms
struct PartDraw<'a> {
    mesh: &'a Buffers,
    slot: &'a Slot,
    /// In a color of the uniforms, as a mark
    tinted: bool,
}

/// What draws the models of a frame, in their order
enum ModelDraw<'a> {
    /// The parts of a model, each with its uniforms
    Parts {
        over: bool,
        ghost: bool,
        parts: Range<usize>,
    },
    /// Models of one mesh that follow each other, an instance each: theirs among the frame's
    Instances {
        over: bool,
        mesh: &'a Buffers,
        range: Range<u32>,
    },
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
        // bent in the shaders, the models here
        let globe = Globe {
            local: frame.local,
            transition: frame.globe,
            at: [camera.target[0], camera.target[1]],
        };
        let bent = |origin: &Local| {
            let [x, y] = frame.local.nearest(origin.world());
            [x as f32, y as f32, (1.0 / origin.meters()) as f32, 1.0]
        };
        // Meters per pixel at a distance, so that a model keeps its size on the screen
        let per_pixel = |at: Vec3| {
            let distance = math::length(camera.from_eye(at)).max(0.1);
            2.0 * distance * (dronerefly_map::camera::FOV_Y / 2.0).tan() / size[1] as f32
        };
        let light = &style.light;
        let sun = math::normalize(light.toward);
        let rgb1 = |[r, g, b]: [f32; 3], w: f32| [r, g, b, w];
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
            // A width, and for a line how much longer its dashes are: see below
            viewport: [size[0] as f32, size[1] as f32, width, 1.0],
            // The land fades into the thick air at the horizon, under a sky
            fog_color: match style.sky {
                Some(_) => rgb1(light.air_pale, 1.0),
                None => linear(style.background),
            },
            fog,
            tint: [0.0; 4],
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
            air_color: rgb1(light.air, 1.0),
            tile: [0.0; 4],
            dem: [0.0; 4],
            sun: rgb1(light.sun, light.stars.clamp(0.0, 1.0)),
            ambient: rgb1(light.ambient, 0.0),
            air_pale: rgb1(light.air_pale, 1.0),
            glow: light.glow,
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
            let mut u = uniforms(placed(piece.placement(&frame.local)), linear(land), 0.0);
            if piece.skin.is_some() {
                u.light[3] = 1.0;
            }
            // A map in its own colors, its palette dark at night: its land too where it isn't
            // painted yet
            if frame.map.is_some() {
                u.ambient[3] = 1.0;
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
        // Lines take their opacity from the light's last value, below one
        let faded = |mut u: Uniforms, opacity: f32| {
            if opacity < 1.0 {
                u.light[3] = opacity.max(1e-3);
            }
            u
        };
        // Each line, bent from its frame
        for (layer, line) in frame.lines.iter().zip(&view.lines) {
            let style = &layer.style;
            let (from_eye, origin) = (from_eye(&layer.line.origin), bent(&layer.line.origin));
            // As high over the ground as the style has it
            let risen = style.risen.clamp(0.0, 1.0);
            let line_uniforms = |color: [f32; 4], width: f32| {
                let mut u = uniforms(from_eye, color, width);
                // The dashes are made for a width of 3.5 at one point per pixel, and scale
                // with it
                u.viewport[3] = style.width / 3.5;
                u.origin = origin;
                u.tint = [0.0, 0.0, 0.0, risen];
                u
            };
            // The curtain rises as the buildings do, by the light's last value
            let mut curtain = line_uniforms([0.0, 0.0, 0.0, style.curtain_shown], 0.0);
            curtain.light[3] = risen;
            write(&line.slots.curtain, curtain);
            let shown = style.shown.clamp(0.0, 1.0);
            if let Some(casing) = style.casing {
                write(
                    &line.slots.casing,
                    faded(line_uniforms(linear(casing), style.width + 3.0), shown),
                );
            }
            write(
                &line.slots.line,
                faded(line_uniforms(none, style.width), shown),
            );
            let mut hidden = line_uniforms(none, style.width * 0.7);
            hidden.light = [0.0, 0.0, 0.0, style.hidden * shown.max(1e-3)];
            write(&line.slots.hidden, hidden);
        }
        // The buildings' light comes from the sun's side of the sky; with the sun straight up,
        // it turns with the view: from behind the viewer, on the left
        let (sy, cy) = frame.camera.yaw.sin_cos();
        let (back, left) = ([-sy, -cy], [-cy, sy]);
        let (s35, c35) = 0.6f32.sin_cos();
        let level = sun[0].hypot(sun[1]);
        let key = if level > SUN_LEVEL {
            [sun[0] / level, sun[1] / level]
        } else {
            [back[0] * c35 + left[0] * s35, back[1] * c35 + left[1] * s35]
        };
        let fade = super::trees::fade(frame);
        // How far each set has risen, in the light's last value
        for (gpu, (buildings, risen)) in view.buildings.iter().zip(&frame.buildings) {
            // On a map, in its color
            let walls = frame.map.map_or(none, |palette| linear(palette.walls()));
            let mut lit = uniforms(from_eye(&buildings.origin), walls, 0.0);
            lit.origin = bent(&buildings.origin);
            // Their windows are lit as the stars come out
            lit.light = [
                key[0],
                key[1],
                light.stars.clamp(0.0, 1.0),
                risen.clamp(0.0, 1.0),
            ];
            // A map's in its own colors, as the map
            if frame.map.is_some() {
                lit.ambient[3] = 1.0;
            }
            // For their trees: how they fade, the way to the light, and the crowns' color
            lit.clip = fade;
            // The last value is the buildings': 1 with windows on their walls
            let windows = if frame.style.windows { 1.0 } else { 0.0 };
            lit.skin = [sun[0], sun[1], sun[2], windows];
            lit.tile = linear(frame.map.map_or(CROWNS, |palette| palette.crowns()));
            // Over the imagery, in its colors where they are known
            lit.tile[3] = if frame.map.is_some() { 0.0 } else { 1.0 };
            write(&gpu.slot, lit);
        }
        // The models, each layer in a frame of its own: moved into the camera's, on the globe
        // as far as the view has turned into it, each at its size where it is
        let mut spare = view.parts.iter();
        let mut parts: Vec<PartDraw> = Vec::new();
        let mut instances: Vec<Instance> = Vec::new();
        let mut draws: Vec<ModelDraw> = Vec::new();
        let mut stems: Vec<(&Buffers, &Slot)> = Vec::new();
        for layer in &frame.models {
            let placed = frame.local.place(&layer.origin);
            for model in layer.models.iter() {
                let at = placed.apply(model.position);
                if !globe.faces(camera, math::wide(at)) {
                    continue;
                }
                let position = globe.bend_f32(at);
                let k = model.size.unit(per_pixel(position));
                let whole =
                    Mat4::translation(camera.from_eye(position)).mul(&Mat4::scaling([k, k, k]));
                let (opacity, clear) = match model.look {
                    ModelLook::Solid => (1.0, false),
                    ModelLook::Ghost(opacity) | ModelLook::Faded(opacity) => (opacity, false),
                    ModelLook::Clear(opacity) => (opacity, true),
                };
                // Drawn as a ghost: its depth first, then its color where it is the nearest;
                // pale only if it is one
                let ghost = matches!(model.look, ModelLook::Ghost(_) | ModelLook::Faded(_));
                let pale = if matches!(model.look, ModelLook::Ghost(_)) {
                    GHOST_PALE
                } else {
                    0.0
                };
                let first = parts.len();
                for part in &model.parts {
                    let Some(mesh) = view.mesh(&part.mesh) else {
                        continue;
                    };
                    let placed = whole.mul(&part.placed);
                    if let (true, None) = (clear, part.tint) {
                        // One among many: an instance of its mesh, with those before it of
                        // the same mesh
                        let at = instances.len() as u32;
                        instances.push(Instance {
                            model: placed.to_cols_array(),
                            opacity,
                        });
                        match draws.last_mut() {
                            Some(ModelDraw::Instances {
                                over,
                                mesh: of,
                                range,
                            }) if *over == model.over
                                && std::ptr::eq(*of, mesh)
                                && range.end == at =>
                            {
                                range.end = at + 1;
                            }
                            _ => draws.push(ModelDraw::Instances {
                                over: model.over,
                                mesh,
                                range: at..at + 1,
                            }),
                        }
                        continue;
                    }
                    let Some(slot) = spare.next() else {
                        continue;
                    };
                    let u = match part.tint {
                        // A mark in its color, as faint as the model
                        Some(color) => {
                            let mut color = linear(color);
                            if model.look != ModelLook::Solid {
                                color[3] *= opacity;
                            }
                            uniforms(placed, color, 0.0)
                        }
                        // A ghost takes its opacity from the light's last value, how pale it
                        // is from the color's
                        None => {
                            let mut u = uniforms(placed, none, 0.0);
                            if ghost {
                                u.light[3] = opacity;
                                u.color[3] = pale;
                            }
                            u
                        }
                    };
                    write(slot, u);
                    parts.push(PartDraw {
                        mesh,
                        slot,
                        tinted: part.tint.is_some(),
                    });
                }
                if parts.len() > first {
                    draws.push(ModelDraw::Parts {
                        over: model.over,
                        ghost,
                        parts: first..parts.len(),
                    });
                }
                // The stem down to the land under it, as bent
                let stem = model.stem.and_then(|stem| {
                    let mesh = view.stem(stem.color)?;
                    Some((stem, mesh, spare.next()?))
                });
                if let Some((stem, mesh, slot)) = stem {
                    let ground = globe.bend_f32([at[0], at[1], stem.floor]);
                    let floor = ground[2] + (position[2] - at[2]);
                    let height = position[2] - floor;
                    let w = per_pixel(position) * stem.width;
                    let model =
                        Mat4::translation(camera.from_eye([position[0], position[1], floor]))
                            .mul(&Mat4::scaling([w, w, height]));
                    write(slot, uniforms(model, none, 0.0));
                    stems.push((mesh, slot));
                }
            }
        }

        // The sky: the camera's right and up, to the edges of the view, and the way through its
        // middle, turned with its roll
        if style.sky.is_some() {
            let [forward, right, up] = camera.basis();
            let half = (dronerefly_map::camera::FOV_Y / 2.0).tan();
            // Through the middle of the view: forward, but where the lens is shifted
            let middle = [0, 1, 2].map(|k| {
                forward[k]
                    - right[k] * half * aspect * camera.shift[0]
                    - up[k] * half * camera.shift[1]
            });
            let basis = Mat4([
                [
                    right[0] * half * aspect,
                    right[1] * half * aspect,
                    right[2] * half * aspect,
                    0.0,
                ],
                [up[0] * half, up[1] * half, up[2] * half, 0.0],
                [middle[0], middle[1], middle[2], 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ]);
            // The sky itself in full, wherever it shows
            let mut u = uniforms(basis, none, 0.0);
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
        // The symbols, each layer in a frame of its own: on the globe as the models are, and
        // gone behind it
        let symbols: Vec<SymbolInstance> = frame
            .symbols
            .iter()
            .flat_map(|layer| {
                let placed = frame.local.place(&layer.origin);
                layer.symbols.iter().filter_map(move |symbol| {
                    let at = placed.apply(symbol.position);
                    globe.faces(camera, math::wide(at)).then(|| SymbolInstance {
                        at: camera.from_eye(globe.bend_f32(at)),
                        radius: symbol.icon.radius,
                        color: symbol.icon.color,
                        ring: symbol.icon.ring,
                        ring_width: symbol.icon.ring_width,
                    })
                })
            })
            .collect();
        if !instances.is_empty() || !symbols.is_empty() {
            write(&slots.instances, uniforms(Mat4::IDENTITY, none, 0.0));
        }
        let symbols = (!symbols.is_empty()).then(|| {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("dronerefly-map symbols"),
                contents: bytemuck::cast_slice(&symbols),
                usage: wgpu::BufferUsages::VERTEX,
            });
            (buffer, symbols.len() as u32)
        });
        let instances = (!instances.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("dronerefly-map instances"),
                contents: bytemuck::cast_slice(&instances),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });

        send(device, encoder, &writes.into_inner());
        view.draw_cast(self, encoder, frame);
        let cast = view.cast.as_ref().map_or(&self.uncast, |cast| &cast.group);

        let Some(target) = &view.target else {
            return;
        };
        let [r, g, b, a] = linear(style.background);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("dronerefly-map"),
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
            pass.set_bind_group(3, cast, &[]);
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
        // The shade of the buildings on the land, before anything stands on it. Where strips of
        // it overlap, the darkest: each leaves in the image's alpha the light it lets through,
        // the least of them stays, and the land is then darkened by it once.
        let shaded = |gpu: &BuildingsGpu, risen: f32| risen > 0.0 && gpu.shade.count > 0;
        let mut any = false;
        pass.set_pipeline(&self.shade);
        for (gpu, (_, risen)) in view.buildings.iter().zip(&frame.buildings) {
            if shaded(gpu, *risen) {
                pass.set_bind_group(0, &gpu.slot.group, &[]);
                gpu.shade.draw(&mut pass, u32::MAX);
                any = true;
            }
        }
        if any {
            pass.set_pipeline(&self.shaded);
            pass.set_bind_group(0, &slots.sky.group, &[]);
            pass.draw(0..3, 0..1);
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
                    label: Some("dronerefly-map stars"),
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

        // What shows of each line, as thinned for this view
        let shown: Vec<_> = frame
            .lines
            .iter()
            .zip(&view.lines)
            .filter_map(|(layer, line)| {
                let (level, segments) = line.shown(layer)?;
                Some((&layer.style, &line.slots, level, segments))
            })
            .collect();
        // The first segments of a line with a pair of pipelines: those drawn whole, then
        // those that leave pixels out, each with its own
        let lines = |pass: &mut wgpu::RenderPass<'_>,
                     pipelines: &[wgpu::RenderPipeline; 2],
                     slot: &Slot,
                     level: &super::view::LineLevel,
                     segments: u32| {
            for (pipeline, (buffers, count)) in pipelines.iter().zip(level.lines(segments)) {
                if count > 0 {
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &slot.group, &[]);
                    buffers.draw(pass, count.saturating_mul(6));
                }
            }
        };
        for &(style, slots, level, segments) in &shown {
            if style.casing.is_some() {
                lines(&mut pass, &self.casing, &slots.casing, level, segments);
            }
            lines(&mut pass, &self.line, &slots.line, level, segments);
        }

        // The models among the land and what stands on it, then the stems of all of them
        let models = |pass: &mut wgpu::RenderPass<'_>, over: bool| {
            for draw in &draws {
                match draw {
                    ModelDraw::Instances {
                        over: among,
                        mesh,
                        range,
                    } if *among == over => {
                        let Some(instances) = &instances else {
                            continue;
                        };
                        pass.set_pipeline(&self.instanced);
                        pass.set_bind_group(0, &slots.instances.group, &[]);
                        pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                        pass.set_vertex_buffer(1, instances.slice(..));
                        pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..mesh.count, 0, range.clone());
                    }
                    ModelDraw::Parts {
                        over: among,
                        ghost,
                        parts: range,
                    } if *among == over => {
                        let parts = &parts[range.clone()];
                        // A ghost's depth first, then its color where it is the nearest
                        let pipelines: &[&wgpu::RenderPipeline] = if *ghost {
                            &[&self.ghost_depth, &self.ghost]
                        } else {
                            &[&self.solid]
                        };
                        for pipeline in pipelines {
                            pass.set_pipeline(pipeline);
                            for part in parts.iter().filter(|part| !part.tinted) {
                                pass.set_bind_group(0, &part.slot.group, &[]);
                                part.mesh.draw(pass, u32::MAX);
                            }
                        }
                        // The marks after them, so that the model hides them where it is
                        // nearer
                        pass.set_pipeline(&self.tinted);
                        for part in parts.iter().filter(|part| part.tinted) {
                            pass.set_bind_group(0, &part.slot.group, &[]);
                            part.mesh.draw(pass, u32::MAX);
                        }
                    }
                    _ => {}
                }
            }
        };
        models(&mut pass, false);
        pass.set_pipeline(&self.solid);
        for (mesh, slot) in &stems {
            pass.set_bind_group(0, &slot.group, &[]);
            mesh.draw(&mut pass, u32::MAX);
        }

        pass.set_pipeline(&self.buildings);
        pass.set_bind_group(3, cast, &[]);
        for (gpu, (_, risen)) in view.buildings.iter().zip(&frame.buildings) {
            if *risen > 0.0 {
                pass.set_bind_group(0, &gpu.slot.group, &[]);
                gpu.mesh.draw(&mut pass, u32::MAX);
            }
        }
        if fade[3] > 0.0 {
            let sight = super::trees::Sight {
                view_proj: &view_proj,
                globe: frame.globe > 0.0,
                target: middle,
                fade,
            };
            pass.set_pipeline(&self.trees);
            for (gpu, (buildings, risen)) in view.buildings.iter().zip(&frame.buildings) {
                if *risen > 0.0 && gpu.trees.is_some() {
                    pass.set_bind_group(0, &gpu.slot.group, &[]);
                    let placed = from_eye(&buildings.origin);
                    self.draw_trees(&mut pass, gpu, &placed, &sight);
                }
            }
        }
        // The lines where the buildings or the terrain hide them
        for &(style, slots, level, segments) in &shown {
            if style.hidden > 0.0 {
                lines(&mut pass, &self.hidden, &slots.hidden, level, segments);
            }
        }

        // Over everything opaque
        for &(style, slots, level, segments) in &shown {
            if style.curtain > 0.0 && style.curtain_shown > 0.0 {
                pass.set_pipeline(&self.curtain);
                pass.set_bind_group(0, &slots.curtain.group, &[]);
                level.curtain.draw(&mut pass, segments.saturating_mul(6));
            }
        }
        drop(pass);

        // The models over the whole scene last: on a depth of their own, so that neither a
        // line nor the terrain hides them
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("dronerefly-map over"),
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
        models(&mut pass, true);
        // The symbols over them all
        if let Some((symbols, count)) = &symbols {
            pass.set_pipeline(&self.symbols);
            pass.set_bind_group(0, &slots.instances.group, &[]);
            pass.set_vertex_buffer(0, symbols.slice(..));
            pass.draw(0..4, 0..*count);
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
        label: Some("dronerefly-map uniforms upload"),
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
    use dronerefly_map::camera::TOP;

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
            roll: 0.0,
            shift: [0.0; 2],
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
