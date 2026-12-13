//! The stars behind the globe, seen from space: those of the Bright Star Catalogue, each where
//! it is in the sky, as bright and as wide as its magnitude makes it, in its color.
//!
//! A star is at no distance: a way from the eye, in the frame of the sky, which turns with the
//! Earth. The view turns in that frame as its target goes round the globe and as the camera
//! turns about it, and nothing else moves a star: the sky passes behind the globe as the globe
//! is turned, at its own pace, not the land's, and a zoom leaves every star where it is while
//! the globe grows before them.

use crate::math::{DVec3, Mat4};

/// The stars, as `cargo xtask stars` writes them from the Bright Star Catalogue, 5th revised
/// edition (Hoffleit and Warren, 1991; VizieR V/50): the 9096 that have a magnitude, six bytes
/// each
const CATALOGUE: &[u8] = include_bytes!("stars.bin");
const RECORD: usize = 6;

/// The magnitude from which a star is at its full light: the brighter ones are wider
const FULL_LIGHT: f32 = 3.5;
/// The magnitude of the narrowest stars, half their width in points, and what a magnitude
/// brighter adds to it
const FAINT: f32 = 7.0;
const HALF_WIDTH: f32 = 0.6;
const HALF_WIDTH_PER_MAGNITUDE: f32 = 0.22;

/// The colors of the stars by their B−V, in sRGB: from the blue of the hottest, through white,
/// to the orange of the coolest
const COLORS: [(f32, [u8; 3]); 7] = [
    (-0.33, [155, 176, 255]),
    (-0.15, [170, 191, 255]),
    (0.0, [202, 215, 255]),
    (0.3, [248, 247, 255]),
    (0.65, [255, 244, 234]),
    (1.15, [255, 210, 161]),
    (1.64, [255, 204, 111]),
];
/// How much of its color a star keeps, the rest white: in full, the sky would be confetti
const COLORED: f32 = 0.6;

/// A star of the catalogue
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Star {
    /// Where it is at J2000, in degrees: its right ascension, from 0 to 360, and its
    /// declination, from the south at -90 to the north at 90
    pub ra: f32,
    pub dec: f32,
    /// Its visual magnitude: the smaller the brighter, Sirius at -1.46
    pub magnitude: f32,
    /// Its color, B−V: the smaller the bluer; none where the catalogue has none
    pub color: Option<f32>,
}

/// The stars of the catalogue, in its order
pub fn catalogue() -> impl Iterator<Item = Star> {
    CATALOGUE.as_chunks::<RECORD>().0.iter().map(|record| {
        let ra = u16::from_le_bytes([record[0], record[1]]);
        let dec = i16::from_le_bytes([record[2], record[3]]);
        let (magnitude, color) = (record[4] as i8, record[5] as i8);
        Star {
            ra: f32::from(ra) * 360.0 / 65536.0,
            dec: f32::from(dec) * 90.0 / 32767.0,
            magnitude: f32::from(magnitude) / 16.0,
            color: (color != i8::MIN).then(|| f32::from(color) / 50.0),
        }
    })
}

/// The way to a place of the sky, in its frame: x toward the right ascension 0 on the equator,
/// y a quarter turn east of it, z north. As the Earth's own, a right ascension for a longitude:
/// the sky turns with the Earth, each star over the same land.
pub fn way(ra: f64, dec: f64) -> DVec3 {
    let (sin_ra, cos_ra) = ra.to_radians().sin_cos();
    let (sin_dec, cos_dec) = dec.to_radians().sin_cos();
    [cos_dec * cos_ra, cos_dec * sin_ra, sin_dec]
}

/// The turn from the frame of the sky to that of a view of the globe: east, north and up at
/// the place its sphere touches the land, in degrees
pub fn from_sky(lat: f64, lon: f64) -> Mat4 {
    let (sin_lat, cos_lat) = lat.to_radians().sin_cos();
    let (sin_lon, cos_lon) = lon.to_radians().sin_cos();
    let east = [-sin_lon, cos_lon, 0.0];
    let north = [-sin_lat * cos_lon, -sin_lat * sin_lon, cos_lat];
    let up = [cos_lat * cos_lon, cos_lat * sin_lon, sin_lat];
    let mut turn = Mat4::IDENTITY;
    for k in 0..3 {
        turn.0[k] = [east[k] as f32, north[k] as f32, up[k] as f32, 0.0];
    }
    turn
}

/// The light of a star at the middle of its disc, from 0 to 1: its flux, a hundred times less
/// every five magnitudes, against that of a star of magnitude [`FULL_LIGHT`]. From Sirius to
/// the faintest of the catalogue, the flux falls 5000 times: the brightest are at the full
/// light, and wider.
pub fn light(magnitude: f32) -> f32 {
    10f32.powf(0.4 * (FULL_LIGHT - magnitude)).clamp(0.0, 1.0)
}

/// Half the width of a star's disc, in points: by its magnitude, not by its flux, which would
/// make blobs of the brightest
pub fn half_width(magnitude: f32) -> f32 {
    (HALF_WIDTH + HALF_WIDTH_PER_MAGNITUDE * (FAINT - magnitude)).max(HALF_WIDTH)
}

/// The color of a star of that B−V, linear, its brightest channel at 1, softened toward white;
/// white without one
pub fn tint(color: Option<f32>) -> [f32; 3] {
    let Some(color) = color else {
        return [1.0; 3];
    };
    let (first, last) = (COLORS[0], COLORS[COLORS.len() - 1]);
    let srgb = if color <= first.0 {
        first.1.map(f32::from)
    } else if color >= last.0 {
        last.1.map(f32::from)
    } else {
        let after = COLORS.iter().position(|(at, _)| *at > color).unwrap_or(1);
        let ((from, a), (to, b)) = (COLORS[after - 1], COLORS[after]);
        let share = (color - from) / (to - from);
        [0, 1, 2].map(|k| f32::from(a[k]) + (f32::from(b[k]) - f32::from(a[k])) * share)
    };
    srgb.map(|channel| 1.0 - (1.0 - (channel / 255.0).powf(2.2)) * COLORED)
}

/// A star as the shader reads an instance
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct StarInstance {
    /// The way to it, in the frame of the sky
    pub way: [f32; 3],
    /// Half the width of its disc, in points
    pub half_width: f32,
    /// Its light at the middle of its disc, from 0 to 1
    pub light: f32,
    /// Its color, linear
    pub tint: [u8; 4],
}

/// The stars of the catalogue, an instance each
pub fn instances() -> Vec<StarInstance> {
    catalogue()
        .map(|star| {
            let way = way(f64::from(star.ra), f64::from(star.dec));
            let [r, g, b] = tint(star.color).map(|channel| (channel * 255.0).round() as u8);
            StarInstance {
                way: way.map(|v| v as f32),
                half_width: half_width(star.magnitude),
                light: light(star.magnitude),
                tint: [r, g, b, 255],
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The angle between two ways, in degrees
    fn apart(a: DVec3, b: DVec3) -> f64 {
        let dot: f64 = (0..3).map(|k| a[k] * b[k]).sum();
        dot.clamp(-1.0, 1.0).acos().to_degrees()
    }

    fn brightest() -> Vec<Star> {
        let mut stars: Vec<Star> = catalogue().collect();
        stars.sort_by(|a, b| a.magnitude.total_cmp(&b.magnitude));
        stars
    }

    #[test]
    fn the_catalogue_has_its_stars_where_they_are_in_the_sky() {
        assert_eq!(catalogue().count(), 9096);
        // Sirius, Canopus, then Arcturus: the brightest, where they are at J2000
        let stars = brightest();
        let known = [
            (101.287, -16.716, -1.46),
            (95.988, -52.696, -0.72),
            (213.915, 19.182, -0.04),
        ];
        for (star, (ra, dec, magnitude)) in stars.iter().zip(known) {
            let off = apart(way(f64::from(star.ra), f64::from(star.dec)), way(ra, dec));
            assert!(off < 0.01, "{star:?}: {off}° from {ra} {dec}");
            assert!((star.magnitude - magnitude).abs() < 0.04, "{star:?}");
        }
        // The Pole Star, within a degree of the north
        let north = way(0.0, 90.0);
        let polaris = stars
            .iter()
            .filter(|star| star.magnitude < 2.5)
            .map(|star| apart(way(f64::from(star.ra), f64::from(star.dec)), north))
            .fold(f64::INFINITY, f64::min);
        assert!((0.5..1.0).contains(&polaris), "{polaris}°");
    }

    #[test]
    fn the_sky_turns_with_the_land_under_the_view() {
        let seen = |lat: f64, lon: f64, star: DVec3| {
            let at = from_sky(lat, lon).transform(star.map(|v| v as f32));
            [at[0], at[1], at[2]].map(f64::from)
        };
        // The star over a place: straight up from it
        let up = seen(45.0, 6.0, way(6.0, 45.0));
        assert!(apart(up, [0.0, 0.0, 1.0]) < 0.05, "{up:?}");
        // The north of the sky: north, as high as the place's latitude
        let pole = seen(45.0, 6.0, way(0.0, 90.0));
        assert!(apart(pole, way(90.0, 45.0)) < 0.05, "{pole:?}");
        // A star east of the place rises in the east, and the land moved east passes under it
        let east = seen(0.0, 0.0, way(30.0, 0.0));
        assert!(apart(east, [0.5, 0.0, 0.75f64.sqrt()]) < 0.05, "{east:?}");
        let under = seen(0.0, 30.0, way(30.0, 0.0));
        assert!(apart(under, [0.0, 0.0, 1.0]) < 0.05, "{under:?}");
    }

    #[test]
    fn a_star_is_as_bright_and_as_wide_as_its_magnitude_makes_it() {
        // At the full light from magnitude 3.5; five magnitudes fainter, a hundredth of it
        assert_eq!(light(-1.46), 1.0);
        assert_eq!(light(3.5), 1.0);
        assert!((light(6.0) - 0.1).abs() < 1e-3);
        // Sirius four times as wide as the faintest, none narrower than them
        assert!((half_width(-1.46) / half_width(7.0) - 4.1).abs() < 0.1);
        assert_eq!(half_width(7.9), half_width(7.0));
    }

    #[test]
    fn the_hot_stars_are_blue_and_the_cool_ones_orange() {
        // Rigel, the Sun's like, Betelgeuse
        let [blue, sun, orange] = [-0.03, 0.65, 1.85].map(|color| tint(Some(color)));
        assert!(blue[2] == 1.0 && blue[0] < 0.8, "{blue:?}");
        assert!(sun[0] == 1.0 && sun[2] > 0.8, "{sun:?}");
        assert!(orange[0] == 1.0 && orange[2] < 0.55, "{orange:?}");
        assert_eq!(tint(None), [1.0; 3]);
        // No jump from a color to the next
        let steps = (-40..200).map(|k| tint(Some(k as f32 / 100.0)));
        let jump = steps
            .clone()
            .zip(steps.skip(1))
            .map(|(a, b)| (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max))
            .fold(0.0, f32::max);
        assert!(jump < 0.02, "{jump}");
    }

    #[test]
    fn the_instances_are_the_stars_of_the_catalogue() {
        let instances = instances();
        assert_eq!(instances.len(), 9096);
        assert_eq!(std::mem::size_of::<StarInstance>(), 24);
        for star in &instances {
            let length = star.way.iter().map(|v| v * v).sum::<f32>().sqrt();
            assert!((length - 1.0).abs() < 1e-5);
            assert!(star.light > 0.0 && star.light <= 1.0);
        }
    }
}
