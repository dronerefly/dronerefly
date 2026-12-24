//! A line over the map: at its heights, widened on the screen, with a curtain from it down to
//! the ground. Its points are in order along it, each at a value that grows with them, a time
//! or a distance: a part of the line is shown by it.

use crate::camera::OrbitCamera;
use crate::geo::Local;
use crate::math::{self, Vec3};

/// A point of a line to place on the land, by where it is in the world
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathPoint {
    /// Where the point is along the line: seconds since the start of a flight's log
    pub t: f64,
    pub lat: f64,
    pub lon: f64,
    /// Meters above the base the line is built on, a flight's takeoff; not a number: on the
    /// ground
    pub height: f32,
    /// sRGB
    pub color: [u8; 4],
    /// The line breaks before this point: what lies between is not known
    pub breaks: bool,
}

/// A line over the map, in a frame of its own
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The frame its points are in: around where it starts, a flight's takeoff
    pub origin: Local,
    pub points: Vec<LinePoint>,
}

/// A point of a line
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinePoint {
    /// Where it is along the line: never less than the point's before it
    pub t: f64,
    /// In the line's frame, its height above the sea
    pub position: Vec3,
    /// The height of the ground under it, above the sea
    pub ground: f32,
    pub color: [u8; 4],
    pub breaks: bool,
}

impl Line {
    /// The line of the points in `origin`'s frame: their heights above a base, which is `base`
    /// meters above the sea, and over the land at `floor`'s height, above the sea
    pub fn new(
        origin: Local,
        base: f32,
        path: &[PathPoint],
        floor: &dyn Fn(f64, f64) -> f32,
    ) -> Line {
        let points = path
            .iter()
            .filter(|p| p.lat.is_finite() && p.lon.is_finite())
            .map(|p| {
                let floor = floor(p.lat, p.lon);
                // Without a height, along the ground
                let height = if p.height.is_finite() {
                    base + p.height
                } else {
                    floor
                };
                LinePoint {
                    t: p.t,
                    position: origin.position(p.lat, p.lon, height),
                    ground: floor,
                    color: p.color,
                    breaks: p.breaks,
                }
            })
            .collect();
        Line { origin, points }
    }

    /// The camera that fits the line's points, from the land under them up, in `local`
    pub fn fit(&self, local: &Local) -> OrbitCamera {
        let placed = local.place(&self.origin);
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for p in &self.points {
            let position = placed.apply(p.position);
            for axis in 0..3 {
                lo[axis] = lo[axis].min(position[axis]);
                hi[axis] = hi[axis].max(position[axis]);
            }
            // Down to the land under it: a height, never east nor north. Taken on every axis,
            // it stretched the box from the line to the middle of a frame far from it, and the
            // fit went only part of the way there, each click a little more.
            lo[2] = lo[2].min(p.ground);
        }
        let center = [
            (lo[0] + hi[0]) / 2.0,
            (lo[1] + hi[1]) / 2.0,
            (lo[2] + hi[2]) / 2.0,
        ];
        let half = [
            (hi[0] - lo[0]) / 2.0,
            (hi[1] - lo[1]) / 2.0,
            (hi[2] - lo[2]) / 2.0,
        ];
        let radius = (half[0] * half[0] + half[1] * half[1] + half[2] * half[2]).sqrt();
        OrbitCamera::fit(math::wide(center), radius.max(40.0))
    }

    /// How many of its segments end at or before a value along it: all of them without one
    pub fn segments_until(&self, until: Option<f64>) -> usize {
        let count = self.points.len().saturating_sub(1);
        match until {
            None => count,
            Some(t) => self.points.partition_point(|p| p.t <= t).saturating_sub(1),
        }
    }

    /// Where the line is at a value along it, between its points; at a break, at the last point
    /// before it
    pub fn position_at(&self, t: f64) -> Option<Vec3> {
        let (first, last) = (self.points.first()?, self.points.last()?);
        if t < first.t || t > last.t {
            return None;
        }
        let next = self
            .points
            .partition_point(|p| p.t <= t)
            .min(self.points.len() - 1);
        let (a, b) = (self.points[next.saturating_sub(1)], self.points[next]);
        if b.breaks || b.t <= a.t || t <= a.t {
            return Some(if t >= b.t { b.position } else { a.position });
        }
        let f = ((t - a.t) / (b.t - a.t)) as f32;
        Some(math::add(
            a.position,
            math::scale(math::sub(b.position, a.position), f),
        ))
    }

    /// Where the line is at a value along it, between its points; across a break too, on its
    /// dashes: then also the values of the points on both sides
    pub fn locate(&self, t: f64) -> Option<(Vec3, Option<(f64, f64)>)> {
        let (first, last) = (self.points.first()?, self.points.last()?);
        if t < first.t || t > last.t {
            return None;
        }
        let next = self
            .points
            .partition_point(|p| p.t <= t)
            .min(self.points.len() - 1);
        let (a, b) = (self.points[next.saturating_sub(1)], self.points[next]);
        if b.t <= a.t || t <= a.t || t >= b.t {
            return Some((if t >= b.t { b.position } else { a.position }, None));
        }
        let f = ((t - a.t) / (b.t - a.t)) as f32;
        let position = math::add(
            a.position,
            math::scale(math::sub(b.position, a.position), f),
        );
        Some((position, b.breaks.then_some((a.t, b.t))))
    }

    /// The part within `span` up to `until`, fading out away from it: from fully opaque at
    /// `until` to transparent `span` before, and cut where the line is at those values
    pub fn trail(&self, until: f64, span: f64) -> Line {
        let from = until - span;
        let fade = |mut p: LinePoint| {
            let age = ((until - p.t) / span).clamp(0.0, 1.0);
            p.color[3] = (f64::from(p.color[3]) * (1.0 - age)).round() as u8;
            p
        };
        // On the segment that ends at index `next`, at a value; none across a break
        let between = |next: usize, t: f64| {
            let (a, b) = (
                *self.points.get(next.checked_sub(1)?)?,
                *self.points.get(next)?,
            );
            if b.breaks || b.t <= a.t {
                return None;
            }
            let f = ((t - a.t) / (b.t - a.t)).clamp(0.0, 1.0) as f32;
            let mix =
                |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * f).round() as u8;
            Some(LinePoint {
                t,
                position: math::add(
                    a.position,
                    math::scale(math::sub(b.position, a.position), f),
                ),
                ground: a.ground + (b.ground - a.ground) * f,
                color: [
                    mix(a.color[0], b.color[0]),
                    mix(a.color[1], b.color[1]),
                    mix(a.color[2], b.color[2]),
                    mix(a.color[3], b.color[3]),
                ],
                breaks: false,
            })
        };
        let start = self.points.partition_point(|p| p.t <= from);
        let end = self.points.partition_point(|p| p.t <= until);
        let mut points = Vec::new();
        points.extend(between(start, from));
        points.extend(self.points[start..end.max(start)].iter().copied());
        points.extend(between(end, until));
        if let Some(first) = points.first_mut() {
            first.breaks = false;
        }
        Line {
            origin: self.origin,
            points: points.into_iter().map(fade).collect(),
        }
    }

    /// The line with fewer points, for a view from far: each at least `apart` meters from the
    /// one kept before it, the first and the last kept, and those on both sides of a break.
    /// Thousands of segments shorter than a pixel, each widened to the line's width, would
    /// else be drawn over the same few pixels.
    pub fn thinned(&self, apart: f32) -> Line {
        let last = self.points.len().saturating_sub(1);
        let mut points: Vec<LinePoint> = Vec::new();
        for (i, point) in self.points.iter().enumerate() {
            let end = i == 0
                || i == last
                || point.breaks
                || self.points.get(i + 1).is_some_and(|next| next.breaks);
            let far = points
                .last()
                .is_none_or(|kept| math::length(math::sub(point.position, kept.position)) >= apart);
            if end || far {
                points.push(*point);
            }
        }
        Line {
            origin: self.origin,
            points,
        }
    }

    /// The vertices of its segments, each a quad widened on the screen by the shader
    pub fn line_vertices(&self) -> Vec<LineVertex> {
        let mut vertices = Vec::with_capacity(self.points.len() * 4);
        for pair in self.points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            // Each end in its point's color, blended along the segment. Across a break, dashes
            // in the color of the side it leaves: the line goes from one end to the other, by a
            // way that is not known.
            let (from, to, dashed) = if b.breaks {
                (a.color, a.color, 1.0)
            } else {
                (a.color, b.color, 0.0)
            };
            for (corner, color) in [
                ([0.0, -1.0], from),
                ([0.0, 1.0], from),
                ([1.0, -1.0], to),
                ([1.0, 1.0], to),
            ] {
                vertices.push(LineVertex {
                    a: a.position,
                    b: b.position,
                    corner,
                    color,
                    dashed,
                    floor: [a.ground, b.ground],
                });
            }
        }
        vertices
    }

    /// The curtain under each segment, down to the ground: opaque at the top, fading down. Each
    /// vertex knows the ground under it, onto which the curtain sinks with the line.
    pub fn curtain_vertices(&self, alpha: f32) -> Vec<CurtainVertex> {
        let mut vertices = Vec::with_capacity(self.points.len() * 4);
        for pair in self.points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            // Across a break, under the dashes: in their color, lighter, as what it shows is
            // guessed
            // Each end as opaque as its point's color allows
            let opacity =
                |color: [u8; 4], share: f32| (alpha * share * f32::from(color[3])).round() as u8;
            let (a_top, b_color, b_top) = if b.breaks {
                (
                    opacity(a.color, 0.5),
                    a.color,
                    opacity(b.color, 0.5).min(opacity(a.color, 0.5)),
                )
            } else {
                (opacity(a.color, 1.0), b.color, opacity(b.color, 1.0))
            };
            let under = |p: LinePoint| [p.position[0], p.position[1], p.ground.min(p.position[2])];
            let tint = |p: LinePoint, opacity: u8| [p.color[0], p.color[1], p.color[2], opacity];
            let b_tint = |opacity: u8| [b_color[0], b_color[1], b_color[2], opacity];
            for (position, color, floor) in [
                (a.position, tint(a, a_top), a.ground),
                (b.position, b_tint(b_top), b.ground),
                (under(b), b_tint(b_top / 6), b.ground),
                (under(a), tint(a, a_top / 6), a.ground),
            ] {
                vertices.push(CurtainVertex {
                    position,
                    color,
                    floor,
                });
            }
        }
        vertices
    }
}

/// A vertex of a curtain, with the height of the ground under it, onto which it sinks
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CurtainVertex {
    pub position: [f32; 3],
    /// sRGB, with its opacity
    pub color: [u8; 4],
    pub floor: f32,
}

/// A vertex of a line widened on the screen: its segment, which end and which side it is
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LineVertex {
    pub a: [f32; 3],
    pub b: [f32; 3],
    /// 0 at `a` and 1 at `b`; -1 on the right and 1 on the left
    pub corner: [f32; 2],
    pub color: [u8; 4],
    /// 1 for a dashed segment
    pub dashed: f32,
    /// The height of the ground under each end, above the sea: the line sinks onto it, from
    /// the top, as a 2D map
    pub floor: [f32; 2],
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::land::tests::local;

    /// Land at 1000 meters, rising to the east, under a line from a base at 1000 meters
    fn line(path: &[PathPoint]) -> Line {
        Line::new(local(), 1000.0, path, &|_, lon| {
            1000.0 + (lon - 6.0) as f32 * 1000.0
        })
    }
    use crate::mesh::quad_indices;

    #[test]
    fn a_line_has_one_segment_per_pair_of_points() {
        let point = |t: f64, lon: f64, breaks: bool| PathPoint {
            t,
            lat: 45.005,
            lon,
            height: 20.0,
            color: [255, 0, 0, 255],
            breaks,
        };
        let line = line(&[
            point(0.0, 6.001, true),
            point(1.0, 6.002, false),
            point(2.0, 6.003, true),
            PathPoint {
                lat: f64::NAN,
                ..point(3.0, 6.0, false)
            },
        ]);
        assert_eq!(line.points.len(), 3);
        assert_eq!(line.segments_until(None), 2);
        assert_eq!(line.segments_until(Some(1.5)), 1);
        assert_eq!(line.segments_until(Some(-1.0)), 0);
        let lines = line.line_vertices();
        assert_eq!(lines.len(), 8);
        // The second segment crosses a break: dashed, in the color it leaves
        assert_eq!((lines[0].dashed, lines[4].dashed), (0.0, 1.0));
        assert_eq!(lines[7].color, line.points[1].color);
        let curtain = line.curtain_vertices(0.4);
        assert_eq!(curtain.len(), 8);
        // Under the dashes, lighter, in the color they leave
        assert_eq!(curtain[4].color[3], curtain[0].color[3] / 2);
        assert_eq!(curtain[5].color, curtain[4].color);
        // Above the sea: the base's height and the point's above it
        assert_eq!(curtain[0].position[2], 1020.0);
        assert_eq!(curtain[3].position[2], line.points[0].ground);
        // Each vertex knows the ground under its point, to sink onto it from the top
        let [p0, p1] = [line.points[0].ground, line.points[1].ground];
        assert_eq!(lines[0].floor, [p0, p1]);
        assert_eq!(
            curtain.iter().take(4).map(|v| v.floor).collect::<Vec<_>>(),
            [p0, p1, p1, p0]
        );
        assert_eq!(quad_indices(2).len(), 12);
        // Between two points, halfway; at a break, before it
        let [a, b] = [line.points[0].position, line.points[1].position];
        let half = line.position_at(0.5).unwrap();
        assert!((half[0] - (a[0] + b[0]) / 2.0).abs() < 1e-3);
        assert_eq!(line.position_at(1.5), Some(b));
        assert_eq!(line.position_at(5.0), None);
        // Across a break: on the dashes, between the points around it
        let (lost, around) = line.locate(1.5).unwrap();
        let c = line.points[2].position;
        assert!((lost[0] - (b[0] + c[0]) / 2.0).abs() < 1e-3);
        assert_eq!(around, Some((1.0, 2.0)));
        assert_eq!(line.locate(0.5).unwrap().1, None);
        assert_eq!(line.locate(1.0), Some((b, None)));
    }

    #[test]
    fn a_thinned_line_keeps_its_ends_and_its_breaks() {
        // A point every 0.08 m or so eastward, a break in the middle
        let path: Vec<PathPoint> = (0..200)
            .map(|i| PathPoint {
                t: f64::from(i),
                lat: 45.005,
                lon: 6.001 + f64::from(i) * 1e-6,
                height: 20.0,
                color: [255, 0, 0, 255],
                breaks: i == 100,
            })
            .collect();
        let line = line(&path);
        let thinned = line.thinned(2.0);
        assert!(thinned.points.len() < line.points.len() / 10);
        assert_eq!(thinned.points.first(), line.points.first());
        assert_eq!(thinned.points.last(), line.points.last());
        // Both sides of the break, one after the other: its dashes go where they went
        let at = thinned.points.iter().position(|p| p.breaks).unwrap();
        assert_eq!(thinned.points[at].t, 100.0);
        assert_eq!(thinned.points[at - 1].t, 99.0);
        // No two points kept nearer than asked, but at the ends and the break
        for pair in thinned.points.windows(2) {
            let apart = math::length(math::sub(pair[1].position, pair[0].position));
            let end = [0.0, 99.0, 100.0, 199.0];
            assert!(apart >= 2.0 || end.contains(&pair[0].t) || end.contains(&pair[1].t));
        }
        // As far as it was drawn at a time, to a point or so
        assert_eq!(thinned.segments_until(None), thinned.points.len() - 1);
        // Nothing to leave out: as it is
        assert_eq!(line.thinned(0.0), line);
    }

    #[test]
    fn a_trail_fades_out_behind_now() {
        let point = |t: f64, lon: f64, breaks: bool| PathPoint {
            t,
            lat: 45.005,
            lon,
            height: 20.0,
            color: [255, 0, 0, 255],
            breaks,
        };
        let path: Vec<_> = (0..10)
            .map(|i| point(f64::from(i), 6.001 + f64::from(i) * 0.0001, i == 7))
            .collect();
        let line = line(&path);
        let trail = line.trail(5.5, 3.0);
        // Cut at 2.5 and 5.5, with the points between
        let times: Vec<f64> = trail.points.iter().map(|p| p.t).collect();
        assert_eq!(times, [2.5, 3.0, 4.0, 5.0, 5.5]);
        assert_eq!(trail.points[0].color[3], 0);
        assert_eq!(trail.points[4].color[3], 255);
        assert_eq!(trail.points[4].position, line.position_at(5.5).unwrap());
        assert!(trail
            .points
            .windows(2)
            .all(|w| w[0].color[3] < w[1].color[3]));
        // Not cut across a break: the trail ends at the last point before it
        let trail = line.trail(6.5, 3.0);
        assert_eq!(trail.points.last().unwrap().t, 6.0);
        // Before its first point, nothing
        assert!(line.trail(-1.0, 3.0).points.is_empty());
        let curtain = trail.curtain_vertices(0.4);
        assert_eq!(curtain[0].color[3], 0);
    }

    #[test]
    fn a_line_is_fitted_alike_from_a_view_far_from_it() {
        // A line 400 m long over land 300 m up, at 45° north: fitted from a view at the
        // equator, the same place, as far as the line is wide in that view's meters
        let origin = Local::new(45.0, 6.0);
        let point = |east: f32| LinePoint {
            t: 0.0,
            position: [east, 0.0, 350.0],
            ground: 300.0,
            color: [0; 4],
            breaks: false,
        };
        let line = Line {
            origin,
            points: vec![point(-200.0), point(200.0)],
        };
        let near = line.fit(&origin);
        let far = Local::new(0.0, 6.0);
        let seen = line.fit(&far);
        let world = |local: &Local, camera: &OrbitCamera| {
            local.to_world(camera.target[0], camera.target[1])
        };
        let (a, b) = (world(&origin, &near), world(&far, &seen));
        assert!(
            (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9,
            "{a:?} {b:?}"
        );
        let widened = (far.meters() / origin.meters()) as f32;
        assert!(
            (seen.distance / (near.distance * widened) - 1.0).abs() < 0.05,
            "{} for {}",
            seen.distance,
            near.distance * widened
        );
    }
}
