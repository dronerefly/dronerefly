//! What a pilot tunes with, worked out over a span of the flight from its tuning channels: the
//! noise of the gyro by frequency, the D term before its filters, and how the gyro follows a
//! step of its setpoint.
//!
//! - **The rate is the stream's own**: its records over their span, never what a header
//!   announces, so that each peak is at its frequency. The records are taken as evenly spaced
//!   between the gaps; where they aren't, [`Signal::irregular`] says so.
//! - **Only between the gaps**: a stretch is cut at a gap and at a missing value, and each is
//!   worked out alone.
//! - **The spectrum** is Welch's: segments of half a second, overlapping by three quarters,
//!   each under a Hann window, their power averaged, in decibels of (°/s)² per hertz.
//! - **The step response** comes from the setpoint and the gyro over windows of a second where
//!   the setpoint changes and the gyro follows its shape, in the air and short of a flip: in the
//!   others, an autopilot asks against the wind, which tells nothing of the answer. The gyro's answer to an impulse,
//!   found by Wiener's deconvolution, then summed into its answer to a step. At each time, the
//!   mean of the middle half of the windows: a gust or a turn against a stop makes some of them
//!   answer anything.

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::{Angle, Channel, Flight, Phase};

/// Intervals further apart than this share of the usual one make records irregular
const EVEN: f64 = 0.05;
/// The share of irregular intervals past which a span's records are told irregular
const IRREGULAR_SHARE: f64 = 0.01;
/// Seconds of a segment of the spectrum
const SEGMENT: f64 = 0.5;
/// Seconds of a window of the step response, and of the answer kept
const WINDOW: f64 = 1.0;
const ANSWER: f64 = 0.5;
/// Degrees a second the setpoint must change by in a window for its answer to count, as a turn
/// held tells nothing of it, and those it must not reach: in a flip the motors saturate, and the
/// answer is no longer the controller's
const MOVED: f64 = 20.0;
const FLIP: f64 = 500.0;
/// The least correlation of the gyro with the setpoint in a window, at the best delay up to
/// [`LATEST`] seconds, for the window to tell an answer: of its shape, whatever its size
const FOLLOWS: f64 = 0.7;
const LATEST: f64 = 0.2;
/// Seconds before a step where a part of its answer is found: the deconvolution, short of the
/// frequencies the sticks don't have, spreads it as much before as after. Without it, a gyro that
/// follows at once would only seem to reach the half
const EARLY: f64 = 0.05;
/// The noise of Wiener's deconvolution, a share of the mean power of the setpoint
const NOISE: f64 = 0.01;
/// Hertz past which the deconvolution is smoothed out, without moving the answer in time: what
/// it finds there is noise more than answer
const SMOOTHED: f64 = 200.0;

/// The values of a channel over a span, in stretches without a gap
#[derive(Debug, Clone, PartialEq)]
pub struct Signal {
    /// Records a second
    pub rate: f64,
    /// The stretches, each evenly spaced, with the time of their first record
    pub stretches: Vec<(f64, Vec<f64>)>,
    /// Whether intervals are uneven within the stretches: what is worked out is then less sure
    pub irregular: bool,
    /// Whether the span has gaps, or missing values, which cut it
    pub cut: bool,
}

impl Signal {
    /// The records of a sampled channel from `from` to `to`, none without two of them
    pub fn of(flight: &Flight, channel: Channel, from: f64, to: f64) -> Option<Signal> {
        let (timeline, series) = flight.sampled(channel)?;
        let first = timeline.t.partition_point(|&t| t < from);
        let last = timeline.t.partition_point(|&t| t <= to);
        Signal::within(
            &timeline.t,
            |i| series.get(i),
            first..last,
            |i| timeline.is_gap(i),
        )
    }

    /// `values` at the times `t`, over the records `range`, cut where `gap` and where a value is
    /// missing
    fn within(
        t: &[f64],
        value: impl Fn(usize) -> f64,
        range: std::ops::Range<usize>,
        gap: impl Fn(usize) -> bool,
    ) -> Option<Signal> {
        let mut stretches: Vec<(f64, Vec<f64>)> = Vec::new();
        let mut intervals = Vec::new();
        let mut cut = false;
        let mut open = false;
        for i in range.clone() {
            let v = value(i);
            if !v.is_finite() {
                cut |= open;
                open = false;
                continue;
            }
            if open {
                intervals.push(t[i] - t[i - 1]);
                stretches.last_mut().expect("open").1.push(v);
            } else {
                stretches.push((t[i], vec![v]));
                open = true;
            }
            if i + 1 < range.end && gap(i) {
                cut = true;
                open = false;
            }
        }
        if intervals.is_empty() {
            return None;
        }
        let mut sorted = intervals.clone();
        sorted.sort_by(f64::total_cmp);
        let usual = sorted[sorted.len() / 2];
        if usual <= 0.0 {
            return None;
        }
        let uneven = intervals
            .iter()
            .filter(|dt| ((*dt - usual) / usual).abs() > EVEN)
            .count();
        // The records over their span: a flight controller that skips frames writes fewer than
        // its usual interval tells
        let span: f64 = intervals.iter().sum();
        Some(Signal {
            rate: intervals.len() as f64 / span,
            stretches,
            irregular: uneven as f64 > IRREGULAR_SHARE * intervals.len() as f64,
            cut,
        })
    }

    /// Records in all
    pub fn len(&self) -> usize {
        self.stretches.iter().map(|(_, values)| values.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Power by frequency
#[derive(Debug, Clone, PartialEq)]
pub struct Spectrum {
    /// Hertz, from 0 to half the rate
    pub frequencies: Vec<f64>,
    /// Decibels of (unit)² per hertz
    pub power: Vec<f64>,
    /// The segments averaged
    pub segments: usize,
}

impl Spectrum {
    /// Welch's spectrum of a signal, none if no stretch holds a segment
    pub fn of(signal: &Signal) -> Option<Spectrum> {
        let size = segment_size(signal.rate, SEGMENT);
        let window = hann(size);
        let fft = FftPlanner::new().plan_fft_forward(size);
        let weight: f64 = window.iter().map(|w| w * w).sum();
        let bins = size / 2 + 1;
        let mut power = vec![0.0; bins];
        let mut segments = 0;
        let mut buffer = vec![Complex::default(); size];
        for (_, values) in &signal.stretches {
            for start in (0..)
                .map(|k| k * (size / 4))
                .take_while(|start| start + size <= values.len())
            {
                transform(&*fft, &values[start..start + size], &window, &mut buffer);
                for (bin, power) in power.iter_mut().enumerate() {
                    *power += buffer[bin].norm_sqr();
                }
                segments += 1;
            }
        }
        if segments == 0 {
            return None;
        }
        let scale = 1.0 / (signal.rate * weight * segments as f64);
        let power = power
            .iter()
            .enumerate()
            .map(|(bin, p)| {
                // Both sides, but the middle and the end, which have one
                let both = if bin == 0 || bin == size / 2 {
                    1.0
                } else {
                    2.0
                };
                10.0 * (p * scale * both).max(1e-12).log10()
            })
            .collect();
        Some(Spectrum {
            frequencies: frequencies(bins, size, signal.rate),
            power,
            segments,
        })
    }

    /// The frequency of the most power from `above` hertz, and that power
    pub fn peak(&self, above: f64) -> Option<(f64, f64)> {
        self.frequencies
            .iter()
            .zip(&self.power)
            .filter(|(f, _)| **f >= above)
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(f, p)| (*f, *p))
    }
}

/// Hertz of the band where the D term is the same before and after its filters, which pass it
const D_BAND: (f64, f64) = (5.0, 40.0);

/// The D term of an axis before its filters, one value per record of the gyro: the change of
/// the gyro a second, in the scale of the D term the log has, matched to it over the flight in
/// [`D_BAND`], under its filters' cutoffs. None without the gyro or the D term, or a D term that never moves.
pub fn d_term_before(flight: &Flight, axis: Angle) -> Option<Vec<f64>> {
    let gyro_channel = Channel::Rate(axis);
    let (timeline, gyro) = flight.sampled(gyro_channel)?;
    let logged = flight.values_on(Channel::Pid(crate::Term::D, axis), gyro_channel)?;
    // Nothing to match a D term that is always 0 to
    if !(0..logged.len()).any(|i| logged.get(i).is_finite() && logged.get(i) != 0.0) {
        return None;
    }
    let t = &timeline.t;
    let change: Vec<f64> = (0..t.len())
        .map(|i| match i {
            0 => f64::NAN,
            _ if timeline.is_gap(i - 1) => f64::NAN,
            _ => (gyro.get(i) - gyro.get(i - 1)) / (t[i] - t[i - 1]).max(1e-6),
        })
        .collect();
    let (start, end) = (0, t.len());
    let gap = |i: usize| timeline.is_gap(i);
    let band = |signal: &Signal| -> Option<f64> {
        let spectrum = Spectrum::of(signal)?;
        let power = spectrum
            .frequencies
            .iter()
            .zip(&spectrum.power)
            .filter(|(f, _)| (D_BAND.0..=D_BAND.1).contains(*f))
            .map(|(_, p)| 10f64.powf(p / 10.0));
        Some(power.sum())
    };
    let both = |i: usize| match logged.get(i).is_finite() {
        true => change[i],
        false => f64::NAN,
    };
    let of_change = band(&Signal::within(t, both, start..end, gap)?)?;
    let of_logged = band(&Signal::within(
        t,
        |i| match change[i].is_finite() {
            true => logged.get(i),
            false => f64::NAN,
        },
        start..end,
        gap,
    )?)?;
    if of_change <= 0.0 || of_logged <= 1e-12 {
        return None;
    }
    // The sign of the D term against the gyro's change, from their sum of products
    let product: f64 = (start..end)
        .map(|i| change[i] * logged.get(i))
        .filter(|v| v.is_finite())
        .sum();
    let scale = (of_logged / of_change).sqrt() * if product < 0.0 { -1.0 } else { 1.0 };
    Some(change.into_iter().map(|v| v * scale).collect())
}

/// How the gyro answers a step of its setpoint
#[derive(Debug, Clone, PartialEq)]
pub struct StepResponse {
    /// Seconds after the step
    pub t: Vec<f64>,
    /// The gyro over the setpoint: 1 where it follows
    pub answer: Vec<f64>,
    /// Between which the middle half of the windows are, whose mean is the answer: far apart, it
    /// is less sure
    pub spread: Vec<(f64, f64)>,
    /// The windows it comes from, all of them
    pub windows: usize,
}

impl StepResponse {
    /// Of an axis, over the windows from `from` to `to` where the setpoint moved
    pub fn of(flight: &Flight, axis: Angle, from: f64, to: f64) -> Option<StepResponse> {
        let setpoint = Channel::RateSetpoint(axis);
        let rate = Channel::Rate(axis);
        let (timeline, asked) = flight.sampled(setpoint)?;
        let gyro = flight.values_on(rate, setpoint)?;
        let start = timeline.t.partition_point(|&t| t < from);
        let end = timeline.t.partition_point(|&t| t <= to);
        // On the ground the aircraft can't turn as it is asked. Without a height nothing tells when
        // it is there, and its phase is the ground all along
        let told = flight.summary.air_time.is_some();
        let phases = flight.states(Channel::Phase).filter(|_| told);
        let grounded = |t: f64| {
            phases
                .and_then(|phases| phases.at(t))
                .is_some_and(|phase| Phase::of(phase) == Phase::Ground)
        };
        StepResponse::within(
            &timeline.t,
            |i| match grounded(timeline.t[i]) {
                true => f64::NAN,
                false => asked.get(i),
            },
            |i| gyro.get(i),
            start..end,
            |i| timeline.is_gap(i),
        )
    }

    /// Of the setpoint `asked` and the gyro's answer at the times `t`, over the records `range`
    fn within(
        t: &[f64],
        asked: impl Fn(usize) -> f64,
        gyro: impl Fn(usize) -> f64,
        range: std::ops::Range<usize>,
        gap: impl Fn(usize) -> bool,
    ) -> Option<StepResponse> {
        let both = |i: usize| match gyro(i).is_finite() {
            true => asked(i),
            false => f64::NAN,
        };
        let input = Signal::within(t, both, range, gap)?;
        let length = (input.rate * WINDOW).round() as usize;
        let kept = (input.rate * ANSWER).round() as usize;
        if length < 32 || kept < 2 {
            return None;
        }
        // Room for the answer past the window's end, that it doesn't come round on its start
        let size = (2 * length).next_power_of_two();
        let mut planner = FftPlanner::new();
        let forward = planner.plan_fft_forward(size);
        let inverse = planner.plan_fft_inverse(size);
        let window = hann(length);
        let cutoff = SMOOTHED.min(input.rate / 2.0);
        let mut answers: Vec<Vec<f64>> = Vec::new();
        let (mut x, mut y) = (
            vec![Complex::default(); size],
            vec![Complex::default(); size],
        );
        for (t0, values) in &input.stretches {
            let first = t.partition_point(|&t| t < *t0);
            let hop = (length / 4).max(1);
            for offset in (0..)
                .map(|k| k * hop)
                .take_while(|o| o + length <= values.len())
            {
                let asked = &values[offset..offset + length];
                let most = asked.iter().fold(0.0_f64, |most, v| most.max(v.abs()));
                let (low, high) = (asked.iter()).fold((f64::MAX, f64::MIN), |(low, high), v| {
                    (low.min(*v), high.max(*v))
                });
                if high - low < MOVED || most >= FLIP {
                    continue;
                }
                let answered: Vec<f64> = (first + offset..first + offset + length)
                    .map(&gyro)
                    .collect();
                let latest = (input.rate * LATEST) as usize;
                if !(0..=latest)
                    .any(|late| correlation(&asked[..length - late], &answered[late..]) >= FOLLOWS)
                {
                    continue;
                }
                transform(&*forward, asked, &window, &mut x);
                transform(&*forward, &answered, &window, &mut y);
                let power = x.iter().map(|c| c.norm_sqr()).sum::<f64>() / size as f64;
                let noise = NOISE * power;
                for (bin, (x, y)) in x.iter().zip(&mut y).enumerate() {
                    let frequency = bin.min(size - bin) as f64 * input.rate / size as f64;
                    let smooth = match frequency < cutoff {
                        true => 0.5 + 0.5 * (std::f64::consts::PI * frequency / cutoff).cos(),
                        false => 0.0,
                    };
                    *y = *y * x.conj() / (x.norm_sqr() + noise) * smooth;
                }
                inverse.process(&mut y);
                // What the smoothing put before the step counts in the answer
                let early = (input.rate * EARLY).round() as usize;
                let before = y[size - early.min(size - kept)..].iter();
                let mut total = before.map(|c| c.re).sum::<f64>() / size as f64;
                answers.push(
                    (y[..kept].iter())
                        .map(|c| {
                            total += c.re / size as f64;
                            total
                        })
                        .collect(),
                );
            }
        }
        if answers.is_empty() {
            return None;
        }
        let quarter = answers.len() / 4;
        let (answer, spread) = (0..kept)
            .map(|i| {
                let mut at: Vec<f64> = answers.iter().map(|answer| answer[i]).collect();
                at.sort_by(f64::total_cmp);
                let middle = &at[quarter..at.len() - quarter];
                let mean = middle.iter().sum::<f64>() / middle.len() as f64;
                (mean, (middle[0], middle[middle.len() - 1]))
            })
            .unzip();
        Some(StepResponse {
            t: (0..kept).map(|i| i as f64 / input.rate).collect(),
            answer,
            spread,
            windows: answers.len(),
        })
    }

    /// The highest of the answer, and when
    pub fn peak(&self) -> (f64, f64) {
        self.t
            .iter()
            .zip(&self.answer)
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or((0.0, 0.0), |(t, v)| (*t, *v))
    }

    /// Seconds until the answer first reaches half the step
    pub fn delay(&self) -> Option<f64> {
        let i = self.answer.iter().position(|v| *v >= 0.5)?;
        Some(self.t[i])
    }
}

/// How alike two series are, from -1 to 1, 0 where one doesn't move
fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let (mean_a, mean_b) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let (mut both, mut of_a, mut of_b) = (0.0, 0.0, 0.0);
    for (a, b) in a.iter().zip(b) {
        let (a, b) = (a - mean_a, b - mean_b);
        both += a * b;
        of_a += a * a;
        of_b += b * b;
    }
    match of_a * of_b > 0.0 {
        true => both / (of_a * of_b).sqrt(),
        false => 0.0,
    }
}

/// Points of a segment of `seconds` at `rate`, a power of two
fn segment_size(rate: f64, seconds: f64) -> usize {
    ((rate * seconds).round() as usize)
        .next_power_of_two()
        .max(16)
}

pub(crate) fn hann(length: usize) -> Vec<f64> {
    let n = length as f64;
    (0..length)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n).cos())
        .collect()
}

pub(crate) fn frequencies(bins: usize, size: usize, rate: f64) -> Vec<f64> {
    (0..bins)
        .map(|bin| bin as f64 * rate / size as f64)
        .collect()
}

/// The transform of `values` under `window`, less their mean, padded with zeros to its size
pub(crate) fn transform(
    fft: &dyn Fft<f64>,
    values: &[f64],
    window: &[f64],
    buffer: &mut [Complex<f64>],
) {
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    for (i, slot) in buffer.iter_mut().enumerate() {
        let value = match (values.get(i), window.get(i)) {
            (Some(v), Some(w)) => (v - mean) * w,
            _ => 0.0,
        };
        *slot = Complex::new(value, 0.0);
    }
    fft.process(buffer);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal(rate: f64, seconds: f64, value: impl Fn(f64) -> f64) -> Signal {
        let n = (rate * seconds) as usize;
        let t: Vec<f64> = (0..n).map(|i| i as f64 / rate).collect();
        Signal::within(&t, |i| value(t[i]), 0..n, |_| false).unwrap()
    }

    #[test]
    fn a_tone_peaks_at_its_frequency_at_the_rate_of_the_records() {
        let tone = signal(1000.0, 10.0, |t| {
            (2.0 * std::f64::consts::PI * 180.0 * t).sin()
        });
        assert!((tone.rate - 1000.0).abs() < 1e-6);
        assert!(!tone.irregular && !tone.cut);
        let spectrum = Spectrum::of(&tone).unwrap();
        let (frequency, _) = spectrum.peak(10.0).unwrap();
        assert!((frequency - 180.0).abs() < 2.0, "{frequency}");
        assert_eq!(*spectrum.frequencies.last().unwrap(), 500.0);
    }

    #[test]
    fn a_gyro_that_follows_late_answers_a_step_after_its_delay_without_overshoot() {
        // Setpoints held a while each, followed 10 ms late by a gyro that closes half the gap
        // every 5 ms
        let rate = 1000.0;
        let n = 20_000;
        let t: Vec<f64> = (0..n).map(|i| i as f64 / rate).collect();
        let asked: Vec<f64> = (0..n)
            .map(|i| [0.0, 300.0, -200.0, 100.0, 400.0, -350.0][(i / 300) % 6])
            .collect();
        let mut gyro = vec![0.0; n];
        let pull = 1.0 - 0.5f64.powf(1.0 / 5.0);
        for i in 1..n {
            let target = asked[i.saturating_sub(10)];
            gyro[i] = gyro[i - 1] + (target - gyro[i - 1]) * pull;
        }
        let step = StepResponse::within(&t, |i| asked[i], |i| gyro[i], 0..n, |_| false).unwrap();
        assert!(step.windows > 50);
        let delay = step.delay().unwrap();
        // 10 ms late, then half the way in 5 ms
        assert!((delay - 0.015).abs() < 0.003, "{delay}");
        let (_, peak) = step.peak();
        assert!((0.9..1.1).contains(&peak), "{peak}");
        let end = step.answer.last().unwrap();
        assert!((end - 1.0).abs() < 0.1, "{end}");
    }

    #[test]
    fn a_gyro_that_follows_at_once_reaches_the_step_whatever_the_sticks() {
        let n = 20_000;
        let t: Vec<f64> = (0..n).map(|i| i as f64 / 500.0).collect();
        // Smooth moves, that have only low frequencies
        let asked: Vec<f64> = (t.iter())
            .map(|t| 90.0 * (t * 7.0).sin() + 60.0 * (t * 19.0).sin() + 30.0 * (t * 43.0).cos())
            .collect();
        let step = StepResponse::within(&t, |i| asked[i], |i| asked[i], 0..n, |_| false).unwrap();
        let end = step.answer.last().unwrap();
        assert!((end - 1.0).abs() < 0.1, "{end}");
    }

    #[test]
    fn a_noisy_gyro_that_follows_ends_at_the_step() {
        // Short pushes of the stick, most of them small, at the rate of an autopilot's log
        let rate = 50.0;
        let n = 6_000;
        let t: Vec<f64> = (0..n).map(|i| i as f64 / rate).collect();
        let push = |i: usize| [22.0, -25.0, 80.0, -21.0, 24.0, -60.0][(i / 60) % 6];
        let asked: Vec<f64> = (0..n)
            .map(|i| if i % 60 < 12 { push(i) } else { 0.0 })
            .collect();
        let mut gyro = vec![0.0; n];
        let mut seed = 1_u32;
        let (mut followed, mut drift) = (0.0, 0.0);
        for i in 1..n {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            drift = 0.95 * drift + 4.0 * (f64::from(seed >> 8) / f64::from(1 << 24) - 0.5);
            followed += (asked[i - 1] - followed) * 0.4;
            gyro[i] = followed + drift;
        }
        let step = StepResponse::within(&t, |i| asked[i], |i| gyro[i], 0..n, |_| false).unwrap();
        let end = step.answer.last().unwrap();
        assert!((end - 1.0).abs() < 0.1, "{end}");
        let (low, high) = step.spread.last().unwrap();
        assert!(low < end && end < high, "{low} {end} {high}");
        assert!(high - low > 0.1, "{low} {high}");
    }

    #[test]
    fn a_setpoint_the_gyro_does_not_follow_tells_nothing_of_the_answer() {
        // An autopilot against the wind for most of the flight, then the sticks
        let rate = 50.0;
        let n = 6_000;
        let t: Vec<f64> = (0..n).map(|i| i as f64 / rate).collect();
        let asked: Vec<f64> = (0..n)
            .map(|i| match i < 5_000 {
                true => 14.0 * (i as f64 * 0.9).sin(),
                false => [80.0, -60.0, 0.0][(i / 20) % 3],
            })
            .collect();
        let gyro: Vec<f64> = (0..n)
            .map(|i| match i < 5_000 {
                true => 6.0 * (i as f64 * 0.37).sin(),
                false => asked[i - 2],
            })
            .collect();
        let step = StepResponse::within(&t, |i| asked[i], |i| gyro[i], 0..n, |_| false).unwrap();
        let end = step.answer.last().unwrap();
        assert!((end - 1.0).abs() < 0.1, "{end}");
        let wind = StepResponse::within(&t, |i| asked[i], |i| gyro[i], 0..5_000, |_| false);
        assert_eq!(wind, None);
    }

    #[test]
    fn a_turn_held_and_the_ground_tell_nothing_of_the_answer() {
        let t: Vec<f64> = (0..2_000).map(|i| f64::from(i) / 100.0).collect();
        // A turn held at 90 degrees a second, that the gyro does or not
        let held = StepResponse::within(&t, |_| 90.0, |_| 90.0, 0..2_000, |_| false);
        assert_eq!(held, None);

        // A setpoint that moves the same all along, the aircraft on the ground for the first half
        use crate::{FlightData, FrameData, LogMeta, States, Values};
        let asked: Vec<f64> = (0..2_000)
            .map(|i| [80.0, -60.0, 0.0][(i / 30) % 3])
            .collect();
        let gyro: Vec<f64> = (0..2_000)
            .map(|i| if i < 500 { 0.0 } else { asked[i - 2] })
            .collect();
        let mut frames = FrameData {
            series: [
                (Channel::RateSetpoint(Angle::Roll), Values::F64(asked)),
                (Channel::Rate(Angle::Roll), Values::F64(gyro)),
            ]
            .into(),
            states: [(
                Channel::OnGround,
                States::from_frames(&t, t.iter().map(|&t| crate::StateValue::bool(t < 5.0))),
            )]
            .into(),
            t: t.clone(),
            ..FrameData::default()
        };
        let flight = Flight::new(FlightData::from_frames(LogMeta::default(), frames.clone()));
        let step = StepResponse::of(&flight, Angle::Roll, 0.0, 20.0).unwrap();
        let end = step.answer.last().unwrap();
        assert!((end - 1.0).abs() < 0.1, "{end}");
        assert_eq!(StepResponse::of(&flight, Angle::Roll, 0.0, 4.9), None);
        // Nothing tells the ground, as without a GPS nor a barometer: the gyro's answers do
        frames.states.clear();
        let flight = Flight::new(FlightData::from_frames(LogMeta::default(), frames));
        assert!(StepResponse::of(&flight, Angle::Roll, 0.0, 20.0).is_some());
    }

    #[test]
    fn a_gap_cuts_the_records_and_uneven_ones_are_told() {
        let t = [0.0, 0.1, 0.2, 0.3, 5.0, 5.1, 5.2];
        let signal = Signal::within(&t, |_| 1.0, 0..7, |i| i == 3).unwrap();
        assert_eq!(signal.stretches.len(), 2);
        assert!(signal.cut);
        assert!((signal.rate - 10.0).abs() < 1e-9);
        let uneven = [0.0, 0.1, 0.25, 0.3, 0.42, 0.5];
        let signal = Signal::within(&uneven, |_| 1.0, 0..6, |_| false).unwrap();
        assert!(signal.irregular);
    }

    /// A flight at 1 kHz whose throttle climbs from none to full in 20 s, the motors turning
    /// faster with it, the gyro shaking at their frequency and its D term the change of the
    /// gyro, three times smaller
    fn motors_flight() -> Flight {
        use crate::{FlightData, FrameData, LogMeta, MotorChannel, Stick, Term, Values};
        let rate = 1000.0;
        let n = 20_000;
        let t: Vec<f64> = (0..n).map(|i| i as f64 / rate).collect();
        let throttle: Vec<f64> = t.iter().map(|t| t / 10.0 - 1.0).collect();
        // From 100 Hz to 300 Hz
        let hertz = |t: f64| 100.0 + 10.0 * t;
        let mut phase = 0.0;
        let gyro: Vec<f64> = t
            .iter()
            .map(|&t| {
                phase += 2.0 * std::f64::consts::PI * hertz(t) / rate;
                10.0 * phase.sin()
            })
            .collect();
        let d: Vec<f64> = (0..n)
            .map(|i| match i {
                0 => 0.0,
                _ => (gyro[i] - gyro[i - 1]) * rate / 3.0,
            })
            .collect();
        let rpm: Vec<f64> = t.iter().map(|&t| hertz(t) * 60.0).collect();
        let series = [
            (Channel::Stick(Stick::Throttle), throttle),
            (Channel::Rate(Angle::Roll), gyro),
            (Channel::Pid(Term::D, Angle::Roll), d),
            (Channel::Motor(1, MotorChannel::Rpm), rpm),
        ]
        .into_iter()
        .map(|(channel, values)| (channel, Values::F64(values)))
        .collect();
        let frames = FrameData {
            t,
            series,
            ..FrameData::default()
        };
        Flight::new(FlightData::from_frames(LogMeta::default(), frames))
    }

    #[test]
    fn the_d_term_before_its_filters_is_the_gyros_change_in_the_scale_of_the_logged_one() {
        let flight = motors_flight();
        let before = d_term_before(&flight, Angle::Roll).unwrap();
        let logged = flight
            .values(Channel::Pid(crate::Term::D, Angle::Roll))
            .unwrap();
        // The gyro's change, a third of it: what the log has, the scale found in the low band
        // although the tone is above it most of the time
        for i in [5_000, 12_000, 18_000] {
            let (worked, logged) = (before[i], logged.get(i));
            assert!(
                (worked - logged).abs() < 0.2 * logged.abs().max(50.0),
                "{i}: {worked} against {logged}"
            );
        }
    }
}
