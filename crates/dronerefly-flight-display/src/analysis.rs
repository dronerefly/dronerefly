//! The analyses of a channel: its spectrum as curves, or as maps by the throttle, the motors' speed
//! or the time, and the error of the gyro against what was asked. What can be analysed in a
//! flight, how it is worked out, and what is read beside it.

use std::sync::Arc;

use dronerefly_model::analyser::{
    Curve, ErrorBySetpoint, Measure, Records, Versus, VersusMap, DENSITY_SEGMENT,
};
use dronerefly_model::tuning::d_term_before;
use dronerefly_model::{
    Angle, Channel, ChannelKind, Filter, FilterInput, FilterKind, Flight, Term,
};
use serde::{Deserialize, Serialize};

use crate::Hue;

/// What the analyser shows
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Frequency,
    FrequencyByThrottle,
    FrequencyByRpm,
    FrequencyByTime,
    Density,
    DensityByThrottle,
    DensityByRpm,
    DensityByTime,
    ErrorBySetpoint,
}

pub const KINDS: [(Kind, &str); 9] = [
    (Kind::Frequency, "Frequency"),
    (Kind::FrequencyByThrottle, "Freq. vs throttle"),
    (Kind::FrequencyByRpm, "Freq. vs RPM"),
    (Kind::FrequencyByTime, "Freq. vs time"),
    (Kind::Density, "Power spectral density"),
    (Kind::DensityByThrottle, "PSD vs throttle"),
    (Kind::DensityByRpm, "PSD vs RPM"),
    (Kind::DensityByTime, "PSD vs time"),
    (Kind::ErrorBySetpoint, "Error vs setpoint"),
];

impl Kind {
    pub fn label(self) -> &'static str {
        let known = KINDS.iter().find(|(kind, _)| *kind == self);
        known.map_or("Spectrum analyzer", |(_, name)| *name)
    }

    pub fn map(self) -> Option<(Versus, Measure)> {
        match self {
            Kind::FrequencyByThrottle => Some((Versus::Throttle, Measure::Amplitude)),
            Kind::FrequencyByRpm => Some((Versus::Rpm, Measure::Amplitude)),
            Kind::FrequencyByTime => Some((Versus::Time, Measure::Amplitude)),
            Kind::DensityByThrottle => Some((Versus::Throttle, Measure::Density)),
            Kind::DensityByRpm => Some((Versus::Rpm, Measure::Density)),
            Kind::DensityByTime => Some((Versus::Time, Measure::Density)),
            _ => None,
        }
    }

    /// Whether it shows curves, which others can be compared with
    pub fn has_curves(self) -> bool {
        matches!(self, Kind::Frequency | Kind::Density)
    }
}

/// The filters drawn over the spectra
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overlay {
    #[default]
    All,
    Gyro,
    DTerm,
    Yaw,
    None,
    /// Those of what the channel is: the gyro's for the gyro, the D term's for it, the yaw's too
    /// for an axis of yaw
    Auto,
}

pub const OVERLAYS: [(Overlay, &str); 6] = [
    (Overlay::All, "All filters"),
    (Overlay::Gyro, "Gyro filters"),
    (Overlay::DTerm, "D term filters"),
    (Overlay::Yaw, "Yaw filters"),
    (Overlay::None, "No filters"),
    (Overlay::Auto, "Filters of the channel"),
];
/// The amplitude's highest peak is looked for from there, under it the sticks move the gyro
pub const FREQUENCY_PEAK_FROM: f64 = 100.0;
pub const DENSITY_PEAK_FROM: f64 = 50.0;
/// The amplitude's scale is set from there: under it the sticks go far above the noise
pub const SCALE_FROM: f64 = 5.0;
/// The error by setpoint shows at least this much, and its parts
pub const ERROR_SHOWN: f64 = 100.0;
pub const ERROR_GROUPS: usize = 10;

/// Curves at most, the channel's and those compared or from files
pub const CURVES: usize = 6;
/// Their colors, the channel's first
pub const CURVE_HUES: [Hue; CURVES] = [
    Hue::Blue,
    Hue::Amber,
    Hue::Purple,
    Hue::Pink,
    Hue::Teal,
    Hue::Orange,
];

/// A curve from a file, of the amplitude or of the density
#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    pub name: String,
    pub density: bool,
    pub points: Vec<[f64; 2]>,
}

impl Imported {
    /// The curve of a file as [`csv`] writes it, named after the file
    pub fn of(file: &str, text: &str, density: bool) -> Option<Imported> {
        Some(Imported {
            name: file.split('.').next().unwrap_or(file).to_owned(),
            density,
            points: parse(text)?,
        })
    }
}

/// The text of a curve: a line "x,y", then a line of hertz and value for each frequency
pub fn csv(curve: &Curve) -> String {
    let mut text = String::from("x,y\n");
    for (f, v) in curve.frequencies.iter().zip(&curve.values) {
        text.push_str(&format!("{f},{v}\n"));
    }
    text
}

fn parse(text: &str) -> Option<Vec<[f64; 2]>> {
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next()?.split(',').map(str::trim).collect();
    if head != ["x", "y"] {
        return None;
    }
    lines
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (x, y) = line.split_once(',')?;
            Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
        })
        .collect()
}

/// The channels a flight has that can be analysed: sampled, with numbers
pub fn channels(flight: &Flight) -> Vec<Channel> {
    let mut channels: Vec<Channel> = flight
        .channels()
        .filter(|channel| channel.info().kind == ChannelKind::Sampled)
        .filter(|channel| flight.sampled(*channel).is_some())
        .collect();
    channels.sort_by_key(|channel| channel.label());
    channels.dedup();
    channels
}

/// The roll gyro first shown: after its filters, unless the log has it before them far more
/// often, as an autopilot's batches of the gyro beside its slow log of it
pub fn roll_gyro(flight: &Flight, choices: &[Channel]) -> Option<Channel> {
    let rate = |channel: Channel| {
        let (timeline, _) = flight.sampled(channel)?;
        let duration = timeline.duration();
        (duration > 0.0).then(|| timeline.len() as f64 / duration)
    };
    let filtered = Some(Channel::Rate(Angle::Roll)).filter(|c| choices.contains(c));
    let unfiltered = Some(Channel::RateUnfiltered(Angle::Roll)).filter(|c| choices.contains(c));
    match (filtered, unfiltered) {
        (Some(f), Some(u)) if rate(u).unwrap_or(0.0) > 2.0 * rate(f).unwrap_or(0.0) => Some(u),
        (Some(f), _) => Some(f),
        (None, u) => u,
    }
}

/// The channels that a kind of analysis can be of, among those the flight has: the gyro of
/// each axis with a setpoint for the error against it, which is of the axis only, else any
pub fn choices(flight: &Flight, kind: Kind, available: &[Channel]) -> Vec<Channel> {
    match kind {
        Kind::ErrorBySetpoint => [Angle::Roll, Angle::Pitch, Angle::Yaw]
            .into_iter()
            .filter(|&axis| available.contains(&Channel::Rate(axis)))
            .filter(|&axis| flight.has(Channel::RateSetpoint(axis)))
            .map(Channel::Rate)
            .collect(),
        _ => available.to_vec(),
    }
}

/// How a choice of the menu of channels reads: the axis alone for the error against the
/// setpoint
pub fn choice_label(kind: Kind, channel: Channel) -> String {
    match (kind, axis_of(channel)) {
        (Kind::ErrorBySetpoint, Some(Angle::Roll)) => "Roll".into(),
        (Kind::ErrorBySetpoint, Some(Angle::Pitch)) => "Pitch".into(),
        (Kind::ErrorBySetpoint, Some(Angle::Yaw)) => "Yaw".into(),
        _ => channel.label(),
    }
}

/// The axis of a channel of one: its error is that of the axis
pub fn axis_of(channel: Channel) -> Option<Angle> {
    match channel {
        Channel::Rate(axis)
        | Channel::RateUnfiltered(axis)
        | Channel::RateSetpoint(axis)
        | Channel::Pid(_, axis)
        | Channel::PidSum(axis) => Some(axis),
        _ => None,
    }
}

/// What a map is of: a channel the log has, or the D term of an axis before its filters,
/// worked out from the gyro's change
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Source {
    Logged(Channel),
    DTermBefore(Angle),
}

/// The channel before its filters, and after: the gyro where the log has both, the D term where
/// it has the gyro to work out the one before from
pub fn before_after(
    flight: &Flight,
    channel: Channel,
    available: &[Channel],
) -> Option<(Source, Channel)> {
    match channel {
        Channel::Rate(axis) | Channel::RateUnfiltered(axis) => {
            let (before, after) = (Channel::RateUnfiltered(axis), Channel::Rate(axis));
            let both = available.contains(&before) && available.contains(&after);
            both.then_some((Source::Logged(before), after))
        }
        Channel::Pid(Term::D, axis) => {
            let gyro = available.contains(&Channel::Rate(axis))
                && !flight.is_computed(Channel::Rate(axis));
            gyro.then_some((Source::DTermBefore(axis), channel))
        }
        _ => None,
    }
}

/// The filters to draw over a channel
pub fn filters(flight: &Flight, overlay: Overlay, channel: Channel) -> Vec<Filter> {
    let all = flight.meta.tuning.iter().flat_map(|tuning| &tuning.filters);
    let auto = |input: FilterInput| match input {
        FilterInput::Gyro => matches!(channel, Channel::Rate(_) | Channel::RateUnfiltered(_)),
        FilterInput::DTerm => matches!(channel, Channel::Pid(Term::D, _)),
        FilterInput::Yaw => axis_of(channel) == Some(Angle::Yaw),
    };
    all.filter(|filter| filter.kind != FilterKind::MotorNotch)
        .filter(|filter| match overlay {
            Overlay::All => true,
            Overlay::Gyro => filter.input == FilterInput::Gyro,
            Overlay::DTerm => filter.input == FilterInput::DTerm,
            Overlay::Yaw => filter.input == FilterInput::Yaw,
            Overlay::None => false,
            Overlay::Auto => auto(filter.input),
        })
        .cloned()
        .collect()
}

/// A filter's name, as drawn by it
pub fn filter_name(filter: &Filter) -> String {
    let input = match filter.input {
        FilterInput::Gyro => "Gyro",
        FilterInput::DTerm => "D term",
        FilterInput::Yaw => "Yaw",
    };
    let shape = filter
        .shape
        .map_or(String::new(), |s| format!(" ({})", s.name()));
    match (filter.kind, filter.max_hz) {
        (FilterKind::Lowpass, Some(max)) => {
            format!("{input} LPF{shape} {:.0}–{max:.0} Hz", filter.hz)
        }
        (FilterKind::Lowpass, None) => format!("{input} LPF{shape} {:.0} Hz", filter.hz),
        (FilterKind::Notch, _) => match filter.cutoff_hz {
            Some(cutoff) => format!("{input} notch {:.0} Hz from {cutoff:.0}", filter.hz),
            None => format!("{input} notch {:.0} Hz", filter.hz),
        },
        (FilterKind::DynamicNotch, Some(max)) => {
            format!("{input} dynamic notch {:.0}–{max:.0} Hz", filter.hz)
        }
        _ => format!("{input} dynamic notch from {:.0} Hz", filter.hz),
    }
}

/// A map and its name over it: none alone, before or after the filters side by side
pub type Named = (Option<&'static str>, Arc<VersusMap>);

#[derive(Clone)]
pub enum Worked {
    /// The channel's curve then those compared, each with its channel
    Curves(Vec<(Channel, Curve)>),
    /// One map, or two side by side, and whether both were asked for
    Map(Vec<Named>, bool),
    Error(Arc<ErrorBySetpoint>, Angle),
    Nothing(&'static str),
}

/// How the spectra are worked out
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Method {
    pub kind: Kind,
    /// The power spectral density's segments, as a power of two
    pub segment: u32,
    /// Hann's window over the segments, else none
    pub hann: bool,
}

impl Method {
    pub fn new(kind: Kind) -> Method {
        Method {
            kind,
            segment: DENSITY_SEGMENT,
            hann: true,
        }
    }
}

/// Works out an analysis of a channel over a time: with those compared for the curves, before and
/// after its filters for the maps when both are given
pub fn work(
    flight: &Flight,
    method: Method,
    channel: Channel,
    compared: &[Channel],
    pair: Option<(Source, Channel)>,
    (from, to): (f64, f64),
) -> Worked {
    if let Some((versus, measure)) = method.kind.map() {
        let map = |source: Source| -> Option<Arc<VersusMap>> {
            let map = match source {
                Source::Logged(channel) => {
                    VersusMap::of(flight, channel, (from, to), versus, measure, method.hann)
                }
                Source::DTermBefore(axis) => {
                    let gyro = Channel::Rate(axis);
                    let values = d_term_before(flight, axis)?;
                    let records = Records::of_values(flight, gyro, values, from, to)?;
                    VersusMap::of_records(flight, gyro, &records, versus, measure, method.hann)
                }
            };
            map.map(Arc::new)
        };
        let maps: Vec<Named> = match pair {
            Some((before, after)) => [
                ("Before its filters", map(before)),
                ("After its filters", map(Source::Logged(after))),
            ]
            .into_iter()
            .filter_map(|(name, map)| Some((Some(name), map?)))
            .collect(),
            None => map(Source::Logged(channel))
                .map(|map| (None, map))
                .into_iter()
                .collect(),
        };
        return match (maps.is_empty(), versus) {
            (false, _) => Worked::Map(maps, pair.is_some()),
            (true, Versus::Throttle) => {
                Worked::Nothing("This channel has no throttle beside it, or too few records")
            }
            (true, Versus::Rpm) => Worked::Nothing(
                "This log has no motor speed beside this channel: its ESCs don't report it",
            ),
            (true, Versus::Time) => Worked::Nothing("Too few records of this channel"),
        };
    }
    if method.kind == Kind::ErrorBySetpoint {
        let axis = axis_of(channel).unwrap_or(Angle::Roll);
        return match ErrorBySetpoint::of(flight, axis, (from, to)) {
            Some(error) => Worked::Error(Arc::new(error), axis),
            None => Worked::Nothing("This log has no gyro and setpoint on this axis"),
        };
    }
    let curve = |channel: Channel| {
        let records = Records::of(flight, channel, from, to)?;
        match method.kind {
            Kind::Density => Curve::density(&records, method.segment, method.hann),
            _ => Curve::amplitude(&records, method.hann),
        }
    };
    let curves: Vec<(Channel, Curve)> = std::iter::once(channel)
        .chain(compared.iter().copied())
        .filter_map(|channel| Some((channel, curve(channel)?)))
        .collect();
    match curves.first() {
        Some((first, _)) if *first == channel => Worked::Curves(curves),
        _ => Worked::Nothing("Too few records of this channel"),
    }
}

/// Blurred by one cell each way, as a gaussian: rows without a value are the background
pub fn blur(rows: &[Vec<f64>], background: f64) -> Vec<Vec<f64>> {
    let height = rows.len();
    let width = rows.first().map_or(0, Vec::len);
    let at = |r: usize, c: usize| {
        let v = rows[r][c];
        if v.is_finite() {
            v
        } else {
            background
        }
    };
    let weights = [1.0, 2.0, 1.0];
    (0..height)
        .map(|r| {
            (0..width)
                .map(|c| {
                    let mut sum = 0.0;
                    let mut total = 0.0;
                    for (dr, wr) in weights.iter().enumerate() {
                        for (dc, wc) in weights.iter().enumerate() {
                            let (rr, cc) = (r + dr, c + dc);
                            if rr == 0 || cc == 0 || rr > height || cc > width {
                                continue;
                            }
                            sum += wr * wc * at(rr - 1, cc - 1);
                            total += wr * wc;
                        }
                    }
                    sum / total
                })
                .collect()
        })
        .collect()
}

/// A level of the rows, as their scale reads it: percent, hertz, or minutes and seconds
pub fn level_text(versus: Versus, level: f64) -> String {
    match versus {
        Versus::Throttle => format!("{level:.0}%"),
        Versus::Rpm => format!("{level:.0} Hz"),
        Versus::Time => {
            let seconds = level.max(0.0).round() as i64;
            format!("{}:{:02}", seconds / 60, seconds % 60)
        }
    }
}

/// The highest frequency there is, half the rate
pub fn top(rate: f64) -> f64 {
    rate / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blur_spreads_a_cell_to_its_neighbours_and_keeps_the_rows_without_one_dark() {
        let rows = vec![vec![0.0, 0.0, 0.0], vec![0.0, 16.0, 0.0], vec![f64::NAN; 3]];
        let blurred = blur(&rows, 0.0);
        assert!(
            (blurred[1][1] - 16.0 * 4.0 / 16.0).abs() < 1e-9,
            "{}",
            blurred[1][1]
        );
        assert!(blurred[0][0] > 0.0 && blurred[0][0] < blurred[1][1]);
        assert!(blurred[2][1] > 0.0 && blurred[2][1] < blurred[1][1]);
    }

    #[test]
    fn the_filters_of_the_channel_are_its_own() {
        use dronerefly_model::{FlightData, FrameData, LogMeta, Tuning};
        let filter = |input| Filter {
            input,
            kind: FilterKind::Lowpass,
            hz: 100.0,
            max_hz: None,
            expo: None,
            harmonics: None,
            cutoff_hz: None,
            shape: None,
        };
        let meta = LogMeta {
            tuning: Some(Tuning {
                filters: vec![
                    filter(FilterInput::Gyro),
                    filter(FilterInput::DTerm),
                    filter(FilterInput::Yaw),
                ],
                ..Tuning::default()
            }),
            ..LogMeta::default()
        };
        let flight = Flight::new(FlightData::from_frames(meta, FrameData::default()));
        let inputs = |overlay, channel| -> Vec<FilterInput> {
            filters(&flight, overlay, channel)
                .iter()
                .map(|f| f.input)
                .collect()
        };
        assert_eq!(inputs(Overlay::All, Channel::Rate(Angle::Roll)).len(), 3);
        assert!(inputs(Overlay::None, Channel::Rate(Angle::Roll)).is_empty());
        assert_eq!(
            inputs(Overlay::Auto, Channel::Rate(Angle::Roll)),
            [FilterInput::Gyro]
        );
        assert_eq!(
            inputs(Overlay::Auto, Channel::Rate(Angle::Yaw)),
            [FilterInput::Gyro, FilterInput::Yaw]
        );
        assert_eq!(
            inputs(Overlay::Auto, Channel::Pid(Term::D, Angle::Pitch)),
            [FilterInput::DTerm]
        );
    }

    #[test]
    fn a_curve_goes_out_and_comes_back_in_the_same() {
        let curve = Curve {
            frequencies: vec![0.0, 10.0, 20.0],
            values: vec![-3.5, 1.25, 7.0],
            segments: 1,
            size: 4,
            rate: 40.0,
        };
        let text = csv(&curve);
        assert!(text.starts_with("x,y\n0,-3.5\n10,1.25\n"));
        assert_eq!(
            parse(&text),
            Some(vec![[0.0, -3.5], [10.0, 1.25], [20.0, 7.0]])
        );
        assert_eq!(parse("a,b\n1,2"), None);
        assert_eq!(parse("x,y\n1;2"), None);
    }
}
