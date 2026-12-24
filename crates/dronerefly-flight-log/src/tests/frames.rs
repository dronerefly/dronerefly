//! The rows and the series of a real flight

use super::*;

fn message(result: Result<Frames, OptionsError>) -> String {
    let error = Error::from(result.unwrap_err());
    assert_eq!(error.code, ErrorCode::InvalidOptions);
    error.message
}

#[test]
fn rows_are_at_any_rate_on_the_times_of_the_flight() {
    let flight = spark();
    let end = flight.summary.duration;
    let (height, mode, wind) = (
        Channel::HeightAboveTakeoff,
        Channel::FlightMode,
        Channel::WindSpeed,
    );
    for rate in [0.1, 1.0, 5.0] {
        let options = FramesOptions {
            rate: Some(rate),
            channels: Some(vec![height, mode, wind]),
            ..FramesOptions::default()
        };
        let frames = flight.frames(&options).unwrap();
        assert_eq!(frames.len(), (end * rate).floor() as usize + 1);
        // The very values of the flight then
        for frame in frames.iter() {
            let value = flight.value_at(height, frame.t());
            assert_eq!(frame.number(height), value.filter(|v| !v.is_nan()));
            let state = flight.state_at(mode, frame.t());
            assert_eq!(frame.state(mode), state.map(|state| state.label.as_str()));
            // One the log doesn't have is there, without values
            assert_eq!(frame.number(wind), None);
        }
        assert!(frames.column(wind).is_some());
    }
}

#[test]
fn a_part_of_the_flight_and_its_records_as_they_are() {
    let flight = spark();
    let part = FramesOptions {
        rate: Some(2.0),
        from: Some(10.2),
        to: Some(12.0),
        ..FramesOptions::default()
    };
    assert_eq!(flight.frames(&part).unwrap().t, [10.5, 11.0, 11.5, 12.0]);
    let stream = flight.stream(Channel::HeightAboveTakeoff).unwrap();
    let options = FramesOptions {
        stream: Some(stream.name.clone()),
        ..FramesOptions::default()
    };
    assert_eq!(flight.frames(&options).unwrap().t, stream.t());
}

#[test]
fn a_thinned_series_keeps_its_peak() {
    let flight = spark();
    let read = |points| {
        let options = SeriesOptions {
            points,
            ..SeriesOptions::default()
        };
        flight.series(Channel::HeightAboveTakeoff, &options)
    };
    let highest = |values: &[f64]| values.iter().copied().fold(f64::MIN, f64::max);
    let whole = read(None).unwrap();
    let thinned = read(Some(50)).unwrap();
    assert!(whole.t.len() > 1000 && thinned.t.len() <= 50);
    assert_eq!(highest(&whole.values), highest(&thinned.values));
    assert!(read(Some(1)).is_err());
}

#[test]
fn several_series_share_their_times_and_keep_each_peak() {
    let flight = spark();
    let (height, speed, battery, wind) = (
        Channel::HeightAboveTakeoff,
        flight.channel("velocity_north").unwrap(),
        flight.channel("battery_voltage").unwrap(),
        Channel::WindSpeed,
    );
    let read = |channels: &[Channel], options: SeriesOptions| {
        let set = flight.series_of(channels, &options).unwrap();
        assert!(set.values.iter().all(|(_, v)| v.len() == set.t.len()));
        assert!(set.t.is_sorted_by(|a, b| a < b));
        set
    };
    // Of one stream: its records, as the series alone
    let alone = flight.series(height, &SeriesOptions::default()).unwrap();
    let whole = read(&[height, speed, wind], SeriesOptions::default());
    assert_eq!((&whole.t, &whole.values[0].1), (&alone.t, &alone.values));
    assert!(whole.values[2].1.iter().all(|value| value.is_nan()));

    let extremes = |values: &[f64]| {
        let known = values.iter().copied().filter(|value| !value.is_nan());
        known.fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)))
    };
    let points = |points| SeriesOptions {
        points: Some(points),
        ..SeriesOptions::default()
    };
    for most in [6, 7, 100] {
        let thinned = read(&[height, speed, wind], points(most));
        assert!(thinned.t.len() <= most);
        for (all, kept) in whole.values.iter().zip(&thinned.values) {
            assert_eq!(extremes(&all.1), extremes(&kept.1));
        }
    }
    // At a rate, on the times of the frames
    let slow = SeriesOptions {
        rate: Some(1.0),
        ..SeriesOptions::default()
    };
    let set = read(&[height, battery], slow);
    assert_eq!(set.t[..3], [0.0, 1.0, 2.0]);
    assert!(set.values[1].1.iter().any(|value| *value > 5.0));

    assert!(read(&[], SeriesOptions::default()).t.is_empty());
    assert!(read(&[wind], points(10)).t.is_empty());
    assert!(flight.series_of(&[height, speed], &points(3)).is_err());
    let mode = flight.series_of(&[height, Channel::FlightMode], &SeriesOptions::default());
    assert!(mode.is_err());
}

#[test]
fn series_recorded_apart_are_put_on_the_same_times() {
    use dronerefly_model::{FlightData, Stream, Values};
    let mut data = FlightData::default();
    let mut add = |name: &str, step: f64, channel| {
        let t: Vec<f64> = (0..)
            .map(|i| f64::from(i) * step)
            .take_while(|t| *t <= 10.0)
            .collect();
        let values = Values::F32(t.iter().map(|&t| t as f32).collect());
        data.streams
            .push(Stream::sampled(name, t, [(channel, values)].into()));
    };
    add("position", 0.05, Channel::HeightAboveTakeoff);
    add("wind", 1.0, Channel::WindSpeed);
    let flight = Flight::new(data);
    let both = [Channel::HeightAboveTakeoff, Channel::WindSpeed];
    let set = flight.series_of(&both, &SeriesOptions::default()).unwrap();
    // Ten a second, as the frames
    assert_eq!(set.t.len(), 101);
    assert_eq!((set.values[0].1[20], set.values[1].1[20]), (2.0, 2.0));
}

#[test]
fn what_cannot_be_read_is_told() {
    let flight = spark();
    let rate = |rate| {
        message(flight.frames(&FramesOptions {
            rate: Some(rate),
            ..FramesOptions::default()
        }))
    };
    assert!(rate(0.0).contains("above 0"));
    assert!(rate(f64::NAN).contains("above 0"));
    let events = flight.channel("events").unwrap();
    assert!(message(flight.frames(&FramesOptions {
        channels: Some(vec![events]),
        ..FramesOptions::default()
    }))
    .contains("several records"));
    assert!(message(flight.frames(&FramesOptions {
        stream: Some("nope".into()),
        ..FramesOptions::default()
    }))
    .contains("this flight has"));
    let series = flight.series(Channel::FlightMode, &SeriesOptions::default());
    assert!(series.is_err());
    assert_eq!(flight.channel("altitude"), None);
}
