//! The spectrum analyser: the frequencies in any sampled channel over a span of the flight.
//!
//! - **Frequency** is the amplitude by frequency, in the channel's unit: Welch's average of
//!   segments as long as the longest stretch allows, up to 2¹⁷ records, overlapping by half.
//! - **Power spectral density** is Welch's, in decibels of (unit)² per hertz: segments of 2ⁿ
//!   records, overlapping by three quarters, the power of both sides in one.
//! - **Versus the throttle, the motors' speed or the time**: pieces of 300 ms, a sixth of one
//!   apart, each under the throttle it had on average, each motor's frequency, or the time of
//!   its middle, in [`VERSUS_ROWS`] rows (over time, fewer when the span has fewer pieces). The
//!   amplitudes are averaged, the powers averaged before they are made decibels. The map can be
//!   of values worked out rather than logged, as the D term before its filters.
//! - **Error versus setpoint**: how far the gyro is from the rate asked for, on average, at each
//!   degree a second asked for.
//!
//! Every analysis keeps to the stretches between the gaps and the missing values, at the rate of
//! the records over them, and works without its mean. The window is Hann's, or none.

use std::ops::Range;

use rustfft::num_complex::Complex;
use rustfft::FftPlanner;

use crate::tuning::{frequencies, hann, transform};
use crate::{Angle, Channel, FlightLog, MotorChannel, Stick, Timeline};

/// Rows of the maps versus the throttle, the motors' speed or the time
pub const VERSUS_ROWS: usize = 100;
/// Seconds of a piece of the maps
const PIECE: f64 = 0.3;
/// Pieces start this fraction of one apart
const PIECE_STEPS: usize = 6;
/// The longest segment of the amplitude by frequency
const LONGEST: usize = 1 << 17;
/// The shortest segment of any
const SHORTEST: usize = 16;
/// The room left over the fastest motor, as a share of the range
const RPM_MARGIN: f64 = 0.02;
/// The segments of the power spectral density, as a power of two, by default and at least
pub const DENSITY_SEGMENT: u32 = 9;
pub const DENSITY_SEGMENT_MIN: u32 = 6;

/// The records of a channel over a span, in stretches without a gap or a missing value
#[derive(Debug, Clone)]
pub struct Records {
    /// One per record of the channel's stream, NaN where it has none
    pub values: Vec<f64>,
    /// The stretches, as indices of `values`
    pub stretches: Vec<Range<usize>>,
    /// Records a second over the stretches
    pub rate: f64,
}

impl Records {
    /// The records of a sampled channel from `from` to `to`: none without two in a row
    pub fn of(flight: &FlightLog, channel: Channel, from: f64, to: f64) -> Option<Records> {
        let (timeline, series) = flight.sampled(channel)?;
        let values = (0..timeline.len()).map(|i| series.get(i)).collect();
        Records::within(timeline, values, from, to)
    }

    /// Values worked out one per record of the stream of `beside`, from `from` to `to`: none
    /// without two in a row, or as many values as records
    pub fn of_values(
        flight: &FlightLog,
        beside: Channel,
        values: Vec<f64>,
        from: f64,
        to: f64,
    ) -> Option<Records> {
        let (timeline, _) = flight.sampled(beside)?;
        (values.len() == timeline.len()).then_some(())?;
        Records::within(timeline, values, from, to)
    }

    fn within(timeline: &Timeline, values: Vec<f64>, from: f64, to: f64) -> Option<Records> {
        let t = &timeline.t;
        let start = t.partition_point(|&at| at < from);
        let end = t.partition_point(|&at| at <= to);
        let mut stretches = Vec::new();
        let mut open: Option<usize> = None;
        for (i, value) in values.iter().enumerate().take(end).skip(start) {
            if !value.is_finite() {
                if let Some(first) = open.take() {
                    stretches.push(first..i);
                }
                continue;
            }
            open.get_or_insert(i);
            if i + 1 < end && timeline.is_gap(i) {
                stretches.push(open.take().expect("open")..i + 1);
            }
        }
        if let Some(first) = open {
            stretches.push(first..end);
        }
        stretches.retain(|stretch| stretch.len() > 1);
        let (count, span) = stretches.iter().fold((0usize, 0.0), |(n, s), stretch| {
            (
                n + stretch.len() - 1,
                s + t[stretch.end - 1] - t[stretch.start],
            )
        });
        (count > 0 && span > 0.0).then(|| Records {
            values,
            stretches,
            rate: count as f64 / span,
        })
    }

    /// Records in all
    pub fn len(&self) -> usize {
        self.stretches.iter().map(Range::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.stretches.is_empty()
    }

    fn longest(&self) -> usize {
        self.stretches.iter().map(Range::len).max().unwrap_or(0)
    }

    /// The segments of `size` records each `hop` apart, within the stretches
    fn segments(&self, size: usize, hop: usize) -> impl Iterator<Item = Range<usize>> + '_ {
        self.stretches.iter().flat_map(move |stretch| {
            (0..)
                .map(move |k| stretch.start + k * hop)
                .take_while(move |start| start + size <= stretch.end)
                .map(move |start| start..start + size)
        })
    }
}

/// The window over a segment
fn window(size: usize, hann_window: bool) -> Vec<f64> {
    match hann_window {
        true => hann(size),
        false => vec![1.0; size],
    }
}

/// A spectrum: one value by frequency
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    /// Hertz, from 0 to half the rate
    pub frequencies: Vec<f64>,
    /// The amplitude in the channel's unit, or the decibels of the density
    pub values: Vec<f64>,
    /// The segments averaged
    pub segments: usize,
    /// Records in a segment
    pub size: usize,
    /// Records a second
    pub rate: f64,
}

impl Curve {
    /// The amplitude by frequency of `records`
    pub fn amplitude(records: &Records, hann_window: bool) -> Option<Curve> {
        let longest = records.longest();
        if longest < SHORTEST {
            return None;
        }
        // The longest power of two the longest stretch holds
        let size = (1usize << (usize::BITS - 1 - longest.leading_zeros())).min(LONGEST);
        let window = window(size, hann_window);
        let gain: f64 = window.iter().sum();
        let (power, segments) = average(records, size, size / 2, &window)?;
        let values = (power.iter().enumerate())
            .map(|(bin, p)| {
                let both = if bin == 0 || bin == size / 2 {
                    1.0
                } else {
                    2.0
                };
                p.sqrt() * both / gain
            })
            .collect();
        Some(Curve {
            frequencies: frequencies(size / 2 + 1, size, records.rate),
            values,
            segments,
            size,
            rate: records.rate,
        })
    }

    /// The power spectral density of `records`, in segments of 2^`power` records, fewer when
    /// no stretch holds that many
    pub fn density(records: &Records, power: u32, hann_window: bool) -> Option<Curve> {
        let longest = records.longest();
        if longest < SHORTEST {
            return None;
        }
        let held = 1usize << (usize::BITS - 1 - longest.leading_zeros());
        let size = (1usize << power.max(DENSITY_SEGMENT_MIN)).min(held);
        let window = window(size, hann_window);
        let weight: f64 = window.iter().map(|w| w * w).sum();
        let (power, segments) = average(records, size, (size / 4).max(1), &window)?;
        let scale = 1.0 / (records.rate * weight);
        let values = (power.iter().enumerate())
            .map(|(bin, p)| {
                let both = if bin == 0 || bin == size / 2 {
                    1.0
                } else {
                    2.0
                };
                decibels(p * scale * both)
            })
            .collect();
        Some(Curve {
            frequencies: frequencies(size / 2 + 1, size, records.rate),
            values,
            segments,
            size,
            rate: records.rate,
        })
    }

    /// The highest peak from `above` hertz, higher than the frequencies on each side of it: its
    /// frequency and value. None where the curve only falls.
    pub fn peak(&self, above: f64) -> Option<(f64, f64)> {
        let values = &self.values;
        (1..values.len().saturating_sub(1))
            .filter(|&k| self.frequencies[k] >= above && values[k].is_finite())
            .filter(|&k| values[k] > values[k - 1] && values[k] >= values[k + 1])
            .max_by(|&a, &b| values[a].total_cmp(&values[b]))
            .map(|k| (self.frequencies[k], values[k]))
    }

    /// Its value at a frequency, from the nearest bin
    pub fn at(&self, frequency: f64) -> Option<f64> {
        let step = self.frequencies.get(1)? - self.frequencies[0];
        let bin = (frequency / step).round();
        (bin >= 0.0).then(|| self.values.get(bin as usize).copied())?
    }
}

/// Decibels of a power, from 10⁻¹² up
fn decibels(power: f64) -> f64 {
    10.0 * power.max(1e-12).log10()
}

/// The power by frequency of the segments of `size` records `hop` apart, on average, and the
/// segments: none without one
fn average(
    records: &Records,
    size: usize,
    hop: usize,
    window: &[f64],
) -> Option<(Vec<f64>, usize)> {
    let fft = FftPlanner::new().plan_fft_forward(size);
    let mut buffer = vec![Complex::default(); size];
    let mut power = vec![0.0; size / 2 + 1];
    let mut segments = 0;
    for segment in records.segments(size, hop) {
        transform(&*fft, &records.values[segment], window, &mut buffer);
        for (bin, power) in power.iter_mut().enumerate() {
            *power += buffer[bin].norm_sqr();
        }
        segments += 1;
    }
    if segments == 0 {
        return None;
    }
    power.iter_mut().for_each(|p| *p /= segments as f64);
    Some((power, segments))
}

/// What the rows of a map are
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Versus {
    /// The throttle, in percent
    Throttle,
    /// Each motor's frequency, in hertz
    Rpm,
    /// The time of the middle of each piece, in seconds of the flight
    Time,
}

/// What the cells of a map are
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Measure {
    /// The amplitude, in the channel's unit
    Amplitude,
    /// The density of the power, in decibels of (unit)² per hertz
    Density,
}

/// A channel's spectrum in each row of the throttle, the motors' frequency or the time
#[derive(Debug, Clone, PartialEq)]
pub struct VersusMap {
    pub versus: Versus,
    pub measure: Measure,
    /// Hertz, from 0 to half the rate
    pub frequencies: Vec<f64>,
    /// Rows from `low` up, a value by frequency each: NaN in a row no piece is in.
    /// [`VERSUS_ROWS`] of them, fewer over a short time.
    pub rows: Vec<Vec<f64>>,
    /// The pieces in each row: with the motors' speed, one for each motor in it
    pub pieces: Vec<usize>,
    /// The throttle in each row on average, from 0 to 1: NaN without it, or in a row no piece
    /// is in
    pub throttle: Vec<f64>,
    /// Hertz the motors turn at in each row, on average over them: NaN without their speed, or
    /// in a row no piece is in
    pub motors: Vec<f64>,
    /// The bottom of the first row and the top of the last: percent, hertz, or seconds
    pub low: f64,
    pub high: f64,
    /// Records a second
    pub rate: f64,
}

impl VersusMap {
    /// Of a channel from `from` to `to`: none without the throttle or the motors' speed beside
    /// it, or a piece
    pub fn of(
        flight: &FlightLog,
        channel: Channel,
        (from, to): (f64, f64),
        versus: Versus,
        measure: Measure,
        hann_window: bool,
    ) -> Option<VersusMap> {
        let records = Records::of(flight, channel, from, to)?;
        VersusMap::of_records(flight, channel, &records, versus, measure, hann_window)
    }

    /// Of records one per record of the stream of `beside`, as [`Records::of_values`] gives
    /// them
    pub fn of_records(
        flight: &FlightLog,
        beside: Channel,
        records: &Records,
        versus: Versus,
        measure: Measure,
        hann_window: bool,
    ) -> Option<VersusMap> {
        let (timeline, _) = flight.sampled(beside)?;
        let n = records.values.len();
        if timeline.len() != n {
            return None;
        }
        let throttle: Option<Vec<f64>> = flight
            .series_on(Channel::Stick(Stick::Throttle), beside)
            .map(|stick| (0..n).map(|i| (stick.get(i) + 1.0) / 2.0).collect());
        let speeds: Vec<Vec<f64>> = (1..=8)
            .filter_map(|motor| flight.series_on(Channel::Motor(motor, MotorChannel::Rpm), beside))
            .map(|rpm| (0..n).map(|i| rpm.get(i) / 60.0).collect())
            .collect();
        // The motors on average at each record, those that turn
        let motors: Option<Vec<f64>> = (!speeds.is_empty()).then(|| {
            (0..n)
                .map(|i| {
                    let (sum, k) = (speeds.iter().map(|m| m[i]))
                        .filter(|v| v.is_finite() && *v > 0.0)
                        .fold((0.0, 0usize), |(s, k), v| (s + v, k + 1));
                    if k > 0 {
                        sum / k as f64
                    } else {
                        f64::NAN
                    }
                })
                .collect()
        });
        let length = ((records.rate * PIECE).round() as usize).max(SHORTEST);
        let hop = (length / PIECE_STEPS).max(1);
        let size = length.next_power_of_two();
        let pieces: Vec<Range<usize>> = records.segments(length, hop).collect();
        let mean = |values: &[f64], piece: &Range<usize>| {
            let (sum, n) = values[piece.clone()]
                .iter()
                .filter(|v| v.is_finite())
                .fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
            if n > 0 {
                sum / n as f64
            } else {
                f64::NAN
            }
        };
        // Each piece's rows' values: its throttle, each motor's frequency, or the time of its
        // middle
        let levels: Vec<Vec<f64>> = (pieces.iter())
            .map(|piece| match versus {
                Versus::Throttle => {
                    let throttle = throttle.as_deref().map_or(f64::NAN, |t| mean(t, piece));
                    vec![throttle * 100.0]
                }
                Versus::Rpm => speeds.iter().map(|rpm| mean(rpm, piece)).collect(),
                Versus::Time => vec![timeline.t[piece.start + piece.len() / 2]],
            })
            .collect();
        let seen = levels.iter().flatten().filter(|v| v.is_finite());
        let (least, most) = seen.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, m), v| {
            (l.min(*v), m.max(*v))
        });
        if !least.is_finite() {
            return None;
        }
        let (low, high) = match versus {
            Versus::Throttle => (least.min(0.0), most.max(100.0)),
            Versus::Rpm => (0.0, most * (1.0 + RPM_MARGIN)),
            // From the first piece's middle to the last's, half a hop over each: a piece's
            // middle is never within half of one of the span's ends
            Versus::Time => {
                let half = hop as f64 / records.rate / 2.0;
                (least - half, most + half)
            }
        };
        if high <= low {
            return None;
        }
        // Over a short time, a row for each piece at most, that none is left empty between two
        let count = match versus {
            Versus::Time => pieces.len().clamp(2, VERSUS_ROWS),
            _ => VERSUS_ROWS,
        };
        let window = window(length, hann_window);
        let gain: f64 = window.iter().sum();
        let weight: f64 = window.iter().map(|w| w * w).sum();
        let fft = FftPlanner::new().plan_fft_forward(size);
        let mut buffer = vec![Complex::default(); size];
        let bins = size / 2 + 1;
        let mut sums = vec![vec![0.0; bins]; count];
        let mut counts = vec![0usize; count];
        // The throttle and the motors of each row, summed with how many
        let mut throttles = vec![(0.0, 0usize); count];
        let mut hertz = vec![(0.0, 0usize); count];
        for (piece, levels) in pieces.iter().zip(&levels) {
            transform(&*fft, &records.values[piece.clone()], &window, &mut buffer);
            let piece_throttle = throttle.as_deref().map_or(f64::NAN, |t| mean(t, piece));
            let piece_motors = motors.as_deref().map_or(f64::NAN, |m| mean(m, piece));
            for level in levels.iter().filter(|v| v.is_finite()) {
                let row = ((level - low) / (high - low) * count as f64).max(0.0) as usize;
                let row = row.min(count - 1);
                for (bin, sum) in sums[row].iter_mut().enumerate() {
                    let power = buffer[bin].norm_sqr();
                    *sum += match measure {
                        Measure::Amplitude => power.sqrt(),
                        Measure::Density => power,
                    };
                }
                counts[row] += 1;
                if piece_throttle.is_finite() {
                    throttles[row].0 += piece_throttle;
                    throttles[row].1 += 1;
                }
                if piece_motors.is_finite() {
                    hertz[row].0 += piece_motors;
                    hertz[row].1 += 1;
                }
            }
        }
        if counts.iter().all(|n| *n == 0) {
            return None;
        }
        let rows = (sums.into_iter().zip(&counts))
            .map(|(row, &count)| {
                (row.into_iter().enumerate())
                    .map(|(bin, sum)| {
                        if count == 0 {
                            return f64::NAN;
                        }
                        let mean = sum / count as f64;
                        let both = if bin == 0 || bin == size / 2 {
                            1.0
                        } else {
                            2.0
                        };
                        match measure {
                            Measure::Amplitude => mean * both / gain,
                            Measure::Density => decibels(mean * both / (records.rate * weight)),
                        }
                    })
                    .collect()
            })
            .collect();
        let average = |sums: Vec<(f64, usize)>| -> Vec<f64> {
            (sums.into_iter())
                .map(|(sum, n)| if n > 0 { sum / n as f64 } else { f64::NAN })
                .collect()
        };
        Some(VersusMap {
            versus,
            measure,
            frequencies: frequencies(bins, size, records.rate),
            rows,
            pieces: counts,
            throttle: average(throttles),
            motors: average(hertz),
            low,
            high,
            rate: records.rate,
        })
    }

    /// The row a value of the throttle, a motor's frequency or the time is in
    pub fn row_of(&self, level: f64) -> usize {
        let count = self.rows.len();
        let row = (level - self.low) / (self.high - self.low) * count as f64;
        (row.max(0.0) as usize).min(count.saturating_sub(1))
    }
}

/// How far the gyro is from the rate asked for, at each degree a second asked for
#[derive(Debug, Clone, PartialEq)]
pub struct ErrorBySetpoint {
    /// Degrees a second off, on average, for each degree a second asked for either way from 0:
    /// NaN where none was asked for
    pub error: Vec<f64>,
    /// Records in each
    pub records: Vec<usize>,
}

impl ErrorBySetpoint {
    /// Of an axis from `from` to `to`: none without its gyro and its setpoint
    pub fn of(flight: &FlightLog, axis: Angle, (from, to): (f64, f64)) -> Option<ErrorBySetpoint> {
        let gyro = Channel::Rate(axis);
        let records = Records::of(flight, gyro, from, to)?;
        let setpoint = flight.series_on(Channel::RateSetpoint(axis), gyro)?;
        let mut sums: Vec<f64> = Vec::new();
        let mut counts: Vec<usize> = Vec::new();
        for i in records.stretches.iter().flat_map(Clone::clone) {
            let asked = setpoint.get(i);
            if !asked.is_finite() {
                continue;
            }
            let bin = asked.abs().floor() as usize;
            if bin >= sums.len() {
                sums.resize(bin + 1, 0.0);
                counts.resize(bin + 1, 0);
            }
            sums[bin] += (asked - records.values[i]).abs();
            counts[bin] += 1;
        }
        if counts.iter().all(|n| *n == 0) {
            return None;
        }
        let error = (sums.iter().zip(&counts))
            .map(|(sum, &n)| if n > 0 { sum / n as f64 } else { f64::NAN })
            .collect();
        Some(ErrorBySetpoint {
            error,
            records: counts,
        })
    }

    /// The error on average over each of `groups` equal parts of the setpoints up to `top`, the
    /// degrees a second with records weighing the same
    pub fn groups(&self, top: f64, groups: usize) -> Vec<f64> {
        let width = top / groups as f64;
        (0..groups)
            .map(|g| {
                let range = (g as f64 * width) as usize..((g + 1) as f64 * width) as usize;
                let (sum, n) = (self.error.get(range.clone()).unwrap_or(&[]).iter())
                    .filter(|v| v.is_finite())
                    .fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
                if n > 0 {
                    sum / n as f64
                } else {
                    f64::NAN
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FlightData, Frames, LogMeta, Series};

    /// A flight at 1 kHz over 20 s: the throttle climbing from none to full, the motors from
    /// 100 to 300 Hz, the gyro shaking at their frequency with an amplitude of 10 °/s, and the
    /// setpoint twice the gyro's slow part
    fn flight() -> FlightLog {
        let rate = 1000.0;
        let n = 20_000;
        let t: Vec<f64> = (0..n).map(|i| i as f64 / rate).collect();
        let hertz = |t: f64| 100.0 + 10.0 * t;
        let mut phase = 0.0;
        let gyro: Vec<f64> = t
            .iter()
            .map(|&t| {
                phase += 2.0 * std::f64::consts::PI * hertz(t) / rate;
                10.0 * phase.sin() + t
            })
            .collect();
        let setpoint: Vec<f64> = t.iter().map(|t| 2.0 * t).collect();
        let series = [
            (
                Channel::Stick(Stick::Throttle),
                t.iter().map(|t| t / 10.0 - 1.0).collect(),
            ),
            (Channel::Rate(Angle::Roll), gyro),
            (Channel::RateSetpoint(Angle::Roll), setpoint),
            (
                Channel::Motor(1, MotorChannel::Rpm),
                t.iter().map(|&t| hertz(t) * 60.0).collect(),
            ),
        ]
        .into_iter()
        .map(|(channel, values)| (channel, Series::F64(values)))
        .collect();
        let frames = Frames {
            t,
            series,
            ..Frames::default()
        };
        FlightLog::new(FlightData::from_frames(LogMeta::default(), frames))
    }

    #[test]
    fn a_tone_has_its_amplitude_at_its_frequency_and_its_power_in_its_density() {
        let rate = 1000.0;
        let n = 8192;
        let t: Vec<f64> = (0..n).map(|i| i as f64 / rate).collect();
        let tone: Vec<f64> = t
            .iter()
            .map(|t| 4.0 * (2.0 * std::f64::consts::PI * 125.0 * t).sin())
            .collect();
        let frames = Frames {
            t,
            series: [(Channel::Rate(Angle::Roll), Series::F64(tone))].into(),
            ..Frames::default()
        };
        let flight = FlightLog::new(FlightData::from_frames(LogMeta::default(), frames));
        let records = Records::of(&flight, Channel::Rate(Angle::Roll), 0.0, 10.0).unwrap();
        assert!((records.rate - 1000.0).abs() < 1e-6);
        let amplitude = Curve::amplitude(&records, true).unwrap();
        let (at, peak) = amplitude.peak(10.0).unwrap();
        assert!((at - 125.0).abs() < 0.2, "{at}");
        assert!((peak - 4.0).abs() < 0.05, "{peak}");
        // The density summed over the frequencies is the power: 4²/2
        for hann_window in [true, false] {
            let density = Curve::density(&records, 9, hann_window).unwrap();
            assert_eq!(density.size, 512);
            let step = density.frequencies[1];
            let total: f64 = density
                .values
                .iter()
                .map(|v| 10f64.powf(v / 10.0) * step)
                .sum();
            assert!((total - 8.0).abs() < 0.2, "{hann_window}: {total}");
        }
    }

    #[test]
    fn the_maps_put_the_noise_under_the_throttle_and_the_motors_it_had() {
        let flight = flight();
        let channel = Channel::Rate(Angle::Roll);
        let map = VersusMap::of(
            &flight,
            channel,
            (0.0, 20.0),
            Versus::Throttle,
            Measure::Amplitude,
            true,
        )
        .unwrap();
        assert_eq!((map.low, map.high), (0.0, 100.0));
        // Half throttle at 10 s, the motors at 200 Hz
        let row = &map.rows[map.row_of(50.0)];
        let loudest = (0..row.len())
            .max_by(|a, b| row[*a].total_cmp(&row[*b]))
            .unwrap();
        assert!((map.frequencies[loudest] - 200.0).abs() < 6.0);
        assert!((row[loudest] - 10.0).abs() < 2.0, "{}", row[loudest]);
        let map = VersusMap::of(
            &flight,
            channel,
            (0.0, 20.0),
            Versus::Rpm,
            Measure::Density,
            true,
        )
        .unwrap();
        // Up to the fastest motor and a little more
        assert!((map.high - 300.0 * 1.02).abs() < 2.0, "{}", map.high);
        // The noise is on the diagonal: at the motors' frequency
        for hz in [150.0, 250.0] {
            let row = &map.rows[map.row_of(hz)];
            let loudest = (0..row.len())
                .max_by(|a, b| row[*a].total_cmp(&row[*b]))
                .unwrap();
            assert!((map.frequencies[loudest] - hz).abs() < 8.0, "{hz}");
        }
    }

    #[test]
    fn the_map_over_time_follows_the_noise_as_it_climbs_and_keeps_the_throttle_and_motors() {
        let flight = flight();
        let channel = Channel::Rate(Angle::Roll);
        let map = VersusMap::of(
            &flight,
            channel,
            (2.0, 18.0),
            Versus::Time,
            Measure::Amplitude,
            true,
        )
        .unwrap();
        assert_eq!(map.rows.len(), VERSUS_ROWS);
        assert!((map.low - 2.15).abs() < 0.05 && (map.high - 17.85).abs() < 0.05);
        // At 5 s the motors are at 150 Hz, at 15 s at 250 Hz: the noise with them
        for (at, hz) in [(5.0, 150.0), (15.0, 250.0)] {
            let r = map.row_of(at);
            let row = &map.rows[r];
            let loudest = (0..row.len())
                .max_by(|a, b| row[*a].total_cmp(&row[*b]))
                .unwrap();
            assert!((map.frequencies[loudest] - hz).abs() < 8.0, "{at}");
            assert!((map.motors[r] - hz).abs() < 2.0, "{}", map.motors[r]);
            assert!(
                (map.throttle[r] - at / 20.0).abs() < 0.02,
                "{}",
                map.throttle[r]
            );
        }
        // Over half a second, a row for each piece
        let short = VersusMap::of(
            &flight,
            channel,
            (5.0, 5.5),
            Versus::Time,
            Measure::Amplitude,
            true,
        )
        .unwrap();
        assert!(short.rows.len() < VERSUS_ROWS);
        assert!(short.pieces.iter().all(|n| *n > 0), "{:?}", short.pieces);
    }

    #[test]
    fn values_worked_out_beside_a_channel_are_mapped_as_its_own() {
        let flight = flight();
        let channel = Channel::Rate(Angle::Roll);
        let (timeline, series) = flight.sampled(channel).unwrap();
        // Twice the gyro: twice its amplitude
        let doubled: Vec<f64> = (0..timeline.len()).map(|i| 2.0 * series.get(i)).collect();
        let records = Records::of_values(&flight, channel, doubled, 0.0, 20.0).unwrap();
        let map = VersusMap::of_records(
            &flight,
            channel,
            &records,
            Versus::Throttle,
            Measure::Amplitude,
            true,
        )
        .unwrap();
        let row = &map.rows[map.row_of(50.0)];
        let loudest = row.iter().copied().fold(0.0f64, f64::max);
        assert!((loudest - 20.0).abs() < 4.0, "{loudest}");
        assert!(Records::of_values(&flight, channel, vec![0.0; 3], 0.0, 20.0).is_none());
    }

    #[test]
    fn the_error_is_counted_at_the_rate_asked_for() {
        let flight = flight();
        let error = ErrorBySetpoint::of(&flight, Angle::Roll, (0.0, 20.0)).unwrap();
        // Asked 2t, the gyro t and its shaking: t off, plus 10·2/π on average
        let shaking = 20.0 / std::f64::consts::PI;
        for asked in [10usize, 30] {
            let off = error.error[asked];
            let expected = asked as f64 / 2.0 + 0.25;
            assert!((off - expected).abs() < shaking + 1.0, "{asked}: {off}");
        }
        assert_eq!(error.error.len(), 40);
        let groups = error.groups(40.0, 4);
        assert!(groups[3] > groups[0]);
    }
}
