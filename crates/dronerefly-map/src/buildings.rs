//! Buildings as blocks on the ground: their footprints raised to their heights,
//! in a light color, a touch of the imagery under them in it, lit by a
//! light that turns with the view so that no two walls side by side look alike. Each wall knows how
//! far along it and how high its points are, from which the renderer draws its windows. Their roofs aren't draped with the imagery, which shows
//! tall buildings leaning, their roofs off their footprints.

use crate::geo::{Area, Local};
use crate::math;
use crate::mesh::Mesh;
use crate::trees::Trees;
use crate::triangulate::{signed_area, triangulate};

/// A building given by its host: its outline and heights
#[derive(Debug, Clone, PartialEq)]
pub struct Footprint {
    /// Latitudes and longitudes around it, in either direction, not closed
    pub outline: Vec<(f64, f64)>,
    /// Its courtyards, each as its outline
    pub holes: Vec<Vec<(f64, f64)>>,
    /// Meters above the ground of its top, and of its bottom for a part raised above the ground
    pub height: f32,
    pub min_height: f32,
}

/// A vertex of a building: as a lit model's, with the height of the ground it stands on, from
/// which the buildings rise as they appear
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BuildingVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// sRGB, opaque
    pub color: [u8; 4],
    pub floor: f32,
    /// A wall's: the meters along it, its length, the height of its top above the ground, and a
    /// number of its building's own from 0 to 1. A roof's has no length.
    pub wall: [f32; 4],
}

/// A vertex of the shade buildings cast on the ground around them
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ShadeVertex {
    /// On the ground
    pub position: [f32; 3],
    /// 1 at the foot of the wall, 0 where the shade ends; over 1 under the building
    pub near: f32,
}

/// The buildings of the ground, ready to draw
#[derive(Debug, Clone, Default)]
pub struct Buildings {
    /// Their frame, around the first corner of the first of them: their vertices are meters
    /// from there, small enough to draw a roof anywhere
    pub origin: Local,
    /// Their roofs and walls, opaque
    pub mesh: Mesh<BuildingVertex>,
    /// The shade on the ground around them, where they hide a part of the sky from it: strips
    /// along their walls and fans around their corners, which overlap
    pub shade: Mesh<ShadeVertex>,
    /// The trees of the same land, which rise with them
    pub trees: Trees,
}

/// Meters the walls go into the ground, so that no gap shows under them on a slope
const FOOTING: f32 = 1.0;
/// How far the shade of a building goes on the ground, in shares of its height, and the least
/// and the most of it, in meters
const SHADE_REACH: f32 = 0.4;
const SHADE_FROM: f32 = 1.5;
const SHADE_TO: f32 = 8.0;
/// The meters the shade goes on under the building, so that no light shows at the foot of a wall
const SHADE_UNDER: f32 = 0.4;
/// The longest piece of a strip of shade, in meters, so that it follows the ground
const SHADE_STEP: f32 = 15.0;
/// The most a piece of the fan around a corner turns, in radians
const SHADE_TURN: f32 = 0.5;

/// The cosine of the most a side turns from the one before, 25 degrees, and is still the same wall
const SAME_WALL: f32 = 0.906;
/// The buildings' light color, and the share of it in their color: the rest is the imagery's
/// under them, a dark and busy mean that would make them gray
const LIGHT: [f32; 3] = [0.94, 0.93, 0.9];
const LIFT: f32 = 0.85;

impl Buildings {
    /// The footprints on the land, each standing on its lowest point under it, in the colors
    /// of the land seen from above under them; in `color` where they aren't known
    pub fn new(site: &Site, footprints: &[Footprint], color: [u8; 4]) -> Buildings {
        let mut buildings = Buildings::around(footprints);
        buildings.raise(site, footprints, color);
        buildings
    }

    /// None yet, in the frame of these footprints, to [raise](Buildings::raise) a few at a time
    pub fn around(footprints: &[Footprint]) -> Buildings {
        let first = footprints
            .iter()
            .find_map(|footprint| footprint.outline.first());
        Buildings {
            origin: first.map_or_else(Local::default, |&(lat, lon)| Local::new(lat, lon)),
            ..Buildings::default()
        }
    }

    /// Adds buildings, as [`Buildings::new`] makes them
    pub fn raise(&mut self, site: &Site, footprints: &[Footprint], color: [u8; 4]) {
        for footprint in footprints {
            self.add(site, footprint, color);
        }
    }

    /// Whether nothing stands there
    pub fn is_empty(&self) -> bool {
        self.mesh.indices.is_empty() && self.trees.list.is_empty()
    }

    fn add(&mut self, site: &Site, footprint: &Footprint, color: [u8; 4]) {
        if footprint.height <= footprint.min_height {
            return;
        }
        // Each ring in the set's frame, without its repeated corners: the outline
        // counterclockwise seen from above, the courtyards clockwise, so that the walls face out
        // of the building and the roof up. Each corner also in meters from the building's first,
        // in full precision: far from the set's first, its own coordinates are too coarse to
        // tell which way a wall turns.
        let Some(&(lat0, lon0)) = footprint.outline.first() else {
            return;
        };
        let set = self.origin;
        let origin = set.to_local(lat0, lon0);
        let ring = |outline: &[(f64, f64)], counterclockwise: bool| -> Vec<Corner> {
            let mut ring: Vec<Corner> = outline
                .iter()
                .map(|&(lat, lon)| {
                    let q = set.to_local(lat, lon);
                    Corner {
                        geo: (lat, lon),
                        at: [q[0] as f32, q[1] as f32],
                        near: [(q[0] - origin[0]) as f32, (q[1] - origin[1]) as f32],
                    }
                })
                .collect();
            ring.dedup_by(|a, b| a.near == b.near);
            if ring.len() > 1 && ring.first().map(|c| c.near) == ring.last().map(|c| c.near) {
                ring.pop();
            }
            let near: Vec<[f32; 2]> = ring.iter().map(|c| c.near).collect();
            if (signed_area(&near) > 0.0) != counterclockwise {
                ring.reverse();
            }
            ring
        };
        let outer = ring(&footprint.outline, true);
        if outer.len() < 3 {
            return;
        }
        let mut rings = vec![outer];
        rings.extend(
            footprint
                .holes
                .iter()
                .map(|hole| ring(hole, false))
                .filter(|hole| hole.len() >= 3),
        );
        let outline: Vec<(f64, f64)> = rings[0].iter().map(|c| c.geo).collect();
        let points: Vec<[f32; 2]> = rings.iter().flatten().map(|c| c.at).collect();
        let near: Vec<[f32; 2]> = rings.iter().flatten().map(|c| c.near).collect();
        let mut starts = Vec::new();
        let mut at = 0;
        for ring in &rings {
            starts.push(at);
            at += ring.len();
        }
        let floor = rings
            .iter()
            .flatten()
            .map(|c| (site.height)(c.geo.0, c.geo.1))
            .fold(f32::INFINITY, f32::min);
        let top = floor + footprint.height;
        let bottom = if footprint.min_height > 0.0 {
            floor + footprint.min_height
        } else {
            floor - FOOTING
        };

        let roof = roof_color(site.color, &outline).unwrap_or([
            f32::from(color[0]) / 255.0,
            f32::from(color[1]) / 255.0,
            f32::from(color[2]) / 255.0,
        ]);
        let [r, g, b] = roof.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8);
        let color = [r, g, b, 255];

        let mesh = &mut self.mesh;
        let first = mesh.vertices.len() as u32;
        for p in &points {
            mesh.vertices.push(BuildingVertex {
                position: [p[0], p[1], top],
                normal: [0.0, 0.0, 1.0],
                color,
                floor,
                wall: [0.0; 4],
            });
        }
        for [a, b, c] in triangulate(&near, &starts[1..]) {
            mesh.indices
                .extend([first + a as u32, first + b as u32, first + c as u32]);
        }
        let seed = seed(lat0, lon0);
        for (ring, &start) in rings.iter().zip(&starts) {
            let near: Vec<[f32; 2]> = ring.iter().map(|c| c.near).collect();
            for (k, side) in sides(&near).into_iter().enumerate() {
                let (a, b) = (points[start + k], points[start + (k + 1) % ring.len()]);
                let (from, to) = (near[k], near[(k + 1) % ring.len()]);
                let normal = math::normalize([to[1] - from[1], from[0] - to[0], 0.0]);
                let first = mesh.vertices.len() as u32;
                for z in [bottom, top] {
                    for (p, along) in [(a, side.from), (b, side.to)] {
                        mesh.vertices.push(BuildingVertex {
                            position: [p[0], p[1], z],
                            normal,
                            color,
                            floor,
                            wall: [along, side.length, footprint.height, seed],
                        });
                    }
                }
                mesh.indices
                    .extend([0, 1, 3, 0, 3, 2].map(|corner| first + corner));
            }
        }
        // A part raised above the ground leaves it in the light
        if site.shade && footprint.min_height <= 0.0 {
            for ring in &rings {
                self.shade_ring(site, ring, footprint.height);
            }
        }
    }

    /// The shade on the ground along a ring of a building, out of it: into the courtyard for
    /// one around a courtyard
    fn shade_ring(&mut self, site: &Site, ring: &[Corner], height: f32) {
        let set = self.origin;
        let reach = (height * SHADE_REACH).clamp(SHADE_FROM, SHADE_TO);
        let shade = &mut self.shade;
        // A point on the ground, some meters out of a corner or of a wall
        let mut ground = |from: [f32; 2], way: [f32; 2], out: f32| -> u32 {
            let (east, north) = (from[0] + way[0] * out, from[1] + way[1] * out);
            let (lat, lon) = set.to_geo(f64::from(east), f64::from(north));
            shade.vertices.push(ShadeVertex {
                position: [east, north, (site.height)(lat, lon)],
                near: 1.0 - out / reach,
            });
            shade.vertices.len() as u32 - 1
        };
        let n = ring.len();
        // The way out of the building of each side, from the corners near the building's first,
        // where they are precise
        let outs: Vec<[f32; 2]> = (0..n)
            .map(|k| {
                let (a, b) = (ring[k].near, ring[(k + 1) % n].near);
                let (x, y) = (b[0] - a[0], b[1] - a[1]);
                let length = x.hypot(y).max(1e-6);
                [y / length, -x / length]
            })
            .collect();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        for k in 0..n {
            let (a, b) = (&ring[k], &ring[(k + 1) % n]);
            let out = outs[k];
            let length = (b.near[0] - a.near[0]).hypot(b.near[1] - a.near[1]);
            let steps = (length / SHADE_STEP).ceil().max(1.0) as usize;
            let mut last: Option<[u32; 2]> = None;
            for step in 0..=steps {
                let t = step as f32 / steps as f32;
                let at = [0, 1].map(|i| a.at[i] + (b.at[i] - a.at[i]) * t);
                let pair = [ground(at, out, -SHADE_UNDER), ground(at, out, reach)];
                if let Some([under, far]) = last {
                    triangles.push([under, far, pair[1]]);
                    triangles.push([under, pair[1], pair[0]]);
                }
                last = Some(pair);
            }
            // Around the corner the side starts from, where the walls turn away from each other
            let before = outs[(k + n - 1) % n];
            let turn = (before[0] * out[1] - before[1] * out[0])
                .atan2(before[0] * out[0] + before[1] * out[1]);
            if turn <= 1e-3 {
                continue;
            }
            let steps = (turn / SHADE_TURN).ceil() as usize;
            let middle = ground(a.at, out, 0.0);
            let mut last = ground(a.at, before, reach);
            for step in 1..=steps {
                let (sin, cos) = (turn * step as f32 / steps as f32).sin_cos();
                let way = [
                    before[0] * cos - before[1] * sin,
                    before[0] * sin + before[1] * cos,
                ];
                let next = ground(a.at, way, reach);
                triangles.push([middle, last, next]);
                last = next;
            }
        }
        shade.indices.extend(triangles.into_iter().flatten());
    }
}

/// A side of a building along its wall: the meters from the start of the wall to its two
/// corners, and those of the whole wall
#[derive(Debug, Clone, Copy, PartialEq)]
struct Side {
    from: f32,
    to: f32,
    length: f32,
}

/// The sides of a ring, those that hardly turn from one to the next taken as one wall, so that
/// its windows go on around a curve and over the corners in the middle of a straight wall
fn sides(ring: &[[f32; 2]]) -> Vec<Side> {
    let n = ring.len();
    let ways: Vec<[f32; 2]> = (0..n)
        .map(|k| {
            let (a, b) = (ring[k], ring[(k + 1) % n]);
            [b[0] - a[0], b[1] - a[1]]
        })
        .collect();
    let lengths: Vec<f32> = ways.iter().map(|w| w[0].hypot(w[1])).collect();
    // Whether a wall starts with a side: it turns from the one before
    let starts: Vec<bool> = (0..n)
        .map(|k| {
            let (a, b) = ((k + n - 1) % n, k);
            let along = ways[a][0] * ways[b][0] + ways[a][1] * ways[b][1];
            along < SAME_WALL * lengths[a] * lengths[b]
        })
        .collect();
    let first = starts.iter().position(|&start| start).unwrap_or(0);
    let mut sides = vec![
        Side {
            from: 0.0,
            to: 0.0,
            length: 0.0
        };
        n
    ];
    let mut k = 0;
    while k < n {
        // The sides of the wall that starts there
        let count = 1
            + (k + 1..n)
                .take_while(|&next| !starts[(first + next) % n])
                .count();
        let wall = (k..k + count).map(|k| (first + k) % n);
        let length = wall.clone().map(|side| lengths[side]).sum();
        let mut from = 0.0;
        for side in wall {
            let to = from + lengths[side];
            sides[side] = Side { from, to, length };
            from = to;
        }
        k += count;
    }
    sides
}

/// A number from 0 to 1 of a building's own, the same each time it is built: what tells it from
/// its neighbors
fn seed(lat: f64, lon: f64) -> f32 {
    // About a meter, and mixed so that places side by side get numbers far apart
    let part = |degrees: f64| (degrees * 1e5).round() as i64 as u64;
    let mut mixed = part(lat).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ part(lon);
    mixed = (mixed ^ (mixed >> 32)).wrapping_mul(0xd6e8_feb8_6659_fd93);
    mixed ^= mixed >> 32;
    (mixed % 4096) as f32 / 4096.0
}

/// A corner of a building: where it is, from the origin of its set, and in meters from the
/// building's first
struct Corner {
    geo: (f64, f64),
    at: [f32; 2],
    near: [f32; 2],
}

/// What buildings stand on
pub struct Site<'a> {
    /// The height of the land at a place, above the sea
    pub height: &'a dyn Fn(f64, f64) -> f32,
    /// The color of the land at a place seen from above, where it is known
    pub color: &'a dyn Fn(f64, f64) -> Option<[u8; 3]>,
    /// Whether the buildings shade the ground around them: too small to tell from afar
    pub shade: bool,
}

/// The color of a building: the buildings' light color with a touch of the mean of the land
/// seen from above inside its outline; none where it isn't known
fn roof_color(
    color: &dyn Fn(f64, f64) -> Option<[u8; 3]>,
    outline: &[(f64, f64)],
) -> Option<[f32; 3]> {
    let mut bounds = Area {
        south: f64::INFINITY,
        west: f64::INFINITY,
        north: f64::NEG_INFINITY,
        east: f64::NEG_INFINITY,
    };
    for &(lat, lon) in outline {
        bounds.south = bounds.south.min(lat);
        bounds.north = bounds.north.max(lat);
        bounds.west = bounds.west.min(lon);
        bounds.east = bounds.east.max(lon);
    }
    let mut sum = [0.0f32; 3];
    let mut count = 0;
    const STEPS: usize = 6;
    for i in 0..STEPS {
        for j in 0..STEPS {
            let lat =
                bounds.south + (bounds.north - bounds.south) * (i as f64 + 0.5) / STEPS as f64;
            let lon = bounds.west + (bounds.east - bounds.west) * (j as f64 + 0.5) / STEPS as f64;
            if !contains(outline, lat, lon) {
                continue;
            }
            if let Some([r, g, b]) = color(lat, lon) {
                sum[0] += f32::from(r);
                sum[1] += f32::from(g);
                sum[2] += f32::from(b);
                count += 1;
            }
        }
    }
    if count == 0 {
        return None;
    }
    let mean = sum.map(|v| v / count as f32 / 255.0);
    Some([0, 1, 2].map(|k| mean[k] + (LIGHT[k] - mean[k]) * LIFT))
}

/// Whether a point is inside an outline of latitudes and longitudes
fn contains(outline: &[(f64, f64)], lat: f64, lon: f64) -> bool {
    let mut inside = false;
    for i in 0..outline.len() {
        let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
        if (a.0 > lat) != (b.0 > lat) && lon < (b.1 - a.1) * (lat - a.0) / (b.0 - a.0) + a.1 {
            inside = !inside;
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_building_stands_on_its_lowest_ground_with_its_walls_out() {
        // Land rising to the east
        let height = |_: f64, lon: f64| 1000.0 + (lon - 6.0) as f32 * 1000.0;
        let site = Site {
            height: &height,
            color: &|_, _| None,
            shade: true,
        };
        let square = vec![
            (45.005, 6.002),
            (45.005, 6.0021),
            (45.0051, 6.0021),
            (45.0051, 6.002),
        ];
        let footprint = |outline: Vec<(f64, f64)>, height: f32| Footprint {
            outline,
            holes: Vec::new(),
            height,
            min_height: 0.0,
        };
        let buildings = Buildings::new(&site, &[footprint(square.clone(), 12.0)], [200; 4]);
        let mesh = &buildings.mesh;
        assert_eq!(mesh.vertices.len(), 4 + 4 * 4);
        assert_eq!(mesh.indices.len(), 6 + 4 * 6);
        // Where the land's color isn't known, in the color given, opaque
        assert_eq!(mesh.vertices[0].color, [200, 200, 200, 255]);
        let floor = square
            .iter()
            .map(|&(lat, lon)| height(lat, lon))
            .fold(f32::INFINITY, f32::min);
        assert!((mesh.vertices[0].position[2] - (floor + 12.0)).abs() < 1e-3);
        // Out of the building: from its middle to each wall
        let middle = mesh.vertices[..4].iter().fold([0.0f32; 2], |m, v| {
            [m[0] + v.position[0] / 4.0, m[1] + v.position[1] / 4.0]
        });
        for v in &mesh.vertices[4..] {
            let out = [v.position[0] - middle[0], v.position[1] - middle[1], 0.0];
            assert!(math::dot(out, v.normal) > 0.0);
        }
        // Each wall from its start to its end, as high as the building; the roof none
        assert!(mesh.vertices[..4].iter().all(|v| v.wall == [0.0; 4]));
        for wall in mesh.vertices[4..].chunks(4) {
            let [along, length, height, _] = wall[1].wall;
            assert_eq!(wall[0].wall[0], 0.0);
            assert!(along == length && length > 7.0 && height == 12.0);
        }
        // Too few points, or no height: nothing
        let none = Buildings::new(&site, &[footprint(square[..2].to_vec(), 12.0)], [200; 4]);
        assert!(none.mesh.vertices.is_empty());
    }

    #[test]
    fn a_building_shades_the_ground_around_it() {
        // Land rising to the east
        let height = |_: f64, lon: f64| 1000.0 + (lon - 6.0) as f32 * 1000.0;
        let square = |south: f64, west: f64, side: f64| {
            vec![
                (south, west),
                (south, west + side),
                (south + side, west + side),
                (south + side, west),
            ]
        };
        let footprint = |min_height: f32| Footprint {
            outline: square(45.005, 6.002, 0.0003),
            holes: vec![square(45.0051, 6.0021, 0.0001)],
            height: 10.0,
            min_height,
        };
        let site = |shade: bool| Site {
            height: &height,
            color: &|_, _| None,
            shade,
        };
        let built = |shade: bool, min_height: f32| {
            Buildings::new(&site(shade), &[footprint(min_height)], [200; 4])
        };
        let buildings = built(true, 0.0);
        let shade = &buildings.shade;
        assert!(!shade.indices.is_empty() && shade.indices.len() % 3 == 0);
        let (corner, far) = (
            buildings.origin.to_local(45.005, 6.002),
            buildings.origin.to_local(45.0053, 6.0023),
        );
        for v in &shade.vertices {
            // On the ground, from under the wall to where it ends, 4 meters away
            let [east, north] = [f64::from(v.position[0]), f64::from(v.position[1])];
            let (lat, lon) = buildings.origin.to_geo(east, north);
            assert!((v.position[2] - height(lat, lon)).abs() < 1e-2);
            assert!((0.0..=1.1).contains(&v.near), "{}", v.near);
            assert!(east > corner[0] - 4.01 && east < far[0] + 4.01);
            assert!(north > corner[1] - 4.01 && north < far[1] + 4.01);
        }
        // Each triangle facing up
        for t in shade.indices.chunks(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| shade.vertices[i as usize].position);
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            assert!(area > 0.0, "{area}");
        }
        // None from afar, nor under a part raised above the ground
        assert!(built(false, 0.0).shade.vertices.is_empty());
        assert!(built(true, 3.0).shade.vertices.is_empty());
    }

    #[test]
    fn sides_that_hardly_turn_are_one_wall() {
        // A square with a corner in the middle of its second wall, given from the middle of its
        // first one
        let ring = [
            [5.0, 0.0],
            [10.0, 0.0],
            [10.0, 4.0],
            [10.0, 10.0],
            [0.0, 10.0],
            [0.0, 0.0],
        ];
        let sides: Vec<[f32; 3]> = sides(&ring)
            .iter()
            .map(|side| [side.from, side.to, side.length])
            .collect();
        assert_eq!(
            sides,
            [
                [5.0, 10.0, 10.0],
                [0.0, 4.0, 10.0],
                [4.0, 10.0, 10.0],
                [0.0, 10.0, 10.0],
                [0.0, 10.0, 10.0],
                [0.0, 5.0, 10.0],
            ]
        );
        // A tower as round as its points make it: one wall all around
        let round: Vec<[f32; 2]> = (0..24)
            .map(|k| {
                let (sin, cos) = (k as f32 / 24.0 * std::f32::consts::TAU).sin_cos();
                [10.0 * cos, 10.0 * sin]
            })
            .collect();
        let sides = super::sides(&round);
        assert!(sides.iter().all(|side| side.length == sides[0].length));
        assert!((sides[23].to - sides[0].length).abs() < 1e-3);
    }

    #[test]
    fn a_building_has_its_whole_roof_in_a_frame_of_its_own() {
        // A building of Vanves cut at the edge of its tile: in the coordinates of a frame 1000 km
        // away, there a dozen centimeters coarse, thin triangles of its roof turned over, and
        // the GPU dropped them
        let outline = vec![
            (48.83072716441502, 2.28515625),
            (48.83103043540972, 2.2844213247299194),
            (48.83112578039532, 2.2845661640167236),
            (48.83088691021912, 2.28515625),
        ];
        let height = |_: f64, _: f64| 0.0;
        let site = Site {
            height: &height,
            color: &|_, _| None,
            shade: true,
        };
        let near = Local::new(outline[0].0, outline[0].1);
        let corners: Vec<[f32; 2]> = outline
            .iter()
            .map(|&(lat, lon)| {
                let [east, north] = near.to_local(lat, lon);
                [east as f32, north as f32]
            })
            .collect();
        let whole = f64::from(signed_area(&corners).abs() / 2.0);
        let footprint = Footprint {
            outline,
            holes: Vec::new(),
            height: 10.0,
            min_height: 0.0,
        };
        let first = footprint.outline[0];
        let buildings = Buildings::new(&site, &[footprint], [200; 4]);
        let mesh = &buildings.mesh;
        // Its vertices a few meters from their origin, where a float is fine to the millimeter,
        // and the origin where the building is
        assert!(mesh
            .vertices
            .iter()
            .all(|v| v.position[0].abs() < 100.0 && v.position[1].abs() < 100.0));
        assert_eq!(buildings.origin, Local::new(first.0, first.1));
        // Each triangle of the roof facing up, as drawn
        let roofs: Vec<f64> = mesh
            .indices
            .chunks(3)
            .filter(|t| mesh.vertices[t[0] as usize].normal == [0.0, 0.0, 1.0])
            .map(|t| {
                let p = |i: u32| mesh.vertices[i as usize].position.map(f64::from);
                let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0
            })
            .collect();
        assert!(roofs.iter().all(|&area| area > 0.0), "{roofs:?}");
        let roof: f64 = roofs.iter().sum();
        assert!((roof - whole).abs() < whole * 0.01, "{roof} of {whole}");
    }

    #[test]
    fn a_building_around_a_courtyard_has_walls_inside_and_no_roof_over_it() {
        let height = |_: f64, _: f64| 0.0;
        let site = Site {
            height: &height,
            color: &|_, _| None,
            shade: true,
        };
        let square = |south: f64, west: f64, side: f64| {
            vec![
                (south, west),
                (south, west + side),
                (south + side, west + side),
                (south + side, west),
            ]
        };
        let footprint = Footprint {
            outline: square(45.005, 6.002, 0.0003),
            holes: vec![square(45.0051, 6.0021, 0.0001)],
            height: 12.0,
            min_height: 0.0,
        };
        let buildings = Buildings::new(&site, &[footprint], [200; 4]);
        let mesh = &buildings.mesh;
        // The roof's eight corners, and the walls of both rings
        assert_eq!(mesh.vertices.len(), 8 + 8 * 4);
        use crate::math::Vec3;
        // From the set's origin, as its vertices
        let at = |lat: f64, lon: f64| -> Vec3 { buildings.origin.position(lat, lon, 0.0) };
        let middle = at(45.00515, 6.00215);
        let roofs: Vec<[Vec3; 3]> = mesh
            .indices
            .chunks(3)
            .map(|t| t.iter().map(|&i| mesh.vertices[i as usize]))
            .map(|mut t| [0; 3].map(|_| t.next().unwrap()))
            .filter(|t| t.iter().all(|v| v.normal == [0.0, 0.0, 1.0]))
            .map(|t| t.map(|v| v.position))
            .collect();
        assert_eq!(roofs.len(), 8);
        let over = |p: Vec3| {
            roofs.iter().any(|t| {
                let c = |o: Vec3, a: Vec3| {
                    (a[0] - o[0]) * (p[1] - o[1]) - (a[1] - o[1]) * (p[0] - o[0])
                };
                c(t[0], t[1]) > 0.0 && c(t[1], t[2]) > 0.0 && c(t[2], t[0]) > 0.0
            })
        };
        assert!(!over(middle));
        // Off the lines of its triangles
        assert!(over(at(45.00502, 6.00227)));
        // The courtyard's walls face into it
        for v in &mesh.vertices[8..] {
            let (east, north) = (v.position[0] - middle[0], v.position[1] - middle[1]);
            if east.abs().max(north.abs()) < 5.0 {
                assert!(east * v.normal[0] + north * v.normal[1] < 0.0);
            }
        }
    }

    #[test]
    fn a_building_stands_on_its_land_in_its_colors() {
        // Land 300 meters above the sea, in a dark green
        let site = Site {
            height: &|_, _| 300.0,
            color: &|_, _| Some([0, 80, 0]),
            shade: true,
        };
        let square = vec![
            (45.2, 6.2),
            (45.2, 6.2001),
            (45.2001, 6.2001),
            (45.2001, 6.2),
        ];
        let buildings = Buildings::new(
            &site,
            &[Footprint {
                outline: square,
                holes: Vec::new(),
                height: 60.0,
                min_height: 0.0,
            }],
            [200; 4],
        );
        let mesh = &buildings.mesh;
        // A roof and four walls, however high
        assert_eq!(mesh.vertices.len(), 4 + 4 * 4);
        assert!((mesh.vertices[0].position[2] - 360.0).abs() < 1e-3);
        // Light, with a touch of the green under it
        let [r, g, b, _] = mesh.vertices[0].color;
        assert!(g > r && g > b && r > 180, "{r} {g} {b}");
    }
}
