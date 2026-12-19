//! The safety budget: a flight in memory holds this many sampled values at most. Past it, the
//! fastest sampled streams keep one record in two, again and again, until it fits: whole records,
//! never means, so that every value kept was recorded. Only extreme logs reach it: half an hour of
//! a flight controller logging at 2 kHz.

use crate::{Stream, StreamData};

/// Sampled values at most: a channel's value of each record, missing ones included
#[cfg(not(any(target_arch = "wasm32", target_os = "ios", target_os = "android")))]
pub const BUDGET: usize = 20_000_000;
/// Half as many on the web and on phones
#[cfg(any(target_arch = "wasm32", target_os = "ios", target_os = "android"))]
pub const BUDGET: usize = 10_000_000;

/// The sampled values of the streams
pub(crate) fn values(streams: &[Stream]) -> usize {
    streams
        .iter()
        .filter_map(|stream| Some(stream.len() * stream.series()?.len()))
        .sum()
}

/// Thins the fastest sampled streams until they fit in `budget`, and marks each thinned with
/// the rate of its log
pub(crate) fn thin(streams: &mut [Stream], budget: usize) {
    while values(streams) > budget {
        let fastest = streams
            .iter()
            .enumerate()
            .filter(|(_, stream)| stream.series().is_some_and(|s| !s.is_empty()))
            .filter(|(_, stream)| stream.len() > 1)
            .filter_map(|(i, stream)| Some((i, usual_rate(stream.t())?)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, rate)) = fastest else {
            return;
        };
        let stream = &mut streams[i];
        stream.original_rate.get_or_insert(rate);
        let StreamData::Sampled { timeline, series } = &stream.data else {
            return;
        };
        let t = timeline.t.iter().copied().step_by(2).collect();
        let series = series
            .iter()
            .map(|(&channel, values)| (channel, values.every_other()))
            .collect();
        let original_rate = stream.original_rate;
        *stream = Stream {
            original_rate,
            ..Stream::sampled(std::mem::take(&mut stream.name), t, series)
        };
    }
}

/// The usual records a second of times: over the median interval between them
pub(crate) fn usual_rate(t: &[f64]) -> Option<f64> {
    let mut intervals: Vec<f64> = t
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|d| *d > 0.0)
        .collect();
    intervals.sort_by(f64::total_cmp);
    let usual = *intervals.get(intervals.len() / 2)?;
    Some(1.0 / usual)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::{Angle, Channel, Series};

    #[test]
    fn the_fastest_stream_keeps_one_record_in_two_until_it_fits() {
        let fast: Vec<f64> = (0..1000).map(|i| f64::from(i) / 1000.0).collect();
        let slow: Vec<f64> = (0..10).map(|i| f64::from(i) / 10.0).collect();
        let roll = Channel::Attitude(Angle::Roll);
        let mut streams = vec![
            Stream::sampled(
                "main",
                fast.clone(),
                BTreeMap::from([(roll, Series::F32(fast.iter().map(|&t| t as f32).collect()))]),
            ),
            Stream::sampled(
                "gps",
                slow.clone(),
                BTreeMap::from([(Channel::Latitude, Series::F64(slow.clone()))]),
            ),
        ];
        thin(&mut streams, 300);
        // 1000, 500, then 250 records: whole records, as recorded
        assert_eq!(streams[0].len(), 250);
        assert_eq!(
            streams[0].series().unwrap()[&roll].get(1),
            f64::from(0.004_f32)
        );
        assert_eq!(streams[0].original_rate.map(f64::round), Some(1000.0));
        // The slow one untouched
        assert_eq!(streams[1].len(), 10);
        assert_eq!(streams[1].original_rate, None);
    }
}
