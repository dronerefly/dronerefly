//! The small track of a flight, for a list or a map of many: its shape in few points, as an
//! encoded polyline to 5 decimals.

/// The most points of a small track
pub const MAX_POINTS: usize = 64;

/// Meters a small track may be off the whole one before it takes another point: about what 5
/// decimals of a degree can tell
const TOLERANCE: f64 = 1.0;

/// Meters in a degree of latitude
const DEGREE: f64 = 111_195.0;

/// The points of a track that keep its shape, [`MAX_POINTS`] at most: its ends, then again and
/// again the point farthest from what is drawn (Douglas-Peucker). Latitudes and longitudes; those
/// that are nowhere are left out.
pub fn simplify(track: impl IntoIterator<Item = [f64; 2]>) -> Vec<[f64; 2]> {
    let valid = |[lat, lon]: &[f64; 2]| lat.abs() <= 90.0 && lon.abs() <= 180.0;
    let track: Vec<[f64; 2]> = track.into_iter().filter(valid).collect();
    let Some(&[lat0, lon0]) = track.first() else {
        return Vec::new();
    };
    // Flat, around the first point, and going on across the antimeridian
    let east = DEGREE * lat0.to_radians().cos();
    let flat = |[lat, lon]: &[f64; 2]| {
        let lon = (lon - lon0 + 540.0).rem_euclid(360.0) - 180.0;
        [lon * east, (lat - lat0) * DEGREE]
    };
    let points: Vec<[f64; 2]> = track.iter().map(flat).collect();

    let last = points.len() - 1;
    let mut kept = vec![0];
    if last > 0 {
        kept.push(last);
    }
    // The spans still to split, each with its farthest point
    let mut spans: Vec<Span> = Span::between(&points, 0, last).into_iter().collect();
    while kept.len() < MAX_POINTS {
        let farthest = (0..spans.len()).max_by(|a, b| spans[*a].off.total_cmp(&spans[*b].off));
        let Some(span) = farthest.map(|at| spans.swap_remove(at)) else {
            break;
        };
        kept.push(span.farthest);
        spans.extend(Span::between(&points, span.from, span.farthest));
        spans.extend(Span::between(&points, span.farthest, span.to));
    }
    kept.sort_unstable();
    let mut kept: Vec<[f64; 2]> = kept.into_iter().map(|at| track[at]).collect();
    // A flight that didn't move is one point
    if points.iter().all(|[x, y]| x.hypot(*y) <= TOLERANCE) {
        kept.truncate(1);
    }
    kept
}

/// A part of a track drawn as a line
struct Span {
    from: usize,
    to: usize,
    farthest: usize,
    /// Meters the farthest point is off the line
    off: f64,
}

impl Span {
    /// None when the line is close enough
    fn between(points: &[[f64; 2]], from: usize, to: usize) -> Option<Span> {
        let off = |at: usize| distance(points[at], points[from], points[to]);
        let inside = (from + 1..to).map(|at| (at, off(at)));
        let (farthest, off) = inside.max_by(|a, b| a.1.total_cmp(&b.1))?;
        (off > TOLERANCE).then_some(Span {
            from,
            to,
            farthest,
            off,
        })
    }
}

/// From a point to a line between two others
fn distance([x, y]: [f64; 2], [ax, ay]: [f64; 2], [bx, by]: [f64; 2]) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let length = dx * dx + dy * dy;
    let along = if length > 0.0 {
        (((x - ax) * dx + (y - ay) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (x - ax - along * dx).hypot(y - ay - along * dy)
}

/// Points as an encoded polyline to 5 decimals, as most map services write them
pub fn encode(points: &[[f64; 2]]) -> String {
    let mut text = String::new();
    let mut before = [0i64; 2];
    for point in points {
        for (value, before) in point.iter().zip(&mut before) {
            let now = (value * 1e5).round() as i64;
            let delta = now - *before;
            *before = now;
            let mut bits = ((delta << 1) ^ (delta >> 63)) as u64;
            while bits >= 0x20 {
                text.push(char::from((bits & 0x1f | 0x20) as u8 + 63));
                bits >>= 5;
            }
            text.push(char::from(bits as u8 + 63));
        }
    }
    text
}

/// The points of an encoded polyline, none when it is damaged
pub fn decode(text: &str) -> Option<Vec<[f64; 2]>> {
    let mut points = Vec::new();
    let mut at = [0i64; 2];
    let mut bytes = text.bytes().peekable();
    while bytes.peek().is_some() {
        for value in &mut at {
            let (mut bits, mut shift) = (0u64, 0);
            loop {
                let byte = bytes.next()?.checked_sub(63).filter(|byte| *byte < 64)?;
                bits |= u64::from(byte & 0x1f) << shift;
                shift += 5;
                if byte & 0x20 == 0 {
                    break;
                }
                // More than any place on Earth takes
                if shift > 30 {
                    return None;
                }
            }
            *value += (bits >> 1) as i64 ^ -((bits & 1) as i64);
        }
        points.push(at.map(|value| value as f64 / 1e5));
    }
    Some(points)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_polyline_is_written_as_map_services_do() {
        // The example of the format's documentation
        let points = [[38.5, -120.2], [40.7, -120.95], [43.252, -126.453]];
        let text = "_p~iF~ps|U_ulLnnqC_mqNvxq`@";
        assert_eq!(encode(&points), text);
        assert_eq!(decode(text).unwrap(), points);
        assert_eq!(decode("").unwrap(), Vec::<[f64; 2]>::new());
        assert_eq!(decode("_p~iF"), None);
        assert_eq!(decode("é"), None);
        assert_eq!(decode("~~~~~~~~~~~~~~~~~~~~"), None);
    }

    #[test]
    fn the_corners_of_a_grid_are_kept() {
        // 10 lines of 200 m, 20 m apart, a point each meter
        let mut track = Vec::new();
        let mut corners = Vec::new();
        for line in 0..10 {
            let lat = 45.0 + f64::from(line) * 20.0 / DEGREE;
            let mut row: Vec<[f64; 2]> = (0..=200)
                .map(|x| [lat, 6.0 + f64::from(x) / DEGREE])
                .collect();
            if line % 2 == 1 {
                row.reverse();
            }
            corners.extend([row[0], row[200]]);
            track.extend(row);
        }
        assert_eq!(simplify(track), corners);
    }

    #[test]
    fn a_long_track_keeps_64_points_and_its_ends() {
        let track: Vec<[f64; 2]> = (0..50_000)
            .map(|i| f64::from(i) / 300.0)
            .map(|a| [45.0 + a.sin() * a * 1e-4, 6.0 + a.cos() * a * 1e-4])
            .collect();
        let small = simplify(track.clone());
        assert_eq!(small.len(), MAX_POINTS);
        assert_eq!(small.first(), track.first());
        assert_eq!(small.last(), track.last());
    }

    #[test]
    fn a_hover_is_a_point_and_nothing_is_nothing() {
        let hover = (0..100).map(|i| [45.0 + f64::from(i % 3) * 1e-6, 6.0]);
        assert_eq!(simplify(hover), [[45.0, 6.0]]);
        assert!(simplify([]).is_empty());
        assert!(simplify([[f64::NAN, 6.0], [45.0, 200.0]]).is_empty());
    }

    #[test]
    fn a_track_goes_on_across_the_antimeridian() {
        let track = [[0.0, 179.999], [0.0, 180.0], [0.0, -179.999]];
        assert_eq!(simplify(track), [track[0], track[2]]);
    }
}
