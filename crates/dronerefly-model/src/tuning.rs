//! What a pilot tunes with, worked out over a span of the flight from its tuning channels: the
//! noise of the gyro by frequency, the noise by throttle, and how the gyro follows a step of its
//! setpoint.
//!
//! - **The rate is the stream's own**: its records over their span, never what a header
//!   announces, so that each peak is at its frequency. The records are taken as evenly spaced
//!   between the gaps; where they aren't, [`Signal::irregular`] says so.
//! - **Only between the gaps**: a stretch is cut at a gap and at a missing value, and each is
//!   worked out alone.
//! - **The spectrum** is Welch's: segments of half a second, overlapping by three quarters,
//!   each under a Hann window, their power averaged, in decibels of (°/s)² per hertz.
//! - **The noise by throttle** cuts the span in pieces of 300 ms, each sixth of one apart, and
//!   puts the spectrum of each under the throttle it had on average.
//! - **The step response** comes from the setpoint and the gyro over windows of a second where
//!   the sticks moved, short of a flip: the gyro's answer to an impulse, found by Wiener's deconvolution, then
//!   summed into its answer to a step, averaged over the windows.

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::{Angle, Channel, FlightLog, Stick};

/// Intervals further apart than this share of the usual one make records irregular
const EVEN: f64 = 0.05;
/// The share of irregular intervals past which a span's records are told irregular
const IRREGULAR_SHARE: f64 = 0.01;
/// Seconds of a segment of the spectrum
const SEGMENT: f64 = 0.5;
/// Seconds of a piece of the noise by throttle, and how many steps of it one moves by
const PIECE: f64 = 0.3;
const PIECE_STEPS: usize = 6;
/// The bins of the throttle, from none to full
pub const THROTTLE_BINS: usize = 50;
/// The most bins between two measured ones that are filled in between them: 10 % of the
/// throttle; past it they stay empty, too far from what was measured
const FILLED: usize = 5;
/// Seconds of a window of the step response, and of the answer kept
const WINDOW: f64 = 1.0;
const ANSWER: f64 = 0.5;
/// Degrees a second the setpoint must reach in a window for its answer to count, and not pass:
/// in a flip the motors saturate, and the answer is no longer the controller's
const MOVED: f64 = 20.0;
const FLIP: f64 = 500.0;
/// The noise of Wiener's deconvolution, a share of the mean power of the setpoint
const NOISE: f64 = 0.01;
/// Hertz past which the deconvolution is smoothed out, without moving the answer in time: what
/// it finds there is noise more than answer
const SMOOTHED: f64 = 200.0;
/// The answers past this, or under its inverse, at their end are of a window that tells nothing
const SETTLED: f64 = 3.0;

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
    pub fn of(flight: &FlightLog, channel: Channel, from: f64, to: f64) -> Option<Signal> {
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

/// The noise by frequency at each throttle, from none to full
#[derive(Debug, Clone, PartialEq)]
pub struct ThrottleNoise {
    /// Hertz, from 0 to half the rate
    pub frequencies: Vec<f64>,
    /// Decibels of the amplitude, a row of `frequencies` for each of [`THROTTLE_BINS`]: NaN
    /// where the throttle never was, but between two bins it was in a few bins apart, where
    /// each row goes in a straight line from the one under to the one over
    pub noise: Vec<Vec<f64>>,
    /// The pieces of each bin, 0 in those filled in
    pub pieces: Vec<usize>,
}

/// Fills the rows between two measured ones at most [`FILLED`] apart, in a straight line
fn fill(noise: &mut [Vec<f64>], pieces: &[usize]) {
    let measured: Vec<usize> = (0..pieces.len()).filter(|&i| pieces[i] > 0).collect();
    for pair in measured.windows(2) {
        let (under, over) = (pair[0], pair[1]);
        let apart = over - under;
        if !(2..=FILLED + 1).contains(&apart) {
            continue;
        }
        for row in under + 1..over {
            let k = (row - under) as f64 / apart as f64;
            noise[row] = noise[under]
                .iter()
                .zip(&noise[over])
                .map(|(a, b)| a + (b - a) * k)
                .collect();
        }
    }
}

impl ThrottleNoise {
    /// The throttle the time shown went through, in percent: from the lowest bin measured to
    /// the top of the highest
    pub fn throttle_range(&self) -> Option<(f64, f64)> {
        let low = self.pieces.iter().position(|p| *p > 0)?;
        let high = self.pieces.iter().rposition(|p| *p > 0)?;
        let bin = 100.0 / THROTTLE_BINS as f64;
        Some((low as f64 * bin, (high + 1) as f64 * bin))
    }

    /// Of the gyro's `channels`, their power summed, beside the throttle stick: from -1 to 1
    pub fn of(
        flight: &FlightLog,
        channels: &[Channel],
        from: f64,
        to: f64,
    ) -> Option<ThrottleNoise> {
        let throttle_channel = Channel::Stick(Stick::Throttle);
        let first = *channels.first()?;
        let (timeline, _) = flight.sampled(first)?;
        let throttle = flight.series_on(throttle_channel, first)?;
        let start = timeline.t.partition_point(|&t| t < from);
        let end = timeline.t.partition_point(|&t| t <= to);
        let series: Vec<_> = channels
            .iter()
            .filter_map(|channel| flight.series_on(*channel, first))
            .collect();
        // Records where every channel and the throttle have a value
        let value = |i: usize| {
            let all = series.iter().all(|s| s.get(i).is_finite());
            if all && throttle.get(i).is_finite() {
                0.0
            } else {
                f64::NAN
            }
        };
        let gap = |i: usize| timeline.is_gap(i);
        let kept = Signal::within(&timeline.t, value, start..end, gap)?;
        let length = ((kept.rate * PIECE).round() as usize).max(16);
        let size = length.next_power_of_two();
        let window = hann(length);
        let gain: f64 = window.iter().sum();
        let fft = FftPlanner::new().plan_fft_forward(size);
        let bins = size / 2 + 1;
        let mut power = vec![vec![0.0; bins]; THROTTLE_BINS];
        let mut pieces = vec![0usize; THROTTLE_BINS];
        let mut buffer = vec![Complex::default(); size];
        let step = (length / PIECE_STEPS).max(1);
        // The stretches of the kept records, by their first time, back to indices
        for (t0, values) in &kept.stretches {
            let first = timeline.t.partition_point(|&t| t < *t0);
            for offset in (0..)
                .map(|k| k * step)
                .take_while(|o| o + length <= values.len())
            {
                let records = first + offset..first + offset + length;
                let level = records.clone().map(|i| throttle.get(i)).sum::<f64>() / length as f64;
                let bin =
                    (((level + 1.0) / 2.0 * THROTTLE_BINS as f64) as usize).min(THROTTLE_BINS - 1);
                for series in &series {
                    let values: Vec<f64> = records.clone().map(|i| series.get(i)).collect();
                    transform(&*fft, &values, &window, &mut buffer);
                    for (b, power) in power[bin].iter_mut().enumerate() {
                        *power += buffer[b].norm_sqr();
                    }
                }
                pieces[bin] += 1;
            }
        }
        if pieces.iter().all(|p| *p == 0) {
            return None;
        }
        let noise = power
            .into_iter()
            .zip(&pieces)
            .map(|(row, &count)| {
                row.into_iter()
                    .map(|p| match count {
                        0 => f64::NAN,
                        _ => 20.0 * ((p / count as f64).sqrt() * 2.0 / gain).max(1e-6).log10(),
                    })
                    .collect()
            })
            .collect();
        let mut noise: Vec<Vec<f64>> = noise;
        fill(&mut noise, &pieces);
        Some(ThrottleNoise {
            frequencies: frequencies(bins, size, kept.rate),
            noise,
            pieces,
        })
    }
}

/// How the gyro answers a step of its setpoint
#[derive(Debug, Clone, PartialEq)]
pub struct StepResponse {
    /// Seconds after the step
    pub t: Vec<f64>,
    /// The gyro over the setpoint: 1 where it follows
    pub answer: Vec<f64>,
    /// The windows averaged
    pub windows: usize,
}

impl StepResponse {
    /// Of an axis, over the windows from `from` to `to` where the setpoint moved
    pub fn of(flight: &FlightLog, axis: Angle, from: f64, to: f64) -> Option<StepResponse> {
        let setpoint = Channel::RateSetpoint(axis);
        let rate = Channel::Rate(axis);
        let (timeline, asked) = flight.sampled(setpoint)?;
        let gyro = flight.series_on(rate, setpoint)?;
        let start = timeline.t.partition_point(|&t| t < from);
        let end = timeline.t.partition_point(|&t| t <= to);
        StepResponse::within(
            &timeline.t,
            |i| asked.get(i),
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
        let mut sum = vec![0.0; kept];
        let mut windows = 0;
        let (mut x, mut y) = (
            vec![Complex::default(); size],
            vec![Complex::default(); size],
        );
        for (t0, values) in &input.stretches {
            let first = t.partition_point(|&t| t < *t0);
            let step = (length / 4).max(1);
            for offset in (0..)
                .map(|k| k * step)
                .take_while(|o| o + length <= values.len())
            {
                let asked = &values[offset..offset + length];
                let most = asked.iter().fold(0.0_f64, |most, v| most.max(v.abs()));
                if !(MOVED..FLIP).contains(&most) {
                    continue;
                }
                let answered: Vec<f64> = (first + offset..first + offset + length)
                    .map(&gyro)
                    .collect();
                transform(&*forward, asked, &window, &mut x);
                transform(&*forward, &answered, &window, &mut y);
                let power = x.iter().map(|c| c.norm_sqr()).sum::<f64>() / size as f64;
                let noise = NOISE * power;
                let cutoff = SMOOTHED.min(input.rate / 2.0);
                for (bin, (x, y)) in x.iter().zip(&mut y).enumerate() {
                    let frequency = bin.min(size - bin) as f64 * input.rate / size as f64;
                    let smooth = match frequency < cutoff {
                        true => 0.5 + 0.5 * (std::f64::consts::PI * frequency / cutoff).cos(),
                        false => 0.0,
                    };
                    *y = *y * x.conj() / (x.norm_sqr() + noise) * smooth;
                }
                inverse.process(&mut y);
                let mut total = 0.0;
                let answer: Vec<f64> = y[..kept]
                    .iter()
                    .map(|c| {
                        total += c.re / size as f64;
                        total
                    })
                    .collect();
                let end = answer[kept * 3 / 4..].iter().sum::<f64>() / (kept - kept * 3 / 4) as f64;
                if !(1.0 / SETTLED..SETTLED).contains(&end) {
                    continue;
                }
                for (sum, value) in sum.iter_mut().zip(answer) {
                    *sum += value;
                }
                windows += 1;
            }
        }
        if windows == 0 {
            return None;
        }
        Some(StepResponse {
            t: (0..kept).map(|i| i as f64 / input.rate).collect(),
            answer: sum.into_iter().map(|v| v / windows as f64).collect(),
            windows,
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

/// Points of a segment of `seconds` at `rate`, a power of two
fn segment_size(rate: f64, seconds: f64) -> usize {
    ((rate * seconds).round() as usize)
        .next_power_of_two()
        .max(16)
}

fn hann(length: usize) -> Vec<f64> {
    let n = length as f64;
    (0..length)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n).cos())
        .collect()
}

fn frequencies(bins: usize, size: usize, rate: f64) -> Vec<f64> {
    (0..bins)
        .map(|bin| bin as f64 * rate / size as f64)
        .collect()
}

/// The transform of `values` under `window`, less their mean, padded with zeros to its size
fn transform(fft: &dyn Fft<f64>, values: &[f64], window: &[f64], buffer: &mut [Complex<f64>]) {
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

    #[test]
    fn the_rows_between_two_near_throttles_are_filled_and_far_ones_left_empty() {
        let mut noise = vec![vec![f64::NAN; 2]; 12];
        let mut pieces = vec![0; 12];
        for (row, value) in [(0, 0.0), (4, 40.0), (11, 0.0)] {
            noise[row] = vec![value, -value];
            pieces[row] = 1;
        }
        fill(&mut noise, &pieces);
        // 4 apart: in a straight line
        assert_eq!(noise[1], vec![10.0, -10.0]);
        assert_eq!(noise[3], vec![30.0, -30.0]);
        // 7 apart: too far
        assert!(noise[5..11].iter().flatten().all(|v| v.is_nan()));
        let measured = ThrottleNoise {
            frequencies: vec![0.0, 1.0],
            noise,
            pieces,
        };
        // 12 bins of 2 % each up to the 12th's top
        assert_eq!(measured.throttle_range(), Some((0.0, 24.0)));
    }
}
