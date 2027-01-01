//! What a view draws, on the GPU: kept between frames, and made again only for what changed.

use std::sync::Arc;

use super::gpu::{upload_image, Buffers, Slot, Target};
use super::Renderer;
use dronerefly_map::buildings::Buildings;
use dronerefly_map::camera::FOV_Y;
use dronerefly_map::frame::{Frame, LineLayer, LineShown};
use dronerefly_map::geo::EARTH_RADIUS;
use dronerefly_map::globe::Globe;
use dronerefly_map::land;
use dronerefly_map::line::{Line, LineVertex};
use dronerefly_map::math;
use dronerefly_map::mesh;
use dronerefly_map::model::{self, ModelLook};
use dronerefly_map::terrain::Dem;
use dronerefly_map::tiles::{Draped, ImageTile};
use dronerefly_map::{Mesh, SolidVertex};

/// Pixels a tile's surface may be off where it is nearest the eye, drawn with fewer cells
const LAND_OFF: f32 = 1.0;
/// The widest a cell of a tile is drawn on the globe, in meters: the land past the horizon is
/// left out by whole cells, and wider ones would notch the globe's edge
const WIDEST_CELL: f64 = 150_000.0;
/// The points of the grids measured in a frame, at the most, to tell how few cells their tiles
/// can be drawn with: the tiles left are drawn with all their cells until a next frame
const MEASURED: usize = 120_000;
/// The elevation tiles and the textures kept on the GPU past those the frame draws, those
/// drawn last: a view that turns or pans back and forth sends each once, not each time it
/// comes back into the view
const SPARE: (usize, usize) = (16, 32);
/// Meters apart the points of a line kept from the first distance it is thinned from, and
/// how many times more from each next
const THINNED: (f32, f32) = (0.25, 2.0);
/// Pixels apart the points kept are, at the most, where the line is nearest the eye: under
/// half its width, so that its turns stay round
const THINNED_PIXELS: f32 = 3.0;
/// The most levels a line is thinned to: the last has its points a thousand kilometers apart
const THINNEST: usize = 23;

/// The heights of an elevation tile on the GPU
pub(super) struct DemGpu {
    pub(super) of: Arc<Dem>,
    pub(super) heights: wgpu::BindGroup,
    /// The host's frame that last drew it
    used: u64,
}

/// The grid all the tiles of land share, by its cells on a side and its caps over the north and
/// south poles
pub(super) type GridKey = (usize, bool, bool);

/// The texture of a tile on the GPU: imagery, or a part of the map painted into its image
pub(super) struct SkinGpu {
    pub(super) of: Draped,
    pub(super) image: wgpu::BindGroup,
    /// The host's frame that last drew it
    used: u64,
}

/// A set of buildings on the GPU, with its own uniforms: how far it has risen
pub(super) struct BuildingsGpu {
    pub(super) of: Arc<Buildings>,
    pub(super) mesh: Buffers,
    /// Their shade on the ground
    pub(super) shade: Buffers,
    /// Their trees, an instance each; none without any
    pub(super) trees: Option<wgpu::Buffer>,
    pub(super) slot: Slot,
}

/// A line on the GPU: as it is, and thinned for the views from far, each made when first drawn
pub(super) struct LineGpu {
    pub(super) of: Arc<Line>,
    /// The curtain's opacity at the top
    curtain: f32,
    /// The line itself first, then with its points farther and farther apart
    levels: Vec<Option<LineLevel>>,
    /// The one this frame draws
    drawn: usize,
}

/// A line as drawn from a distance: its points, all of them or those kept, and their buffers
pub(super) struct LineLevel {
    pub(super) of: Arc<Line>,
    /// Its segments drawn whole, and those that leave pixels out, dashed across a break or
    /// wholly clear: each kind in its own draw
    solid: Buffers,
    open: Buffers,
    /// The segments that leave pixels out, by their place among all of them
    opens: Vec<u32>,
    pub(super) curtain: Buffers,
}

impl LineLevel {
    fn new(device: &wgpu::Device, line: Arc<Line>, curtain: f32) -> Self {
        let segments = line.points.len().saturating_sub(1);
        let vertices = line.line_vertices();
        // A clear segment must leave the depth alone, as a dash's gap
        let open = |quad: &[LineVertex]| {
            quad[0].dashed > 0.5 || quad.iter().all(|vertex| vertex.color[3] == 0)
        };
        let opens: Vec<u32> = (0..segments as u32)
            .filter(|&segment| open(&vertices[segment as usize * 4..][..4]))
            .collect();
        let (opened, solid): (Vec<_>, Vec<_>) = vertices.chunks(4).partition(|quad| open(quad));
        LineLevel {
            solid: Buffers::new(device, &solid.concat(), &mesh::quad_indices(solid.len())),
            open: Buffers::new(device, &opened.concat(), &mesh::quad_indices(opened.len())),
            opens,
            curtain: Buffers::new(
                device,
                &line.curtain_vertices(curtain),
                &mesh::ring_indices(segments),
            ),
            of: line,
        }
    }

    /// The first `segments` of its line: the buffers of those drawn whole and of those that
    /// leave pixels out, each with how many of its own to draw
    pub(super) fn lines(&self, segments: u32) -> [(&Buffers, u32); 2] {
        let (solid, open) = split(&self.opens, self.of.points.len(), segments);
        [(&self.solid, solid), (&self.open, open)]
    }
}

/// Among the first `segments` of a line of that many points, how many are not in `opens`, the
/// places of some of them in order, and how many are
fn split(opens: &[u32], points: usize, segments: u32) -> (u32, u32) {
    let all = segments.min(points.saturating_sub(1) as u32);
    let open = opens.partition_point(|&at| at < all) as u32;
    (all - open, open)
}

impl LineGpu {
    pub(super) fn new(line: Arc<Line>, curtain: f32) -> Self {
        LineGpu {
            of: line,
            curtain,
            levels: Vec::new(),
            drawn: 0,
        }
    }

    /// Readies the line as the frame sees it: thinned so that its points are a few pixels
    /// apart at the most where it is nearest the eye, no more of them than show
    pub(super) fn ready(&mut self, device: &wgpu::Device, frame: &Frame, size: [u32; 2]) {
        let level = thinned_level(frame, &self.of, size);
        if self.levels.len() <= level {
            self.levels.resize_with(level + 1, || None);
        }
        if self.levels[level].is_none() {
            let line = match level {
                0 => self.of.clone(),
                _ => Arc::new(self.of.thinned(apart(level))),
            };
            self.levels[level] = Some(LineLevel::new(device, line, self.curtain));
        }
        self.drawn = level;
    }

    /// The line as this frame draws it, once readied
    pub(super) fn shown(&self) -> Option<&LineLevel> {
        self.levels.get(self.drawn)?.as_ref()
    }
}

/// Meters apart the points kept at a level of thinning, from the first
fn apart(level: usize) -> f32 {
    THINNED.0 * THINNED.1.powi(level as i32 - 1)
}

/// How much a frame thins a line: 0 as it is, then each level with its points
/// [`THINNED`] times farther apart, the last whose points are still within
/// [`THINNED_PIXELS`] where the line is nearest the eye
fn thinned_level(frame: &Frame, line: &Line, size: [u32; 2]) -> usize {
    let placed = frame.local.place(&line.origin);
    let eye = frame.camera.eye();
    let nearest = line
        .points
        .iter()
        .map(|point| math::length(math::between(eye, placed.wide(point.position))))
        .fold(f32::INFINITY, f32::min);
    if !nearest.is_finite() {
        return 0;
    }
    // Meters of the line's frame a pixel covers there
    let per_pixel = 2.0 * nearest * (FOV_Y / 2.0).tan() / size[1].max(1) as f32;
    let most = per_pixel * THINNED_PIXELS / placed.scale as f32;
    if most < THINNED.0 {
        return 0;
    }
    (1 + (most / THINNED.0).log(THINNED.1).floor() as usize).min(THINNEST)
}

/// The trail of a line, rebuilt as it moves along the line: where it ends and its span
pub(super) struct TrailGpu {
    key: (u64, u64),
    pub(super) gpu: LineGpu,
}

/// A line of the frame on the GPU, with its own uniforms, and its trail while that is what
/// shows of it
pub(super) struct LineDrawn {
    gpu: LineGpu,
    trail: Option<TrailGpu>,
    pub(super) slots: LineSlots,
}

/// One uniform slot per draw of a line
pub(super) struct LineSlots {
    pub(super) casing: Slot,
    pub(super) line: Slot,
    /// Where something hides it
    pub(super) hidden: Slot,
    pub(super) curtain: Slot,
}

impl LineDrawn {
    /// Whether it is the line of a layer, with its curtain
    fn is_of(&self, layer: &LineLayer) -> bool {
        Arc::ptr_eq(&self.gpu.of, &layer.line) && self.gpu.curtain == layer.style.curtain
    }

    /// Readies what the layer shows of the line: the trail alone when it is the one drawn,
    /// the line's levels being made as they are first drawn
    fn ready(&mut self, device: &wgpu::Device, frame: &Frame, layer: &LineLayer, size: [u32; 2]) {
        match layer.shown {
            LineShown::All | LineShown::Until(_) => self.gpu.ready(device, frame, size),
            LineShown::Trail { until, span } => {
                let key = (until.to_bits(), span.to_bits());
                let trail = match self.trail.take() {
                    Some(trail) if trail.key == key => trail,
                    _ => TrailGpu {
                        key,
                        gpu: LineGpu::new(
                            Arc::new(self.gpu.of.trail(until, span)),
                            self.gpu.curtain,
                        ),
                    },
                };
                self.trail.insert(trail).gpu.ready(device, frame, size);
            }
            LineShown::Hidden => {}
        }
    }

    /// What the layer shows of the line, as thinned for this view, and how many of its first
    /// segments: up to a value along it, to its last point kept before it
    pub(super) fn shown(&self, layer: &LineLayer) -> Option<(&LineLevel, u32)> {
        match layer.shown {
            LineShown::All => Some((self.gpu.shown()?, u32::MAX)),
            LineShown::Until(t) => {
                let level = self.gpu.shown()?;
                Some((level, level.of.segments_until(Some(t)) as u32))
            }
            LineShown::Trail { .. } => Some((self.trail.as_ref()?.gpu.shown()?, u32::MAX)),
            LineShown::Hidden => None,
        }
    }
}

/// A mesh of the frame's models on the GPU
pub(super) struct MeshGpu {
    pub(super) of: Arc<Mesh<SolidVertex>>,
    pub(super) buffers: Buffers,
}

/// What a view draws, kept between frames
pub(super) struct View {
    pub(super) last_frame: u64,
    /// The grids of the land, made once each
    pub(super) grids: Vec<(GridKey, Buffers)>,
    /// The heights and textures of the frame's land, and a few of the frames before, in no
    /// order
    pub(super) dems: Vec<DemGpu>,
    pub(super) skins: Vec<SkinGpu>,
    /// The uniforms of each part of the land, as many as the most it had
    pub(super) pieces: Vec<Slot>,
    /// The cells on a side each part of the frame's land is drawn with: its terrain's, or
    /// fewer where no more show
    pub(super) cells: Vec<usize>,
    pub(super) buildings: Vec<BuildingsGpu>,
    /// The shadows they cast; none without any
    pub(super) cast: Option<super::cast::CastGpu>,
    /// The frame's lines, in its order
    pub(super) lines: Vec<LineDrawn>,
    /// The meshes of the frame's models, each sent once and kept while the frames have it
    pub(super) meshes: Vec<MeshGpu>,
    /// The stems of the frame's models, one mesh for each of their colors
    pub(super) stems: Vec<([u8; 4], Buffers)>,
    /// The uniforms of the parts and stems of the models drawn one by one, as many as the
    /// most a frame had
    pub(super) parts: Vec<Slot>,
    pub(super) target: Option<Target>,
    pub(super) slots: Slots,
    /// The frame its image shows
    pub(super) drawn: Option<Frame>,
    /// The names of the map over its image
    pub(super) names: super::names::NamesGpu,
}

/// One uniform slot per draw
pub(super) struct Slots {
    pub(super) sky: Slot,
    pub(super) stars: Slot,
    /// The models drawn as instances and the symbols: the projection only, each has its own
    /// place
    pub(super) instances: Slot,
}

impl Renderer {
    pub(super) fn upload_image_tile(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tile: &ImageTile,
    ) -> wgpu::TextureView {
        let levels: Vec<(u32, u32, &[u8])> =
            std::iter::once((tile.size, tile.size, tile.rgba.as_slice()))
                .chain(tile.mips.iter().map(|(w, h, d)| (*w, *h, d.as_slice())))
                .collect();
        upload_image(device, queue, &levels)
    }

    pub(super) fn slots(&self, device: &wgpu::Device) -> Slots {
        let slot = || self.slot(device);
        Slots {
            sky: slot(),
            stars: slot(),
            instances: slot(),
        }
    }

    fn line_slots(&self, device: &wgpu::Device) -> LineSlots {
        let slot = || self.slot(device);
        LineSlots {
            casing: slot(),
            line: slot(),
            hidden: slot(),
            curtain: slot(),
        }
    }
}

impl View {
    /// A mesh of the frame's models on the GPU
    pub(super) fn mesh(&self, mesh: &Arc<Mesh<SolidVertex>>) -> Option<&Buffers> {
        let gpu = self.meshes.iter().find(|gpu| Arc::ptr_eq(&gpu.of, mesh))?;
        Some(&gpu.buffers)
    }

    /// The mesh of the stems of a color
    pub(super) fn stem(&self, color: [u8; 4]) -> Option<&Buffers> {
        let (_, mesh) = self.stems.iter().find(|(of, _)| *of == color)?;
        Some(mesh)
    }

    pub(super) fn new(renderer: &Renderer, device: &wgpu::Device) -> View {
        View {
            last_frame: 0,
            grids: Vec::new(),
            dems: Vec::new(),
            skins: Vec::new(),
            pieces: Vec::new(),
            cells: Vec::new(),
            buildings: Vec::new(),
            cast: None,
            lines: Vec::new(),
            meshes: Vec::new(),
            stems: Vec::new(),
            parts: Vec::new(),
            target: None,
            slots: renderer.slots(device),
            drawn: None,
            names: Default::default(),
        }
    }

    /// Puts on the GPU what the frame draws and the view doesn't have yet, and drops what the
    /// frame draws no more
    pub(super) fn sync(
        &mut self,
        renderer: &Renderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame,
        size: [u32; 2],
    ) {
        // Each grid made once; each elevation, texture and set of buildings sent once, kept
        // while the frames have it
        self.cells = drawn_cells(frame, size);
        for (piece, &cells) in frame.land.iter().zip(&self.cells) {
            let (north, south) = piece.terrain.caps();
            let key = (cells, north, south);
            if !self.grids.iter().any(|(k, _)| *k == key) {
                let grid = Buffers::of(device, &land::grid(key.0, key.1, key.2));
                self.grids.push((key, grid));
            }
        }
        let now = self.last_frame;
        for dem in frame
            .land
            .iter()
            .filter_map(|piece| piece.terrain.dem.as_ref())
        {
            match self.dems.iter_mut().find(|d| Arc::ptr_eq(&d.of, dem)) {
                Some(gpu) => gpu.used = now,
                None => self.dems.push(DemGpu {
                    of: dem.clone(),
                    heights: renderer.heights(device, queue, dem),
                    used: now,
                }),
            }
        }
        forget(&mut self.dems, SPARE.0, now, |dem| dem.used);
        for skin in frame.land.iter().filter_map(|piece| piece.skin.as_ref()) {
            if let Some(gpu) = self.skins.iter_mut().find(|s| s.of.same(skin)) {
                gpu.used = now;
                continue;
            }
            let image = match skin {
                Draped::Image(image) if image.size > renderer.max_size => continue,
                Draped::Image(image) => renderer.upload_image_tile(device, queue, image),
                Draped::Map(map) => renderer.map.paint(
                    device,
                    encoder,
                    &renderer.image_layout,
                    &renderer.sampler,
                    map,
                ),
            };
            self.skins.push(SkinGpu {
                of: skin.clone(),
                image: renderer.image_group(device, &image),
                used: now,
            });
        }
        forget(&mut self.skins, SPARE.1, now, |skin| skin.used);
        while self.pieces.len() < frame.land.len() {
            self.pieces.push(renderer.slot(device));
        }
        let mut old = std::mem::take(&mut self.buildings);
        self.buildings = frame
            .buildings
            .iter()
            .map(
                |(buildings, _)| match old.iter().position(|b| Arc::ptr_eq(&b.of, buildings)) {
                    Some(i) => old.swap_remove(i),
                    None => BuildingsGpu {
                        of: buildings.clone(),
                        mesh: Buffers::of(device, &buildings.mesh),
                        shade: Buffers::of(device, &buildings.shade),
                        trees: super::trees::instances(device, &buildings.trees),
                        slot: renderer.slot(device),
                    },
                },
            )
            .collect();
        if !self.target.as_ref().is_some_and(|t| t.size == size) {
            self.target = Some(renderer.target(device, size));
        }
        // Each line kept while the frames have it, with its uniforms; a new one takes those
        // of a line no longer drawn
        let mut old: Vec<Option<LineDrawn>> = std::mem::take(&mut self.lines)
            .into_iter()
            .map(Some)
            .collect();
        let kept: Vec<Option<LineDrawn>> = frame
            .lines
            .iter()
            .map(|layer| {
                old.iter_mut()
                    .find(|line| line.as_ref().is_some_and(|line| line.is_of(layer)))
                    .and_then(Option::take)
            })
            .collect();
        let mut spare = old.into_iter().flatten().map(|line| line.slots);
        self.lines = frame
            .lines
            .iter()
            .zip(kept)
            .map(|(layer, kept)| {
                let mut line = kept.unwrap_or_else(|| LineDrawn {
                    gpu: LineGpu::new(layer.line.clone(), layer.style.curtain),
                    trail: None,
                    slots: spare.next().unwrap_or_else(|| renderer.line_slots(device)),
                });
                line.ready(device, frame, layer, size);
                line
            })
            .collect();
        self.sync_models(renderer, device, frame);
    }

    /// The meshes of the frame's models and of their stems, each sent once and dropped when
    /// no model has it any more, and the uniforms of those drawn one by one
    fn sync_models(&mut self, renderer: &Renderer, device: &wgpu::Device, frame: &Frame) {
        let models = || frame.models.iter().flat_map(|layer| layer.models.iter());
        // Many models share a mesh: those of a kind follow each other
        let mut meshes: Vec<&Arc<Mesh<SolidVertex>>> = Vec::new();
        let mut colors: Vec<[u8; 4]> = Vec::new();
        let mut slots = 0;
        for model in models() {
            for part in &model.parts {
                if !meshes
                    .last()
                    .is_some_and(|last| Arc::ptr_eq(last, &part.mesh))
                    && !meshes.iter().any(|mesh| Arc::ptr_eq(mesh, &part.mesh))
                {
                    meshes.push(&part.mesh);
                }
                // One among many is an instance of its mesh, with no uniforms of its own
                let instance = matches!(model.look, ModelLook::Clear(_)) && part.tint.is_none();
                slots += usize::from(!instance);
            }
            if let Some(stem) = model.stem {
                if !colors.contains(&stem.color) {
                    colors.push(stem.color);
                }
                slots += 1;
            }
        }
        self.meshes
            .retain(|gpu| meshes.iter().any(|mesh| Arc::ptr_eq(mesh, &gpu.of)));
        for mesh in meshes {
            if !self.meshes.iter().any(|gpu| Arc::ptr_eq(&gpu.of, mesh)) {
                self.meshes.push(MeshGpu {
                    of: mesh.clone(),
                    buffers: Buffers::of(device, mesh),
                });
            }
        }
        self.stems.retain(|(color, _)| colors.contains(color));
        for color in colors {
            if !self.stems.iter().any(|(of, _)| *of == color) {
                let mesh = Buffers::of(device, &model::stem_mesh(color));
                self.stems.push((color, mesh));
            }
        }
        while self.parts.len() < slots {
            self.parts.push(renderer.slot(device));
        }
    }
}

/// The cells on a side each part of a frame's land is drawn with: all of its terrain's, or
/// half of them as many times as leaves its surface within [`LAND_OFF`] pixels of where they
/// have it. Flat land, and relief seen from far, look the same on a few cells: most of the
/// triangles of the tiles would else be smaller than a pixel.
fn drawn_cells(frame: &Frame, size: [u32; 2]) -> Vec<usize> {
    let camera = &frame.camera;
    let eye = camera.eye();
    let globe = Globe {
        local: frame.local,
        transition: frame.globe,
        at: [camera.target[0], camera.target[1]],
    };
    let round = f64::from(frame.globe.clamp(0.0, 1.0));
    // Meters a pixel covers a meter from the eye
    let per_meter = 2.0 * (FOV_Y / 2.0).tan() / size[1].max(1) as f32;
    let mut left = MEASURED;
    frame
        .land
        .iter()
        .map(|piece| {
            let terrain = &piece.terrain;
            let full = terrain.cells;
            // A part of a tile's terrain is drawn as the tile: its cells are its own
            if terrain.id != piece.clip {
                return full;
            }
            let points = (full + 1) * (full + 1);
            let errors = match terrain.coarse_errors_known() {
                Some(errors) => errors,
                None if left >= points => {
                    left -= points;
                    terrain.coarse_errors()
                }
                None => return full,
            };
            // From the eye to the nearest point of the tile's box, as the land is drawn
            let [west, north, east, south] = piece.edges(&frame.local);
            let (low, high) = (f64::from(terrain.heights.0), f64::from(terrain.heights.1));
            let nearest = [
                eye[0].clamp(west, east),
                eye[1].clamp(south, north),
                eye[2].clamp(low, high),
            ];
            let corners = [(west, south), (east, south), (west, north), (east, north)]
                .into_iter()
                .flat_map(|(x, y)| [[x, y, low], [x, y, high]]);
            let distance = std::iter::once(nearest)
                .chain(corners.filter(|_| round > 0.0))
                .map(|point| math::length(math::between(eye, globe.bend(point))))
                .fold(f32::INFINITY, f32::min);
            let allowed = f64::from(distance * per_meter * LAND_OFF);
            // On the globe, its cells are flat under the sphere, and its texture goes straight
            // where the latitudes don't, the more toward the poles
            let width = terrain.width();
            let cos =
                (terrain.origin.meters() / (std::f64::consts::TAU * EARTH_RADIUS)).clamp(1e-3, 1.0);
            let toward_pole = 1.0 + (1.0 - cos * cos).sqrt() / cos;
            let mut cells = full;
            for (level, &off) in errors.iter().enumerate() {
                let fewer = full >> (level + 1);
                let cell = width / fewer as f64;
                let under = round * cell * cell / (8.0 * EARTH_RADIUS) * toward_pole;
                if f64::from(off) + under > allowed || (round > 0.0 && cell > WIDEST_CELL) {
                    break;
                }
                cells = fewer;
            }
            cells
        })
        .collect()
}

/// Drops what the frame `now` doesn't draw, but the `spare` drawn last
fn forget<T>(kept: &mut Vec<T>, spare: usize, now: u64, used: impl Fn(&T) -> u64) {
    let mut past: Vec<u64> = kept.iter().map(&used).filter(|&at| at != now).collect();
    if past.len() <= spare {
        return;
    }
    past.sort_unstable_by_key(|&at| std::cmp::Reverse(at));
    // Among those drawn as long ago as the last spared, the first as they come
    let oldest = spare.checked_sub(1).map_or(u64::MAX, |last| past[last]);
    let mut left = spare;
    kept.retain(|item| {
        let at = used(item);
        if at == now {
            return true;
        }
        let spared = at >= oldest && left > 0;
        if spared {
            left -= 1;
        }
        spared
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use dronerefly_map::camera::OrbitCamera;
    use dronerefly_map::frame::{LandPiece, Style};
    use dronerefly_map::geo::TileId;
    use dronerefly_map::land::TileTerrain;
    use dronerefly_map::tiles::MapTile;
    use dronerefly_map::vector::style::Palette;
    use std::future::Future;

    #[test]
    fn the_first_segments_of_a_line_are_split_between_its_two_draws() {
        // 8 points: 7 segments, the third and the sixth leaving pixels out
        let opens = [2, 5];
        assert_eq!(split(&opens, 8, u32::MAX), (5, 2));
        assert_eq!(split(&opens, 8, 3), (2, 1));
        assert_eq!(split(&opens, 8, 2), (2, 0));
        assert_eq!(split(&opens, 8, 0), (0, 0));
        assert_eq!(split(&[], 1, u32::MAX), (0, 0));
    }

    #[test]
    fn a_host_with_one_view_keeps_no_more_than_the_last_tiles_drawn() {
        let mut instance = wgpu::InstanceDescriptor::new_without_display_handle();
        instance.backends = wgpu::Backends::NOOP;
        instance.backend_options.noop.enable = true;
        let instance = wgpu::Instance::new(instance);
        let adapter = ready(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) = ready(adapter.request_device(&Default::default())).unwrap();
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut renderer = Renderer::new(&device, &queue, format);
        let target = device
            .create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 64,
                    height: 64,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        // A tile after another
        for x in 0..2 * SPARE.1 as u32 {
            let id = TileId { z: 10, x, y: 400 };
            let dem = Dem::from_heights(id, 2, vec![0.0; 4]).unwrap();
            let terrain = Arc::new(TileTerrain::new(id, Some(Arc::new(dem)), 32));
            let part = MapTile {
                id,
                source: id,
                drawing: Default::default(),
                palette: Palette::Dark,
                scale: 1.0,
            };
            let frame = Frame {
                local: terrain.origin,
                map: Some(Palette::Dark),
                land: vec![LandPiece {
                    terrain,
                    skin: Some(Draped::Map(Arc::new(part))),
                    clip: id,
                    copy: None,
                }],
                buildings: Vec::new(),
                lines: Vec::new(),
                models: Vec::new(),
                symbols: Vec::new(),
                camera: OrbitCamera::top([0.0; 3], 1000.0),
                size: [64, 64],
                globe: 0.0,
                fog: None,
                style: Style {
                    background: [0, 0, 0, 255],
                    sky: None,
                    ground: [10, 10, 10, 255],
                    light: Default::default(),
                    windows: false,
                    shadows: false,
                    trees: false,
                },
            };
            let mut encoder = device.create_command_encoder(&Default::default());
            renderer.show(&device, &queue, &mut encoder, &target, &frame, None);
            queue.submit([encoder.finish()]);
        }
        let view = renderer.views.values().next().unwrap();
        assert_eq!(view.dems.len(), 1 + SPARE.0);
        assert_eq!(view.skins.len(), 1 + SPARE.1);
    }

    /// What a future that never waits gives
    fn ready<T>(future: impl Future<Output = T>) -> T {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match std::pin::pin!(future).poll(&mut cx) {
            std::task::Poll::Ready(value) => value,
            std::task::Poll::Pending => panic!("it waits"),
        }
    }

    #[test]
    fn what_a_frame_no_longer_draws_is_kept_while_it_is_the_last_drawn() {
        // Each with the frame that last drew it
        let all = vec![('a', 10), ('b', 9), ('c', 3), ('d', 7), ('e', 10), ('f', 7)];
        let after = |spare: usize| {
            let mut kept = all.clone();
            forget(&mut kept, spare, 10, |&(_, used)| used);
            kept.into_iter().map(|(name, _)| name).collect::<String>()
        };
        assert_eq!(after(4), "abcdef");
        assert_eq!(after(3), "abdef");
        // Of two drawn last in the same frame, one
        assert_eq!(after(2), "abde");
        assert_eq!(after(1), "abe");
        assert_eq!(after(0), "ae");
    }

    #[test]
    fn a_line_is_thinned_twice_as_much_at_each_level() {
        assert_eq!(apart(1), THINNED.0);
        assert_eq!(apart(3), THINNED.0 * 4.0);
    }
}
