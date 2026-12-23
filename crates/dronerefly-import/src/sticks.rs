//! Which axis of the remote does what, for the logs that record its two sticks without the mode it is
//! in: the aircraft follows them, and tells it.

/// Whether the left stick's axis is the one `motion` follows, rather than the right one's: as in
/// mode 2 unless the right one clearly follows it better
pub(crate) fn left_follows(
    left: Option<&[f64]>,
    right: Option<&[f64]>,
    motion: Option<&[f64]>,
) -> bool {
    let (Some(right), Some(motion)) = (right, motion) else {
        return true;
    };
    let right = correlation(right, motion);
    let left = left.map_or(f64::NAN, |left| correlation(left, motion));
    // Too little stick to tell: the axis barely moved, or moved with nothing
    let clear = |r: f64| r.is_finite() && r > 0.3;
    !(clear(right) && (left.is_nan() || right > left + 0.1))
}

/// The correlation of two columns over the rows both have, NaN when one doesn't vary
pub(crate) fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let pairs: Vec<_> = a
        .iter()
        .zip(b)
        .filter(|(a, b)| a.is_finite() && b.is_finite())
        .map(|(a, b)| (*a, *b))
        .collect();
    let n = pairs.len() as f64;
    if pairs.len() < 2 {
        return f64::NAN;
    }
    let (mean_a, mean_b) = pairs
        .iter()
        .fold((0.0, 0.0), |(x, y), (a, b)| (x + a / n, y + b / n));
    let (mut cov, mut var_a, mut var_b) = (0.0, 0.0, 0.0);
    for (a, b) in &pairs {
        cov += (a - mean_a) * (b - mean_b);
        var_a += (a - mean_a).powi(2);
        var_b += (b - mean_b).powi(2);
    }
    if var_a < 1e-12 || var_b < 1e-12 {
        return f64::NAN;
    }
    cov / (var_a * var_b).sqrt()
}
