//! The attitude of an aircraft that doesn't log it, as Betaflight's: worked out from its gyro,
//! turned a little toward the gravity its accelerometer feels when it feels nothing else.
//!
//! - The aircraft's frame is forward, right, down; the world's north, east, down.
//! - The gyro alone drifts slowly; the accelerometer tells down only at rest or in a steady
//!   flight, so it counts only near 1 g and while the aircraft barely turns.
//! - Nothing tells the heading: the gyro turns it from 0, and [`align`] sets it on the GPS's
//!   course, where the aircraft flies fast, nose first.

/// How fast the attitude turns toward the gravity felt, per radian apart, a second
const TOWARD_GRAVITY: f64 = 0.3;
/// Gs off 1 beyond which the accelerometer feels more than gravity
const FEELS_MORE: f64 = 0.1;
/// Radians a second beyond which the aircraft turns too fast to tell gravity
const TURNS_FAST: f64 = 1.0;

/// The attitude, a unit quaternion from the aircraft's frame to the world's
pub(crate) struct Attitude {
    q: [f64; 4],
    started: bool,
}

impl Attitude {
    pub(crate) fn new() -> Self {
        Attitude {
            q: [1.0, 0.0, 0.0, 0.0],
            started: false,
        }
    }

    /// Turns by `gyro`, radians a second, over `dt` seconds, toward the gravity `acc`, in g:
    /// both forward, right, down. The first one sets the roll and the pitch from `acc` alone
    pub(crate) fn update(&mut self, dt: f64, gyro: [f64; 3], acc: [f64; 3]) {
        let felt = norm(acc);
        if !self.started {
            if felt > 0.5 {
                // At rest the accelerometer feels up: minus gravity
                let roll = (-acc[1]).atan2(-acc[2]);
                let pitch = acc[0].atan2((acc[1] * acc[1] + acc[2] * acc[2]).sqrt());
                self.q = from_euler(roll, pitch, 0.0);
                self.started = true;
            }
            return;
        }
        let mut turn = gyro;
        if (felt - 1.0).abs() < FEELS_MORE && norm(gyro) < TURNS_FAST {
            let [w, x, y, z] = self.q;
            // Up, in the aircraft's frame: what the accelerometer should feel
            let up = [
                -2.0 * (x * z - w * y),
                -2.0 * (y * z + w * x),
                -(w * w - x * x - y * y + z * z),
            ];
            let felt = acc.map(|a| a / felt);
            let error = cross(felt, up);
            for (turn, error) in turn.iter_mut().zip(error) {
                *turn += TOWARD_GRAVITY * error;
            }
        }
        let [w, x, y, z] = self.q;
        let [p, q, r] = turn.map(|t| t * dt / 2.0);
        self.q = normalized([
            w - x * p - y * q - z * r,
            x + w * p + y * r - z * q,
            y + w * q - x * r + z * p,
            z + w * r + x * q - y * p,
        ]);
    }

    /// Roll, right side down, pitch, nose up, and yaw, clockwise, in degrees; none before the
    /// first update that felt gravity
    pub(crate) fn euler(&self) -> Option<[f64; 3]> {
        if !self.started {
            return None;
        }
        let [w, x, y, z] = self.q;
        let roll = (2.0 * (w * x + y * z)).atan2(1.0 - 2.0 * (x * x + y * y));
        let pitch = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0).asin();
        let yaw = (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (y * y + z * z));
        Some([roll, pitch, yaw].map(f64::to_degrees))
    }
}

/// Roll, pitch and yaw as [`Attitude::euler`] gives them, of the quaternion Betaflight logs: its
/// x, y and z in its frame of forward, left, up, as fractions of 32767, its w the rest of one
pub(crate) fn of_quaternion(xyz: [f64; 3]) -> [f64; 3] {
    let [mut x, mut y, mut z] = xyz.map(|v| v / 32767.0);
    let m = x * x + y * y + z * z;
    let w = if m < 1.0 {
        (1.0 - m).sqrt()
    } else {
        let n = m.sqrt();
        [x, y, z] = [x / n, y / n, z / n];
        0.0
    };
    let roll = (2.0 * (w * x + y * z)).atan2(1.0 - 2.0 * (x * x + y * y));
    let pitch = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0).asin();
    let yaw = (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (y * y + z * z));
    // About the left and the up axes, the nose down and counterclockwise are positive
    [roll, -pitch, -yaw].map(f64::to_degrees)
}

fn from_euler(roll: f64, pitch: f64, yaw: f64) -> [f64; 4] {
    let (sr, cr) = (roll / 2.0).sin_cos();
    let (sp, cp) = (pitch / 2.0).sin_cos();
    let (sy, cy) = (yaw / 2.0).sin_cos();
    [
        cr * cp * cy + sr * sp * sy,
        sr * cp * cy - cr * sp * sy,
        cr * sp * cy + sr * cp * sy,
        cr * cp * sy - sr * sp * cy,
    ]
}

fn norm(v: [f64; 3]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalized(q: [f64; 4]) -> [f64; 4] {
    let n = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    q.map(|x| x / n)
}

/// Seconds around a time whose courses set the heading there
const ALIGN_SPAN: f64 = 30.0;
/// Meters a second from which an aircraft flies nose first; slower, if it never flies faster
const NOSE_FIRST: [f64; 2] = [6.0, 2.0];

/// Sets headings that turn from an arbitrary 0 on the courses the GPS tells while the aircraft
/// flies fast, else at all: each turned by the middle of the differences within [`ALIGN_SPAN`] around it,
/// else by that of the whole flight. `courses` are times, speeds and courses; none to align on
/// leaves them as they are and returns false
pub(crate) fn align(headings: &mut [(f64, f64)], courses: &[(f64, f64, f64)]) -> bool {
    let heading_at = |t: f64| {
        let i = headings.partition_point(|(at, _)| *at < t);
        headings
            .get(i.min(headings.len().saturating_sub(1)))
            .map(|(_, h)| *h)
    };
    let gaps_from = |fast: f64| -> Vec<(f64, f64)> {
        courses
            .iter()
            .filter(|(_, speed, _)| *speed >= fast)
            .filter_map(|&(t, _, course)| Some((t, wrap(course - heading_at(t)?))))
            .collect()
    };
    let gaps = NOSE_FIRST
        .into_iter()
        .map(gaps_from)
        .find(|gaps| !gaps.is_empty())
        .unwrap_or_default();
    let Some(overall) = circular_middle(gaps.iter().map(|(_, gap)| *gap)) else {
        return false;
    };
    // The gaps are in the order of their times: those near a heading are a slice of them, the
    // same for the many headings between two fixes
    let mut near: Option<(usize, usize, f64)> = None;
    for (t, heading) in headings.iter_mut() {
        let from = gaps.partition_point(|(at, _)| *at < *t - ALIGN_SPAN / 2.0);
        let to = gaps.partition_point(|(at, _)| *at <= *t + ALIGN_SPAN / 2.0);
        let gap = match near {
            Some((a, b, gap)) if (a, b) == (from, to) => gap,
            _ => {
                let gap = circular_middle(gaps[from..to].iter().map(|(_, gap)| *gap));
                let gap = gap.unwrap_or(overall);
                near = Some((from, to, gap));
                gap
            }
        };
        *heading = (*heading + gap).rem_euclid(360.0);
    }
    true
}

/// Degrees within half a turn of 0
fn wrap(degrees: f64) -> f64 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

/// The middle of angles, in degrees: their median around their mean direction
fn circular_middle(angles: impl Iterator<Item = f64>) -> Option<f64> {
    let angles: Vec<f64> = angles.collect();
    if angles.is_empty() {
        return None;
    }
    let (s, c) = angles.iter().fold((0.0, 0.0), |(s, c), a| {
        (s + a.to_radians().sin(), c + a.to_radians().cos())
    });
    let mean = s.atan2(c).to_degrees();
    let mut around: Vec<f64> = angles.iter().map(|a| wrap(a - mean)).collect();
    around.sort_by(f64::total_cmp);
    Some(wrap(mean + around[around.len() / 2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quaternion_of_betaflight_gives_the_roll_right_the_nose_up_and_clockwise() {
        // Half turns about forward, left and up, in Betaflight's frame
        let half = |degrees: f64| (degrees.to_radians() / 2.0).sin() * 32767.0;
        let close = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
        // Turned about forward, the left side up: leaning right
        assert!(close(
            of_quaternion([half(30.0), 0.0, 0.0]),
            [30.0, 0.0, 0.0]
        ));
        // About left, the nose down
        assert!(close(
            of_quaternion([0.0, half(20.0), 0.0]),
            [0.0, -20.0, 0.0]
        ));
        // About up, counterclockwise
        assert!(close(
            of_quaternion([0.0, 0.0, half(90.0)]),
            [0.0, 0.0, -90.0]
        ));
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.5
    }

    #[test]
    fn the_gyro_turns_it_and_gravity_brings_it_back() {
        let mut attitude = Attitude::new();
        // Level, at rest
        attitude.update(0.01, [0.0; 3], [0.0, 0.0, -1.0]);
        assert_eq!(attitude.euler(), Some([0.0, 0.0, 0.0]));
        // Rolls right at 90°/s for half a second and back, turns right at 30°/s for a second,
        // pitches up at 20°/s for a second
        let rate = |degrees: f64| degrees.to_radians();
        let flying = |attitude: &mut Attitude, gyro: [f64; 3], seconds: f64| {
            for _ in 0..(seconds * 1000.0) as usize {
                // Pushed by more than gravity: the gyro alone counts
                attitude.update(0.001, gyro, [0.0, 0.0, -2.0]);
            }
        };
        flying(&mut attitude, [rate(90.0), 0.0, 0.0], 0.5);
        let [roll, pitch, _] = attitude.euler().unwrap();
        assert!(near(roll, 45.0) && near(pitch, 0.0), "{roll} {pitch}");
        flying(&mut attitude, [-rate(90.0), 0.0, 0.0], 0.5);
        flying(&mut attitude, [0.0, 0.0, rate(30.0)], 1.0);
        flying(&mut attitude, [0.0, rate(20.0), 0.0], 1.0);
        let [roll, pitch, yaw] = attitude.euler().unwrap();
        assert!(
            near(roll, 0.0) && near(pitch, 20.0) && near(yaw, 30.0),
            "{roll} {pitch} {yaw}"
        );

        // At rest, level, it comes back level
        let mut resting = Attitude::new();
        resting.update(0.01, [0.0; 3], [0.0, 0.0, -1.0]);
        resting.q = from_euler(0.3, -0.2, 1.0);
        for _ in 0..30_000 {
            resting.update(0.001, [0.0; 3], [0.0, 0.0, -1.0]);
        }
        let [roll, pitch, yaw] = resting.euler().unwrap();
        assert!(near(roll, 0.0) && near(pitch, 0.0), "{roll} {pitch}");
        // Gravity tells nothing of the heading: it barely turns
        assert!((yaw - 1f64.to_degrees()).abs() < 3.0, "{yaw}");
    }

    #[test]
    fn the_first_rest_sets_the_tilt() {
        let mut attitude = Attitude::new();
        assert_eq!(attitude.euler(), None);
        // Nose up 30°: up leans forward in the aircraft's frame
        let (s, c) = 30f64.to_radians().sin_cos();
        attitude.update(0.01, [0.0; 3], [s, 0.0, -c]);
        let [roll, pitch, _] = attitude.euler().unwrap();
        assert!(near(roll, 0.0) && near(pitch, 30.0), "{roll} {pitch}");
    }

    #[test]
    fn the_headings_are_set_on_the_courses_flown_fast() {
        // Turned 100° from where it flew, slowly then fast
        let mut headings: Vec<(f64, f64)> = (0..100).map(|i| (i as f64, 10.0)).collect();
        let courses: Vec<(f64, f64, f64)> = (0..100)
            .map(|i| {
                (
                    i as f64,
                    if i < 50 { 1.0 } else { 10.0 },
                    110.0 + (i % 3) as f64,
                )
            })
            .collect();
        assert!(align(&mut headings, &courses));
        assert!(
            headings.iter().all(|(_, h)| (110.0..=112.0).contains(h)),
            "{headings:?}"
        );
        // Hardly moving: nothing to align on
        let still: Vec<_> = courses.iter().map(|&(t, _, c)| (t, 1.0, c)).collect();
        assert!(!align(&mut headings, &still));
    }
}
