//! The light of the scene at an hour of the day: the sun's place in the sky at a time and place
//! of the world ([`Sun`]), and the light it gives the land, the models and the air ([`Light`]),
//! at dawn, by day, at dusk and at night, or between them as the sun goes.

use crate::math::Vec3;

/// Where the sun is in the sky, seen from a place of the world at a time
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sun {
    /// Its height over the horizon, in radians: under it below 0
    pub elevation: f64,
    /// Where it is, in radians clockwise from the north
    pub azimuth: f64,
    /// Whether it is before noon there: the sun rising, or not yet risen
    pub morning: bool,
}

impl Sun {
    /// The sun seen from `lat` and `lon`, in degrees, at `unix` seconds since 1970 UTC: within
    /// a hundredth of a degree between 1950 and 2050, by the Astronomical Almanac's low
    /// precision formulas
    pub fn at(unix: f64, lat: f64, lon: f64) -> Sun {
        // Days since noon UTC on January 1st 2000
        let n = unix / 86_400.0 + 2_440_587.5 - 2_451_545.0;
        let mean = (280.460 + 0.985_647_4 * n).rem_euclid(360.0);
        let anomaly = (357.528 + 0.985_600_3 * n).rem_euclid(360.0).to_radians();
        let ecliptic =
            (mean + 1.915 * anomaly.sin() + 0.020 * (2.0 * anomaly).sin()).to_radians();
        let obliquity = (23.439 - 0.000_000_4 * n).to_radians();
        let ascension = (obliquity.cos() * ecliptic.sin()).atan2(ecliptic.cos());
        let declination = (obliquity.sin() * ecliptic.sin()).asin();
        // The sidereal time there, then how far the sun is past its noon
        let sidereal = (280.460_618_37 + 360.985_647_366_29 * n + lon).to_radians();
        let hour = (sidereal - ascension + std::f64::consts::PI)
            .rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        let lat = lat.to_radians();
        let elevation =
            (lat.sin() * declination.sin() + lat.cos() * declination.cos() * hour.cos()).asin();
        let azimuth = (-declination.cos() * hour.sin())
            .atan2(declination.sin() * lat.cos() - declination.cos() * hour.cos() * lat.sin())
            .rem_euclid(std::f64::consts::TAU);
        Sun {
            elevation,
            azimuth,
            morning: hour < 0.0,
        }
    }

    /// The way toward it, east, north and up
    pub fn toward(&self) -> Vec3 {
        toward(self.azimuth, self.elevation)
    }
}

/// The way toward a point of the sky, east, north and up, from where it is, in radians
fn toward(azimuth: f64, elevation: f64) -> Vec3 {
    let (sa, ca) = azimuth.sin_cos();
    let (se, ce) = elevation.sin_cos();
    [(sa * ce) as f32, (ca * ce) as f32, se as f32]
}

/// An hour of the day, as its light
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeOfDay {
    Dawn,
    Day,
    Dusk,
    Night,
}

/// The heights of the sun, in degrees, from which the light is that of night, then of the dawn
/// or the dusk, which it stays until the next, then of the day: between them, it goes from one
/// to the next. Night ends at the end of the civil twilight, past which the land is dark.
const NIGHT_ENDS: f64 = -10.0;
const TWILIGHT_FROM: f64 = -3.0;
const TWILIGHT_TO: f64 = 6.0;
const DAY_FROM: f64 = 16.0;
/// The lowest the light comes from, in degrees: the sun under it lights the land as if it were
/// that high, so that its relief still shows
const LOWEST_LIGHT: f64 = 8.0;
/// The moon's light, from high, across the sky from where the sun is
const MOON_HEIGHT: f64 = 40.0;
/// The sun of each hour without a sun to take it from: by day from the south-west and high, at
/// dawn from the east and at dusk from the west, low
const DAY_SUN: (f64, f64) = (219.0, 47.0);
const DAWN_SUN: (f64, f64) = (95.0, 12.0);
const DUSK_SUN: (f64, f64) = (265.0, 12.0);
const NIGHT_SUN: (f64, f64) = (160.0, MOON_HEIGHT);

/// The light of a scene: the colors are linear, and those of the day leave everything as it
/// is, the land in the colors of its imagery
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    /// The way toward where the light comes from, east, north and up: the sun's, or the moon's
    pub toward: Vec3,
    /// The light from there, on what faces it
    pub sun: [f32; 3],
    /// The light of the sky all around, on everything
    pub ambient: [f32; 3],
    /// The air's color thin, seen straight up or from space
    pub air: [f32; 3],
    /// The air's color thick, toward the horizon
    pub air_pale: [f32; 3],
    /// The thick air's color toward the sun low over the horizon, and how much of it shows
    pub glow: [f32; 4],
    /// How much the stars show from the land, from 0 to 1: through the air, as at night
    pub stars: f32,
    /// How much of the night it is, from 0 to 1: a map is painted dark from half of it
    pub night: f32,
}

impl Light {
    /// The light of an hour of the day, from the side of the sky the sun is on where it is
    /// known: from the sun at dawn, by day and at dusk, its height that of the hour; at night,
    /// the moon's across the sky from it
    pub fn of(time: TimeOfDay, sun: Option<Sun>) -> Light {
        let (azimuth, elevation) = match time {
            TimeOfDay::Day => DAY_SUN,
            TimeOfDay::Dawn => DAWN_SUN,
            TimeOfDay::Dusk => DUSK_SUN,
            TimeOfDay::Night => NIGHT_SUN,
        };
        let azimuth = match (time, sun) {
            (TimeOfDay::Night, Some(sun)) => sun.azimuth.to_degrees() + 180.0,
            (_, Some(sun)) => sun.azimuth.to_degrees(),
            (_, None) => azimuth,
        };
        Light {
            toward: toward(azimuth.to_radians(), elevation.to_radians()),
            ..colors(time)
        }
    }

    /// The light under the sun where it is: that of the hour its height makes it, going from
    /// one to the next as it rises or sets; from it, never lower than [`LOWEST_LIGHT`], and at
    /// night from the moon
    pub fn under(sun: Sun) -> Light {
        let height = sun.elevation.to_degrees();
        let twilight = if sun.morning {
            TimeOfDay::Dawn
        } else {
            TimeOfDay::Dusk
        };
        let ramp = |from: f64, to: f64| ((height - from) / (to - from)).clamp(0.0, 1.0) as f32;
        let mut light = if height < TWILIGHT_FROM {
            colors(TimeOfDay::Night).mix(&colors(twilight), ramp(NIGHT_ENDS, TWILIGHT_FROM))
        } else {
            colors(twilight).mix(&colors(TimeOfDay::Day), ramp(TWILIGHT_TO, DAY_FROM))
        };
        let sun_way = toward(sun.azimuth, sun.elevation.max(LOWEST_LIGHT.to_radians()));
        let moon_way = toward(
            sun.azimuth + std::f64::consts::PI,
            MOON_HEIGHT.to_radians(),
        );
        light.toward = crate::math::normalize(lerp3(sun_way, moon_way, light.night));
        light
    }

    /// The hour whose light this most is
    pub fn time_of_day(&self, morning: bool) -> TimeOfDay {
        let day = &colors(TimeOfDay::Day);
        let twilight = if morning {
            TimeOfDay::Dawn
        } else {
            TimeOfDay::Dusk
        };
        if self.night >= 0.5 {
            TimeOfDay::Night
        } else if distance(&self.ambient, &day.ambient)
            < distance(&self.ambient, &colors(twilight).ambient)
        {
            TimeOfDay::Day
        } else {
            twilight
        }
    }

    /// The light a share of the way to another
    fn mix(&self, other: &Light, share: f32) -> Light {
        Light {
            toward: lerp3(self.toward, other.toward, share),
            sun: lerp3(self.sun, other.sun, share),
            ambient: lerp3(self.ambient, other.ambient, share),
            air: lerp3(self.air, other.air, share),
            air_pale: lerp3(self.air_pale, other.air_pale, share),
            glow: [0, 1, 2, 3].map(|k| self.glow[k] + (other.glow[k] - self.glow[k]) * share),
            stars: self.stars + (other.stars - self.stars) * share,
            night: self.night + (other.night - self.night) * share,
        }
    }
}

impl Default for Light {
    /// By day, from the south-west and high
    fn default() -> Self {
        Light::of(TimeOfDay::Day, None)
    }
}

fn lerp3(a: [f32; 3], b: [f32; 3], share: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * share)
}

fn distance(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

/// The colors of the light of an hour, from straight up
fn colors(time: TimeOfDay) -> Light {
    let up = [0.0, 0.0, 1.0];
    match time {
        // White: the land in its imagery's colors, the air blue, paler toward the horizon
        TimeOfDay::Day => Light {
            toward: up,
            sun: [1.0, 1.0, 1.0],
            ambient: [1.0, 1.0, 1.0],
            air: [0.023, 0.107, 0.686],
            air_pale: [0.62, 0.72, 0.88],
            glow: [1.0, 0.62, 0.45, 0.0],
            stars: 0.0,
            night: 0.0,
        },
        // A low, golden sun in a cool light, the horizon pink toward it
        TimeOfDay::Dawn => Light {
            toward: up,
            sun: [1.0, 0.8, 0.62],
            ambient: [0.6, 0.62, 0.74],
            air: [0.03, 0.09, 0.42],
            air_pale: [0.6, 0.62, 0.74],
            glow: [1.0, 0.72, 0.52, 0.9],
            stars: 0.0,
            night: 0.0,
        },
        // A low sun, warmer and redder than at dawn, the horizon orange toward it
        TimeOfDay::Dusk => Light {
            toward: up,
            sun: [1.0, 0.58, 0.32],
            ambient: [0.56, 0.48, 0.5],
            air: [0.02, 0.05, 0.3],
            air_pale: [0.56, 0.44, 0.44],
            glow: [1.0, 0.45, 0.16, 0.95],
            stars: 0.1,
            night: 0.0,
        },
        // Moonlight: dim and blue, the air dark, the stars out
        TimeOfDay::Night => Light {
            toward: up,
            sun: [0.18, 0.22, 0.32],
            ambient: [0.2, 0.23, 0.36],
            air: [0.004, 0.007, 0.025],
            air_pale: [0.02, 0.03, 0.06],
            glow: [1.0, 0.45, 0.2, 0.0],
            stars: 1.0,
            night: 1.0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seconds since 1970 of a time UTC
    fn utc(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> f64 {
        // Days from the civil date, Howard Hinnant's way
        let (y, m) = if month <= 2 {
            (year - 1, month + 9)
        } else {
            (year, month - 3)
        };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * m + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy as i32;
        let days = era * 146_097 + doe - 719_468;
        f64::from(days) * 86_400.0 + f64::from(hour * 3600 + minute * 60)
    }

    #[test]
    fn the_sun_is_where_the_almanac_has_it() {
        // Paris, the summer solstice at noon solar time (11:50 UTC): about 64.5° high, south
        let noon = Sun::at(utc(2024, 6, 20, 11, 50), 48.8566, 2.3522);
        assert!((noon.elevation.to_degrees() - 64.6).abs() < 0.5, "{noon:?}");
        assert!((noon.azimuth.to_degrees() - 180.0).abs() < 5.0, "{noon:?}");
        // Sunrise in Paris that day, 03:47 UTC: on the horizon, in the north-east, morning
        let rise = Sun::at(utc(2024, 6, 20, 3, 47), 48.8566, 2.3522);
        assert!(rise.elevation.to_degrees().abs() < 1.0, "{rise:?}");
        assert!((rise.azimuth.to_degrees() - 52.0).abs() < 3.0, "{rise:?}");
        assert!(rise.morning);
        // Sydney at 10:00 UTC in June: night there
        let sydney = Sun::at(utc(2024, 6, 20, 10, 0), -33.87, 151.21);
        assert!(sydney.elevation.to_degrees() < -20.0, "{sydney:?}");
        // The equinox at the equator, noon on the Greenwich meridian: almost straight up
        let equinox = Sun::at(utc(2024, 3, 20, 12, 7), 0.0, 0.0);
        assert!(equinox.elevation.to_degrees() > 89.0, "{equinox:?}");
    }

    #[test]
    fn the_light_goes_from_night_through_dawn_to_day() {
        let sun = |height: f64, morning: bool| Sun {
            elevation: height.to_radians(),
            azimuth: if morning { 1.5 } else { 4.7 },
            morning,
        };
        let night = Light::under(sun(-30.0, true));
        assert_eq!(night.time_of_day(true), TimeOfDay::Night);
        assert_eq!(night.night, 1.0);
        let dawn = Light::under(sun(1.0, true));
        assert_eq!(dawn.time_of_day(true), TimeOfDay::Dawn);
        assert_eq!(dawn.ambient, colors(TimeOfDay::Dawn).ambient);
        let dusk = Light::under(sun(1.0, false));
        assert_eq!(dusk.time_of_day(false), TimeOfDay::Dusk);
        let day = Light::under(sun(40.0, false));
        assert_eq!(day.time_of_day(false), TimeOfDay::Day);
        assert_eq!(day.ambient, [1.0; 3]);
        // In between, in between, step by step
        let mut last = Light::under(sun(-30.0, true)).ambient[0];
        for tenth in -300..=400 {
            let now = Light::under(sun(f64::from(tenth) / 10.0, true)).ambient[0];
            assert!((now - last).abs() < 0.01, "{tenth}: {last} to {now}");
            last = now;
        }
        // The light never from under the land: the sun on the horizon lights it from higher
        assert!(dawn.toward[2] >= (LOWEST_LIGHT.to_radians().sin() as f32) - 1e-4);
        assert!((crate::math::length(dawn.toward) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn an_hour_chosen_comes_from_the_side_of_the_sun() {
        let sun = Sun {
            elevation: 0.3,
            azimuth: 4.0,
            morning: false,
        };
        let dusk = Light::of(TimeOfDay::Dusk, Some(sun));
        let way = dusk.toward;
        let azimuth = f64::from(way[0].atan2(way[1])).rem_euclid(std::f64::consts::TAU);
        assert!((azimuth - 4.0).abs() < 1e-4, "{azimuth}");
        // At night, the moon across the sky
        let night = Light::of(TimeOfDay::Night, Some(sun));
        assert!(night.toward[0] * way[0] + night.toward[1] * way[1] < 0.0);
        assert_eq!(Light::default().ambient, [1.0; 3]);
    }
}
