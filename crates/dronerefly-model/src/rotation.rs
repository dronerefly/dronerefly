//! Attitudes as turns of the aircraft: between two of them, the shortest turn, whatever its
//! angles. Angle by angle, a roll past a half turn or a pitch over the top would turn the other
//! way round

/// A unit quaternion: w, x, y, z
type Quaternion = [f64; 4];

/// The turn of the roll, pitch and yaw, in degrees: yaw, then pitch, then roll
fn of_angles([roll, pitch, yaw]: [f64; 3]) -> Quaternion {
    let half = |angle: f64| (angle.to_radians() / 2.0).sin_cos();
    let ((sr, cr), (sp, cp), (sy, cy)) = (half(roll), half(pitch), half(yaw));
    [
        cr * cp * cy + sr * sp * sy,
        sr * cp * cy - cr * sp * sy,
        cr * sp * cy + sr * cp * sy,
        cr * cp * sy - sr * sp * cy,
    ]
}

/// The roll, pitch and yaw of a turn, in degrees: the pitch within a quarter turn, the roll
/// and the yaw within a half turn
fn angles([w, x, y, z]: Quaternion) -> [f64; 3] {
    let roll = (2.0 * (w * x + y * z)).atan2(1.0 - 2.0 * (x * x + y * y));
    let pitch = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0).asin();
    let yaw = (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (y * y + z * z));
    [roll, pitch, yaw].map(f64::to_degrees)
}

/// The turn a `ratio` of the way from `a` to `b`, the shortest way
fn slerp(a: Quaternion, mut b: Quaternion, ratio: f64) -> Quaternion {
    let mut dot: f64 = a.iter().zip(b).map(|(a, b)| a * b).sum();
    // The same turn either sign: from the nearer
    if dot < 0.0 {
        b = b.map(|v| -v);
        dot = -dot;
    }
    let (from, to) = if dot > 0.9995 {
        (1.0 - ratio, ratio)
    } else {
        let angle = dot.acos();
        let sin = angle.sin();
        (
            ((1.0 - ratio) * angle).sin() / sin,
            (ratio * angle).sin() / sin,
        )
    };
    let q: Quaternion = std::array::from_fn(|i| from * a[i] + to * b[i]);
    let norm = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    q.map(|v| v / norm)
}

/// The attitude a `ratio` of the way from `a` to `b`, each roll, pitch and yaw in degrees, by
/// the shortest turn. The yaw from 0 to 360 unless either is given below 0
pub fn between(a: [f64; 3], b: [f64; 3], ratio: f64) -> [f64; 3] {
    let [roll, pitch, yaw] = angles(slerp(of_angles(a), of_angles(b), ratio));
    let yaw = match a[2] < 0.0 || b[2] < 0.0 {
        true => yaw,
        false => yaw.rem_euclid(360.0),
    };
    [roll, pitch, yaw]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
    }

    #[test]
    fn the_angles_come_back() {
        for attitude in [[10.0, -20.0, 30.0], [-170.0, 80.0, 350.0], [0.0, 0.0, 0.0]] {
            assert!(
                near(between(attitude, attitude, 0.5), attitude),
                "{attitude:?}"
            );
        }
    }

    #[test]
    fn a_flip_turns_the_short_way() {
        // Rolled past the half turn: through upside down, not back through level
        let [roll, pitch, yaw] = between([170.0, 0.0, 90.0], [-170.0, 0.0, 90.0], 0.5);
        assert!(
            (roll.abs() - 180.0).abs() < 1e-6 && pitch.abs() < 1e-6,
            "{roll} {pitch}"
        );
        assert!((yaw - 90.0).abs() < 1e-6, "{yaw}");
        // Over the top of a loop, where the angles swap to the other way round: the pitch up
        // to the vertical and the heading kept, the same turn
        let up = between([0.0, 80.0, 90.0], [180.0, 80.0, 270.0], 0.5);
        assert!((up[1] - 90.0).abs() < 1e-3, "{up:?}");
        let a_quarter = between([0.0, 80.0, 90.0], [180.0, 80.0, 270.0], 0.25);
        assert!((a_quarter[1] - 85.0).abs() < 1e-3, "{a_quarter:?}");
    }
}
