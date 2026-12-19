//! What the map shows over its scene, as web maps do: a stack of controls down its right side,
//! the layers' panel one of them opens, the legend of the track's colors, and the credits
//! written in the margin under them all; and the flight at the playhead: a status bar at the top, the attitude, the values and
//! the sticks over the telemetry at the bottom, the compass in its corner. On a small map the controls that matter least leave
//! the stack for the panel, and the overlays that don't fit leave the map.

use dronerefly_model::{
    Angle, BatteryChannel, BatteryId, Channel, Direction, EventKind, FlightLog,
};
use dronerefly_session::Session;
use egui::{
    vec2, Color32, CornerRadius, CursorIcon, Margin, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2,
};

use super::values::{self, MapValue};
use super::TileServer;
use super::{
    hud, ramp, Basemap, ColorBy, Lighting, MapCamera, MapControls, MapView, Projection, Shown,
};
use crate::panels::{sticks, NO_DATA};
use crate::theme;
use crate::ui::icons::{self, Icon};
use crate::ui::widgets;
use crate::units::Units;

/// The side of a control of the stack and the gap between two
const SIDE: f32 = 30.0;
const GAP: f32 = 6.0;

/// The sizes of the overlays by the map's size, in points: each part bounded, none scaled to
/// fill the map, so that the scene keeps the room. The smaller of the tiers of the map's width
/// and of its height: a low map takes less room at the bottom.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tier {
    /// Between the overlays and the map's edges
    margin: f32,
    /// The attitude's disc
    compass: f32,
    /// A stick, and the room between the two
    stick: f32,
    stick_gap: f32,
    /// The telemetry's least width; wider as its columns need, as far as the map's width allows:
    /// the map's height sets its text, never how many columns it shows
    telemetry: f32,
    text: hud::TelemetryText,
    /// The bars at the top
    bars: hud::BarStyle,
}

impl Tier {
    const ALL: [Tier; 4] = [
        Tier {
            margin: 24.0,
            compass: 168.0,
            stick: 104.0,
            stick_gap: 24.0,
            telemetry: 480.0,
            text: hud::TelemetryText {
                value: 18.0,
                label: 11.0,
                pad: 12.0,
            },
            bars: hud::BarStyle {
                text: 14.0,
                label: 11.0,
                height: 34.0,
                pad: 10.0,
                charge: 420.0,
            },
        },
        Tier {
            margin: 16.0,
            compass: 144.0,
            stick: 96.0,
            stick_gap: 16.0,
            telemetry: 440.0,
            text: hud::TelemetryText {
                value: 16.0,
                label: 11.0,
                pad: 10.0,
            },
            bars: hud::BarStyle {
                text: 13.0,
                label: 10.0,
                height: 30.0,
                pad: 9.0,
                charge: 340.0,
            },
        },
        Tier {
            margin: 12.0,
            compass: 112.0,
            stick: 80.0,
            stick_gap: 12.0,
            telemetry: 0.0,
            text: hud::TelemetryText {
                value: 14.0,
                label: 10.0,
                pad: 8.0,
            },
            bars: hud::BarStyle {
                text: 12.0,
                label: 10.0,
                height: 28.0,
                pad: 8.0,
                charge: 280.0,
            },
        },
        Tier {
            margin: 8.0,
            compass: 72.0,
            stick: 56.0,
            stick_gap: 10.0,
            telemetry: 0.0,
            text: hud::TelemetryText {
                value: 13.0,
                label: 9.0,
                pad: 6.0,
            },
            bars: hud::BarStyle {
                text: 11.0,
                label: 9.0,
                height: 26.0,
                pad: 7.0,
                charge: 200.0,
            },
        },
    ];

    /// The widths under which a map takes the next tier
    const WIDTHS: [f32; 3] = [1440.0, 1024.0, 768.0];

    fn of(map: Rect) -> Tier {
        let by = |size: f32, steps: [f32; 3]| steps.iter().take_while(|&&s| size < s).count();
        let wide = by(map.width(), Tier::WIDTHS);
        let high = by(map.height(), [900.0, 700.0, 520.0]);
        Tier::ALL[wide.max(high)]
    }

    /// The narrowest map of each tier wider than `map`, of its height: where a wider map had
    /// the least room before its overlays took the sizes of the next tier
    fn wider(map: Rect) -> impl Iterator<Item = Rect> {
        Tier::WIDTHS
            .into_iter()
            .take_while(move |&width| map.width() < width)
            .map(move |width| map.with_max_x(map.left() + width))
    }

    /// Between the sticks and the telemetry under them
    fn group_gap(self) -> f32 {
        (self.stick_gap / 2.0).max(8.0)
    }
}

/// The margin of the overlays from the edges of `map`
fn margin(map: Rect) -> f32 {
    Tier::of(map).margin
}

/// A control of the stack, from the top
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    /// Nearer and further, two buttons
    Zoom,
    Fit,
    /// How the camera moves with the aircraft
    Camera,
    /// What the map shows, in a panel
    Layers,
    /// To 2D or to 3D
    Dimension,
    Compass,
}

impl Control {
    fn enabled(self, controls: MapControls) -> bool {
        match self {
            Control::Zoom => controls.zoom,
            Control::Fit => controls.fit,
            Control::Camera => controls.camera,
            Control::Layers => controls.layers,
            Control::Dimension => controls.dimension,
            Control::Compass => controls.compass,
        }
    }

    fn height(self) -> f32 {
        if self == Control::Zoom {
            2.0 * SIDE
        } else {
            SIDE
        }
    }
}

/// The height the controls have down the right side of `map`: to its bottom, or to what
/// `under`, the bottom of the map, shows in their column
fn stack_room(map: Rect, under: &[Rect]) -> f32 {
    let m = margin(map);
    let column = egui::Rangef::new(map.right() - m - SIDE, map.right() - m);
    let bottom = under
        .iter()
        .filter(|rect| rect.x_range().intersects(column))
        .map(|rect| rect.top() - GAP)
        .fold(map.bottom() - m, f32::min);
    bottom - map.top() - m
}

/// The controls that fit in `height` points, from the top: the zoom first left out, then the
/// camera, the dimension and the compass, those two into the layers' panel. Fit and the layers
/// stay. Only those the host leaves to the user.
fn stack(height: f32, enabled: MapControls) -> Vec<Control> {
    use Control::*;
    let mut shown: Vec<Control> = [Zoom, Fit, Camera, Layers, Dimension, Compass]
        .into_iter()
        .filter(|control| control.enabled(enabled))
        .collect();
    let need = |shown: &[Control]| {
        shown.iter().map(|c| c.height()).sum::<f32>() + GAP * shown.len().saturating_sub(1) as f32
    };
    for leaving in [Zoom, Camera, Dimension, Compass] {
        if need(&shown) <= height {
            break;
        }
        shown.retain(|&c| c != leaving);
    }
    shown
}

/// The overlays of the map: the status bar, the attitude, the values, the sticks, the credits
/// and the controls
#[profiling::function]
pub(super) fn chrome(
    ui: &mut Ui,
    view: &mut MapView,
    session: &Session,
    ground: Option<&dronerefly_model::FlightLog>,
    units: Units,
    rect: Rect,
) {
    let Some(flight) = session.flight() else {
        return;
    };
    let t = session.playhead();
    let tier = Tier::of(rect);
    let m = tier.margin;
    // Left of the controls
    let room = rect.width() - 3.0 * m - SIDE;
    // The status bar in the corner and the charge centered beside it; on two lines centered
    // between the map's edge and the controls when they don't hold side by side
    let right = rect.right() - 2.0 * m - SIDE;
    let left = rect.left() + m;
    let top = rect.top() + m;
    let status_width = view
        .status
        .then(|| hud::status_width(ui, flight, t, tier.bars, room))
        .flatten();
    let battery_width = view
        .battery
        .then(|| hud::battery_width(ui, flight, t, tier.bars))
        .flatten();
    let stacked = match (status_width, battery_width) {
        (Some(status), Some(battery)) => left + status + GAP + battery > right,
        _ => false,
    };
    let middle = (left + right) / 2.0;
    let status = status_width.and_then(|width| {
        let x = if stacked { middle - width / 2.0 } else { left };
        hud::status(ui, flight, t, tier.bars, Pos2::new(x, top), room)
    });
    let battery = battery_width.and_then(|_| match status {
        Some(status) if stacked => {
            let top = status.bottom() + GAP;
            hud::battery(ui, flight, t, tier.bars, middle, top, left..=right)
        }
        _ => {
            let from = status.map_or(left, |s| s.right() + GAP);
            hud::battery(ui, flight, t, tier.bars, rect.center().x, top, from..=right)
        }
    });
    let channels = dronerefly_session::Channels { flight, ground };
    let servers: Vec<TileServer> = view.scene.servers().into_iter().cloned().collect();
    // The credits in the margin under the overlays, which rise for what it can't hold of them
    let credits = Credits::of(ui, rect, &servers);
    let lift = credits.as_ref().map_or(0.0, |credits| credits.lift(m));
    let above = rect.with_max_y(rect.bottom() - lift);
    let Row { drawn: row, small } = bottom_row(ui, view, channels, t, units, above);
    // The obstacle ahead, under the bars at the top, as the aircraft's camera sees it; the one
    // behind turned over above the row at the bottom, as in a mirror under the view
    if view.obstacles && view.camera() == MapCamera::Fpv && view.three_d() {
        let bars = [status, battery]
            .into_iter()
            .flatten()
            .map(|bar| bar.bottom());
        let top = bars.fold(rect.top() + m, f32::max) + 8.0 * GAP;
        // A quarter of the map or so, clear of the controls
        let room = rect.width() - 2.0 * (2.0 * m + SIDE);
        let width = (rect.width() * 0.32).clamp(280.0, 720.0).min(room);
        let center = rect.center().x;
        hud::obstacle(ui, flight, t, units, false, center, top, width);
        // Above what the row drew under it
        let span = egui::Rangef::new(center - width / 2.0, center + width / 2.0);
        let under = row
            .iter()
            .filter(|drawn| drawn.x_range().intersects(span))
            .map(|drawn| drawn.top())
            .fold(rect.bottom() - m, f32::min);
        let bottom = under - 4.0 * GAP;
        hud::obstacle(ui, flight, t, units, true, center, bottom, width);
    }
    if view.gimbal && !small.low && !small.narrow {
        let bars: Vec<Rect> = [status, battery].into_iter().flatten().collect();
        gimbal(ui, flight, t, rect, &bars, &row);
    }
    if let Some(credits) = credits {
        credits.written(ui, rect, &servers);
    }
    let present = Present::of(ui.ctx(), channels);
    controls(ui, view, rect, &row, &present);
}

/// A pass over the bottom of a map
#[derive(Debug, Clone, Copy)]
struct Pass {
    /// How far the bottom rises for a legend under it: the telemetry then goes across, whatever
    /// holds beside it
    under: Option<f32>,
    /// Drawn; or only placed, to tell where its parts would be on a map of that size
    draw: bool,
}

impl Pass {
    const PLACED: Pass = Pass {
        under: None,
        draw: false,
    };

    fn drawn(under: Option<f32>) -> Pass {
        Pass { under, draw: true }
    }
}

/// The parts of the bottom of a map at the sizes of its tier, and whether they hold on one line
struct Bottom {
    tier: Tier,
    /// The sizes of the parts shown
    compass: Option<f32>,
    sticks: Option<Vec2>,
    telemetry: Option<Vec2>,
    /// Where the group of the sticks and the telemetry starts, right of the compass
    from: f32,
    /// The telemetry's width beside the compass, and the group's
    width: f32,
    group: f32,
    /// The compass, the telemetry and the legend on one line
    beside: bool,
    /// Too low a map for the compass on the line and the sticks over the telemetry
    low: bool,
    /// Too narrow a map for the compass and the sticks side by side
    narrow: bool,
}

impl Bottom {
    fn of(
        ui: &Ui,
        view: &MapView,
        channels: dronerefly_session::Channels,
        t: f64,
        units: Units,
        map: Rect,
    ) -> Bottom {
        use crate::panels::{attitude, sticks};
        let flight = channels.flight;
        let tier = Tier::of(map);
        let m = tier.margin;
        let (left, right, bottom) = (map.left() + m, map.right() - m, map.bottom() - m);
        let compass = (view.attitude && attitude::has_attitude(flight, t)).then_some(tier.compass);
        let sticks =
            sticks::overlay_size(flight, tier.stick, tier.stick_gap).filter(|_| view.sticks);
        let telemetry = view.telemetry.then(|| {
            hud::telemetry_size(ui, channels, &view.telemetry_values, t, units, tier.text)
        });
        // Both leave a low map: one where the compass on the line, or the sticks over the
        // telemetry, would have the bottom take more than its share of the height. By their
        // sizes, whether the flight has them or not: the legend and the gimbal leave with them
        let low =
            (m + tier.compass).max(Self::taken(tier, telemetry, tier.stick)) > Self::share(map);
        // And a narrow one: under the width they take side by side over the telemetry
        let narrow = map.width() < 2.0 * m + tier.compass + GAP + 2.0 * tier.stick + tier.stick_gap;
        let (compass, sticks) = if low || narrow {
            (None, None)
        } else {
            (compass, sticks)
        };
        let from = compass.map_or(left, |size| left + size + 2.0 * GAP);
        let width = telemetry.map_or(0.0, |size| size.x.max(tier.telemetry));
        let group = width.max(sticks.map_or(0.0, |size| size.x));
        let mut parts = Bottom {
            tier,
            compass,
            sticks,
            telemetry,
            from,
            width,
            group,
            beside: group <= right - from,
            low,
            narrow,
        };
        // The compass and the legend leave the line together: a legend with no room beside the
        // telemetry goes over it, and the compass with it, at the other end
        if let (true, Some(_), Some(size), Some((by, range))) =
            (parts.beside, compass, telemetry, legend_shown(view, map))
        {
            // Never on a low map, which has no compass
            let line = Rect::from_x_y_ranges(parts.span(map), bottom - size.y..=bottom);
            let short =
                LegendText::of(ui.painter(), by, range, units, tier.text).size(Legend::Short);
            parts.beside = legend_on_line(map, &[line], short).is_some();
        }
        parts
    }

    /// The most of the height of `map` its bottom takes with the compass and the sticks: two
    /// fifths, the rest the scene's
    fn share(map: Rect) -> f32 {
        map.height() * 0.4
    }

    /// The height the bottom takes with a part so high over the telemetry
    fn taken(tier: Tier, telemetry: Option<Vec2>, over: f32) -> f32 {
        tier.margin + telemetry.map_or(0.0, |size| size.y + tier.group_gap()) + over
    }

    /// Where the telemetry is beside the compass: centered on the map, as its group is
    fn span(&self, map: Rect) -> std::ops::RangeInclusive<f32> {
        let right = map.right() - self.tier.margin;
        let center = map
            .center()
            .x
            .clamp(self.from + self.group / 2.0, right - self.group / 2.0);
        center - self.width / 2.0..=center + self.width / 2.0
    }
}

/// How small a map is for what its bottom shows
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Small {
    /// Too low for more than the telemetry: without the compass, the sticks, the gimbal and
    /// the legend
    low: bool,
    /// Too narrow for the compass and the sticks side by side: without them and the gimbal
    narrow: bool,
}

/// What the bottom of a map shows
struct Row {
    /// Where its parts are, the legend last
    drawn: Vec<Rect>,
    small: Small,
}

/// The bottom of `map` with the legend of its track: on the line of the telemetry where it
/// holds there, by what the bottom shows without it, here and on the wider maps; under the
/// telemetry otherwise, which rises for it and goes across; none on a low map, which keeps the
/// telemetry alone. A narrow map keeps the telemetry and the legend.
fn bottom_row(
    ui: &mut Ui,
    view: &mut MapView,
    channels: dronerefly_session::Channels,
    t: f64,
    units: Units,
    map: Rect,
) -> Row {
    let (placed, small) = bottom_zone(ui, view, channels, t, units, map, Pass::PLACED);
    let wider: Vec<(Rect, Vec<Rect>)> = Tier::wider(map)
        .map(|map| {
            let (placed, _) = bottom_zone(ui, view, channels, t, units, map, Pass::PLACED);
            (map, placed)
        })
        .collect();
    let legend_at = legend_where(ui, view, units, map, &placed, &wider).filter(|_| !small.low);
    let under = match legend_at {
        Some((Legend::Under, strip)) => Some(strip.height() + GAP),
        _ => None,
    };
    let (mut drawn, _) = bottom_zone(ui, view, channels, t, units, map, Pass::drawn(under));
    if let Some((form, at)) = legend_at {
        legend(ui, view, t, units, map, form, at);
        drawn.push(at);
    }
    Row { drawn, small }
}

/// The bottom of the map in two zones: the attitude's compass anchored in the bottom-left
/// corner, and a group of the sticks over the telemetry, centered on the map; each part
/// bounded, the room around them the scene's. The sticks keep the middle: the compass leaves
/// where they would cover it. When they don't hold side by side, or leave the legend no room
/// on their line, the telemetry across the bottom with the compass and the sticks over it, and
/// the legend at the other end. So on every narrower map as well: its smaller overlays would
/// hold on one line again, the compass down, up, then down as a map narrows. The compass and
/// the sticks leave a low map together, where the bottom would take more than two fifths of its
/// height with them; the sticks when the group has no room for them, the telemetry's columns
/// from the last; both leave a narrow map as well, under the width they take side by side. Gives
/// where it drew them, or where it would on a map of that size, by its `Pass`, and how small
/// the map is.
#[profiling::function]
fn bottom_zone(
    ui: &mut Ui,
    view: &MapView,
    channels: dronerefly_session::Channels,
    t: f64,
    units: Units,
    map: Rect,
    Pass { under, draw }: Pass,
) -> (Vec<Rect>, Small) {
    let flight = channels.flight;
    use crate::panels::{attitude, sticks};
    let parts = Bottom::of(ui, view, channels, t, units, map);
    let (tier, compass, sticks, telemetry) =
        (parts.tier, parts.compass, parts.sticks, parts.telemetry);
    let m = tier.margin;
    let bottom = map.bottom() - m - under.unwrap_or(0.0);
    let right = map.right() - m;
    let left = map.left() + m;
    let mut drawn = Vec::new();

    // The group beside the compass, centered on the map and as compact as its parts; when
    // they don't hold side by side, the telemetry across the bottom with the compass over it
    let natural = parts.beside
        && Tier::wider(map).all(|map| Bottom::of(ui, view, channels, t, units, map).beside);
    let beside = under.is_none() && natural;
    let (span, compass_bottom) = if beside {
        (parts.span(map), bottom)
    } else {
        (left..=right, bottom)
    };
    // Over the telemetry, the compass and the sticks leave a low map together: one where
    // the bottom would take more than its share of the height with them
    let row = tier.compass.max(tier.stick);
    let low = parts.low || (!natural && Bottom::taken(tier, telemetry, row) > Bottom::share(map));
    let (compass, sticks) = if low { (None, None) } else { (compass, sticks) };
    let telemetry_rect = telemetry.and_then(|size| {
        let rect = Rect::from_x_y_ranges(span, bottom - size.y..=bottom);
        let place = if draw {
            hud::telemetry
        } else {
            hud::telemetry_place
        };
        let values = &view.telemetry_values;
        place(ui, channels, values, t, units, tier.text, rect)
    });
    let compass_bottom = match telemetry_rect {
        Some(rect) if !beside => rect.top() - tier.group_gap(),
        _ => compass_bottom,
    };
    if let Some(rect) = telemetry_rect {
        drawn.push(rect);
    }

    // The sticks over the telemetry, centered on it, or on the map without it; left out when
    // they don't hold in the map
    let sticks_rect = sticks.and_then(|size| {
        let center = telemetry_rect.map_or(map.center().x, |rect| rect.center().x);
        let base = telemetry_rect.map_or(bottom, |rect| rect.top() - tier.group_gap());
        let rect = Rect::from_min_size(Pos2::new(center - size.x / 2.0, base - size.y), size);
        (rect.left() >= left && rect.right() <= right).then_some(rect)
    });
    // The compass in its corner, left out where the sticks would cover it: they keep the middle
    let compass_rect = compass
        .map(|size| Rect::from_min_size(Pos2::new(left, compass_bottom - size), Vec2::splat(size)))
        .filter(|rect| !sticks_rect.is_some_and(|s| s.intersects(rect.expand(GAP))));
    if let Some(rect) = compass_rect {
        if draw {
            attitude::overlay(ui, rect, flight, t, view.obstacles);
        }
        drawn.push(rect);
    }
    if let Some(rect) = sticks_rect {
        if draw {
            sticks::overlay(ui, rect, flight, t, tier.stick, tier.stick_gap);
        }
        drawn.push(rect);
    }
    let narrow = parts.narrow;
    (drawn, Small { low, narrow })
}

/// The gimbal's pitch down the right side, in a column of its own left of the controls, in the
/// middle of the room it has between `over`, the bars at the top, and `under`, what the bottom
/// of the map shows. Left out where it has no room at its height.
#[profiling::function]
fn gimbal(
    ui: &Ui,
    flight: &dronerefly_model::FlightLog,
    t: f64,
    map: Rect,
    over: &[Rect],
    under: &[Rect],
) {
    // Around it
    const ROOM: f32 = 12.0;
    // Its value, written on its left
    const VALUE: f32 = 52.0;
    let m = margin(map);
    let height = (map.height() * 0.4).clamp(90.0, 170.0);
    let x = map.right() - m - SIDE - GAP - 12.0;
    // The room there, between what is over and under it
    let across = egui::Rangef::new(x - VALUE, x + 8.0);
    let there = |rect: &&Rect| rect.x_range().intersects(across);
    let top = over
        .iter()
        .filter(there)
        .map(|rect| rect.bottom())
        .fold(map.top() + m, f32::max)
        + ROOM;
    let bottom = under
        .iter()
        .filter(there)
        .map(|rect| rect.top())
        .fold(map.bottom() - m, f32::min)
        - ROOM;
    if bottom - top < height {
        return;
    }
    let top = (top + bottom - height) / 2.0;
    hud::gimbal(ui, flight, t, x, top..=top + height);
}

/// What the open flight has of what the layers show. A switch is the layout's, for any flight: the
/// flight never changes it nor hides it, it only tells that it has nothing to show for it.
struct Present {
    values: Vec<MapValue>,
    photos: bool,
    obstacles: bool,
    traffic: bool,
    battery: bool,
    attitude: bool,
    gimbal: bool,
    sticks: bool,
}

impl Present {
    fn of(ctx: &egui::Context, channels: dronerefly_session::Channels) -> Present {
        let flight = channels.flight;
        Present {
            values: hud::present(ctx, channels, &MapValue::ALL),
            ..Present::in_flight(flight)
        }
    }

    /// All but the values of the telemetry
    fn in_flight(flight: &FlightLog) -> Present {
        let has = |channel| flight.series(channel).is_some_and(|s| s.has_values());
        let battery = |channel| has(Channel::Battery(BatteryId::Total, channel));
        Present {
            values: Vec::new(),
            photos: flight.events().iter().any(|e| e.kind == EventKind::Photo),
            // Those drawn around the aircraft
            obstacles: [
                Direction::Front,
                Direction::Right,
                Direction::Back,
                Direction::Left,
            ]
            .into_iter()
            .any(|direction| has(Channel::Obstacle(direction))),
            traffic: !flight.traffic().is_empty(),
            // As its bar, which needs more than the charge
            battery: battery(BatteryChannel::ChargeLevel)
                && [
                    BatteryChannel::LandCharge,
                    BatteryChannel::ReturnCharge,
                    BatteryChannel::RemainingFlightTime,
                ]
                .into_iter()
                .any(battery),
            attitude: [Angle::Pitch, Angle::Roll, Angle::Yaw]
                .into_iter()
                .all(|angle| has(Channel::Attitude(angle))),
            gimbal: has(Channel::Gimbal(Angle::Pitch)),
            sticks: sticks::has_sticks(flight),
        }
    }
}

/// The stack of controls down the map's right side
#[profiling::function]
fn controls(ui: &mut Ui, view: &mut MapView, map: Rect, under: &[Rect], present: &Present) {
    let m = margin(map);
    let shown = stack(stack_room(map, under), view.controls);
    let left = map.right() - m - SIDE;
    let mut top = map.top() + m;
    for control in &shown {
        let rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(SIDE, control.height()));
        top += control.height() + GAP;
        match control {
            Control::Zoom => {
                control_plate(ui, rect);
                let (upper, lower) = rect.split_top_bottom_at_fraction(0.5);
                ui.painter().hline(
                    rect.x_range().shrink(6.0),
                    rect.center().y,
                    Stroke::new(1.0, theme::line()),
                );
                if icon_button(ui, upper, "map_zoom_in", Icon::Add, "Zoom in", false).clicked() {
                    view.scene.zoom_by(0.5);
                }
                if icon_button(ui, lower, "map_zoom_out", Icon::Remove, "Zoom out", false).clicked()
                {
                    view.scene.zoom_by(2.0);
                }
            }
            Control::Fit => {
                control_plate(ui, rect);
                if icon_button(ui, rect, "map_fit", Icon::Fit, "Fit the track", false).clicked() {
                    view.scene.reset_camera();
                }
            }
            Control::Dimension => {
                control_plate(ui, rect);
                let three_d = view.three_d();
                let (label, tooltip) = if three_d {
                    ("2D", "Switch to 2D")
                } else {
                    ("3D", "Switch to 3D")
                };
                if text_button(ui, rect, "map_dimension", label, tooltip).clicked() {
                    view.switch_dimension(!three_d);
                }
            }
            Control::Compass => compass(ui, view, rect),
            Control::Camera => {
                // Lit while it moves with the aircraft
                let locked = view.scene.mode != MapCamera::Free;
                let menu = ui.scope_id().with("map_camera").with("popup");
                let open = egui::Popup::is_id_open(ui.ctx(), menu);
                let response = opened(ui, open, |ui| {
                    control_plate(ui, rect);
                    icon_button(ui, rect, "map_camera", Icon::Camera, "Camera", locked)
                });
                // A menu of the window's, in its theme
                theme::window(ui, |_| {
                    egui::Popup::menu(&response)
                        .gap(GAP)
                        .align(egui::RectAlign::LEFT_START)
                        .frame(widgets::popup_frame())
                        .show(|ui| {
                            ui.set_width(150.0);
                            ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                            for mode in MapCamera::ALL {
                                let chosen = view.scene.mode == mode;
                                let row = widgets::menu_row(ui, None, mode.label(), None, chosen);
                                if row.clicked() {
                                    view.scene.mode = mode;
                                }
                            }
                        });
                });
            }
            Control::Layers => {
                // A list of the panel open: a click outside the panel is for the list
                let list_open = egui::Popup::is_any_open(ui.ctx());
                let response = opened(ui, view.layers_open, |ui| {
                    control_plate(ui, rect);
                    if view.layers_open {
                        ui.painter().rect_filled(
                            rect.shrink(3.0),
                            CornerRadius::same(theme::CONTROL_RADIUS),
                            theme::wash_hover(),
                        );
                    }
                    icon_button(ui, rect, "map_layers", Icon::Layers, "Layers", false)
                });
                if response.clicked() {
                    view.layers_open = !view.layers_open;
                }
                // Beside its button where it holds under it in the window; raised as far as it
                // must, up to the window's top or the host's bars, where it doesn't; scrolled
                // where the window is too short for it all: a map drawn alone, small in a page
                let tall = ui.scope_id().with("map_layers_tall");
                let mut window = ui.ctx().content_rect().shrink(m);
                if let Some(top) = ui
                    .ctx()
                    .data(|d| d.get_temp::<f32>(egui::Id::unique(crate::ui::MENUS_BELOW)))
                {
                    window.min.y = window.min.y.max(top + m).min(window.max.y);
                }
                let shown_panel = theme::window(ui, |_| {
                    // Rows of their own, not of a menu: room around them, less on the right where
                    // its bar goes when it scrolls
                    let frame = widgets::popup_frame().inner_margin(Margin {
                        left: 10,
                        right: 3,
                        top: 6,
                        bottom: 6,
                    });
                    let margins = frame.total_margin().sum().y;
                    let height = response
                        .ctx
                        .data(|d| d.get_temp::<f32>(tall))
                        .unwrap_or(0.0);
                    let top = rect
                        .top()
                        .min(window.bottom() - height - margins)
                        .max(window.top());
                    let anchor = Rect::from_min_max(Pos2::new(left, top), Pos2::new(left, top));
                    egui::Popup::from_response(&response)
                        .anchor(anchor)
                        .open(view.layers_open)
                        .gap(GAP)
                        .align(egui::RectAlign::LEFT_START)
                        .frame(frame)
                        .show(|ui| {
                            let room = window.bottom() - top - margins;
                            scrolled(ui, room, |ui| layers(ui, view, &shown, present))
                        })
                });
                if let Some(panel) = &shown_panel {
                    let height = panel.inner.1;
                    ui.ctx().data_mut(|d| d.insert_temp(tall, height));
                }
                // Closed by a click outside it, its button and the values' menu, or by Escape,
                // as a menu
                if let Some(panel) = shown_panel {
                    let menu = panel.inner.0;
                    let outside = ui.input(|i| {
                        i.pointer.any_click()
                            && i.pointer.interact_pos().is_some_and(|at| {
                                !panel.response.rect.contains(at)
                                    && !rect.contains(at)
                                    && !menu.is_some_and(|menu| menu.contains(at))
                            })
                    });
                    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    if (outside || escape) && !list_open {
                        view.layers_open = false;
                    }
                }
                if !view.layers_open {
                    view.telemetry_open = false;
                }
            }
        }
    }
}

/// `content`, scrolled when taller than `height`, faded at the edges it goes on past; and how
/// tall it is
fn scrolled<R>(ui: &mut Ui, height: f32, content: impl FnOnce(&mut Ui) -> R) -> (R, f32) {
    const FADE: f32 = 20.0;
    let height = height.max(FADE * 3.0);
    // As tall as there is room when it scrolls, whatever egui gives its popups; its bar right of
    // the rows, not over their switches
    let output = egui::ScrollArea::vertical()
        .max_height(height)
        .min_scrolled_height(height)
        .content_margin(Margin {
            right: 7,
            ..Margin::ZERO
        })
        .show(ui, content);
    let rect = output.inner_rect;
    let offset = output.state.clamped_offset().y;
    let fill = theme::panel();
    let band =
        |top: f32| Rect::from_min_size(Pos2::new(rect.left(), top), vec2(rect.width(), FADE));
    if offset > 0.5 {
        fade(ui.painter(), band(rect.top()), fill, Color32::TRANSPARENT);
    }
    if offset + rect.height() < output.content_size.y - 0.5 {
        fade(
            ui.painter(),
            band(rect.bottom() - FADE),
            Color32::TRANSPARENT,
            fill,
        );
    }
    (output.inner, output.content_size.y)
}

/// A band from `top`'s color to `bottom`'s
fn fade(painter: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    painter.add(Shape::mesh(mesh));
}

/// A control whose menu is open in the window's theme, as the menu it opened: the two read as
/// one, whatever the land under the others
fn opened<R>(ui: &mut Ui, open: bool, content: impl FnOnce(&mut Ui) -> R) -> R {
    if open {
        theme::window(ui, content)
    } else {
        content(ui)
    }
}

/// What the map shows, in three groups under their names: the map itself (the dimension and the
/// camera when the stack has no room for them, the land, the track and its colors), what the
/// scene adds to it, and what is shown over it. Each a line with its name and, on the right, a
/// list to choose from or a switch.
#[profiling::function]
/// Gives where the values' menu is, when open.
fn layers(ui: &mut Ui, view: &mut MapView, stacked: &[Control], present: &Present) -> Option<Rect> {
    const WIDTH: f32 = 172.0;
    let font = theme::mono(12.0);
    ui.set_width(WIDTH);
    ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
    // Its name on the left, its control on the right; each its own id
    fn line<R>(
        ui: &mut Ui,
        label: &str,
        font: &egui::FontId,
        control: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        ui.push_id(label, |ui| {
            let (rect, _) =
                ui.allocate_exact_size(vec2(WIDTH, widgets::COMPACT_HEIGHT), Sense::hover());
            ui.painter().text(
                rect.left_center(),
                egui::Align2::LEFT_CENTER,
                label,
                font.clone(),
                theme::ink_3(),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                control,
            )
            .inner
        })
        .inner
    }
    let choose = |ui: &mut Ui, label: &str, options: &[&str], selected: usize| {
        line(ui, label, &font, |ui| {
            widgets::dropdown(ui, &format!("map_layers_{label}"), options, selected)
        })
    };
    // A group's name, above its lines
    // A group's name above its lines; a line across between two groups, with room above the
    // name, more than between two lines
    let heading = |ui: &mut Ui, text: &str, first: bool| {
        if !first {
            ui.add_space(4.0);
            let (rule, _) = ui.allocate_exact_size(vec2(WIDTH, 1.0), Sense::hover());
            ui.painter().hline(
                rule.x_range(),
                rule.center().y,
                Stroke::new(1.0, theme::line()),
            );
            ui.add_space(4.0);
        }
        let job = widgets::caps(text, theme::mono(10.0), theme::ink_2());
        let galley = ui.painter().layout_job(job);
        let (rect, _) = ui.allocate_exact_size(vec2(WIDTH, 16.0), Sense::hover());
        ui.painter().galley(
            egui::pos2(rect.left(), rect.bottom() - galley.size().y - 2.0),
            galley,
            theme::ink_2(),
        );
    };
    heading(ui, "Map", true);
    if view.controls.dimension && !stacked.contains(&Control::Dimension) {
        if let Some(index) = choose(ui, "View", &["2D", "3D"], usize::from(view.three_d())) {
            view.switch_dimension(index == 1);
        }
    }
    if view.controls.camera && !stacked.contains(&Control::Camera) {
        let labels = ["Free", "Follow", "FPV", "Pilot"];
        let selected = MapCamera::ALL
            .iter()
            .position(|&c| c == view.scene.mode)
            .unwrap_or(0);
        if let Some(index) = choose(ui, "Camera", &labels, selected) {
            view.scene.mode = MapCamera::ALL[index];
        }
    }
    if view.scene.has_map() {
        let labels = Basemap::ALL.map(Basemap::label);
        let selected = Basemap::ALL
            .iter()
            .position(|&b| b == view.scene.basemap())
            .unwrap_or(0);
        // Two short choices: side by side, as they fit
        let picked = line(ui, "Style", &font, |ui| {
            widgets::segmented_sized(ui, &labels, selected, 12.0, widgets::COMPACT_HEIGHT)
        });
        if let Some(index) = picked {
            view.scene.set_basemap(Basemap::ALL[index]);
        }
    }
    {
        let labels = Projection::ALL.map(Projection::label);
        let selected = Projection::ALL
            .iter()
            .position(|&p| p == view.scene.projection())
            .unwrap_or(0);
        let picked = line(ui, "World", &font, |ui| {
            widgets::segmented_sized(ui, &labels, selected, 12.0, widgets::COMPACT_HEIGHT)
        });
        if let Some(index) = picked {
            view.scene.set_projection(Projection::ALL[index]);
        }
    }
    {
        let labels = Lighting::ALL.map(Lighting::label);
        let selected = Lighting::ALL
            .iter()
            .position(|&l| l == view.scene.lighting())
            .unwrap_or(0);
        if let Some(index) = choose(ui, "Light", &labels, selected) {
            view.scene.set_lighting(Lighting::ALL[index]);
        }
    }
    let labels = Shown::ALL.map(Shown::label);
    let selected = Shown::ALL
        .iter()
        .position(|&s| s == view.shown)
        .unwrap_or(0);
    if let Some(index) = choose(ui, "Track", &labels, selected) {
        view.shown = Shown::ALL[index];
    }
    // What the track's colors show
    if view.shown != Shown::None {
        // What the flight has, and what is chosen, even if this flight has none of it
        let offered: Vec<ColorBy> = ColorBy::ALL
            .into_iter()
            .filter(|by| {
                *by == view.color_by
                    || view
                        .track
                        .as_ref()
                        .is_none_or(|track| track.offered.contains(by))
            })
            .collect();
        let labels: Vec<&str> = offered.iter().map(|c| c.label()).collect();
        let selected = offered
            .iter()
            .position(|&c| c == view.color_by)
            .unwrap_or(0);
        // A chip of the colors before the choice: the two read as one control
        let picked = line(ui, "Colors", &font, |ui| {
            let picked = widgets::dropdown(ui, "map_layers_Colors", &labels, selected);
            ui.add_space(4.0);
            let (chip, _) = ui.allocate_exact_size(vec2(22.0, 6.0), Sense::hover());
            paint_ramp(ui.painter(), chip, false);
            picked
        });
        if let Some(index) = picked {
            view.color_by = offered[index];
        }
    }
    let switch = |ui: &mut Ui, label: &str, on: bool| {
        line(ui, label, &font, |ui| widgets::switch(ui, on, label, 16.0))
    };
    // That of what this flight may not have: faded then, as the layout set it, and left alone
    let switch_of = |ui: &mut Ui, label: &str, on: bool, present: bool| {
        if present {
            return switch(ui, label, on);
        }
        let row = ui
            .add_enabled_ui(false, |ui| switch(ui, label, on))
            .response;
        let id = ui.scope_id().with((label, "no data"));
        ui.interact(row.rect, id, Sense::hover())
            .on_hover_text(NO_DATA);
        false
    };
    // In the scene, at their places
    heading(ui, "Scene", false);
    if switch(ui, "Buildings", view.scene.shows_buildings()) {
        view.scene.show_buildings(!view.scene.shows_buildings());
    }
    if switch(ui, "Camera", view.camera) {
        view.camera = !view.camera;
    }
    if switch_of(ui, "Photos", view.photos, present.photos) {
        view.photos = !view.photos;
    }
    if switch_of(ui, "Obstacles", view.obstacles, present.obstacles) {
        view.obstacles = !view.obstacles;
    }
    if switch_of(ui, "Air traffic", view.traffic, present.traffic) {
        view.traffic = !view.traffic;
    }
    // Over the view, at its edges: the instruments of the flight at the playhead
    heading(ui, "HUD", false);
    if switch(ui, "Status bar", view.status) {
        view.status = !view.status;
    }
    if switch_of(ui, "Battery", view.battery, present.battery) {
        view.battery = !view.battery;
    }
    // Its switch, and before it a button that opens the menu of its values
    let mut count = None;
    let flip = line(ui, "Telemetry", &font, |ui| {
        let flip = widgets::switch(ui, view.telemetry, "Telemetry", 16.0);
        ui.add_space(6.0);
        count = Some(values_button(ui, view.telemetry_open));
        flip
    });
    if flip {
        view.telemetry = !view.telemetry;
    }
    let mut menu = None;
    if let Some(count) = count {
        if count.clicked() {
            view.telemetry_open = !view.telemetry_open;
        }
        // Under its button, as the lists of the other lines
        let shown = egui::Popup::new(
            ui.scope_id().with("map_telemetry"),
            ui.ctx().clone(),
            count.rect,
            ui.layer_id(),
        )
        .open(view.telemetry_open)
        .gap(2.0)
        .align(egui::RectAlign::BOTTOM_END)
        .frame(widgets::popup_frame().inner_margin(Margin::symmetric(6, 6)))
        .show(|ui| {
            values::menu(ui, &mut view.telemetry_values, |value| {
                present.values.contains(&value)
            })
        });
        if let Some(shown) = shown {
            let rect = shown.response.rect;
            // Closed by a click outside it and its button, or by Escape
            let outside = ui.input(|i| {
                i.pointer.any_click()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|at| !rect.contains(at) && !count.rect.contains(at))
            });
            if outside || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                view.telemetry_open = false;
            }
            menu = Some(rect);
        }
    }
    if switch_of(ui, "Attitude", view.attitude, present.attitude) {
        view.attitude = !view.attitude;
    }
    if switch_of(ui, "Gimbal", view.gimbal, present.gimbal) {
        view.gimbal = !view.gimbal;
    }
    if switch_of(ui, "Sticks", view.sticks, present.sticks) {
        view.sticks = !view.sticks;
    }
    if switch(ui, "Legend", view.legend) {
        view.legend = !view.legend;
    }
    menu
}

/// Edit, as the button of a list: it opens the menu of the telemetry's values
fn values_button(ui: &mut Ui, open: bool) -> egui::Response {
    const PAD: f32 = 8.0;
    const CHEVRON: f32 = 7.0;
    let galley = ui.painter().layout_no_wrap(
        "Edit".to_owned(),
        theme::mono(12.0),
        egui::Color32::PLACEHOLDER,
    );
    let width = PAD + galley.size().x + 6.0 + CHEVRON + PAD;
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, widgets::COMPACT_HEIGHT), Sense::click());
    let painter = ui.painter();
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    if open {
        painter.rect_filled(rect, radius, theme::wash_hover());
    } else if response.hovered() {
        painter.rect_filled(rect, radius, theme::wash());
    }
    let lit = open || response.hovered();
    painter.galley(
        egui::pos2(rect.left() + PAD, rect.center().y - galley.size().y / 2.0),
        galley,
        if lit { theme::ink() } else { theme::ink_2() },
    );
    widgets::chevron(
        painter,
        egui::pos2(rect.right() - PAD - CHEVRON / 2.0, rect.center().y),
        if lit { theme::ink_2() } else { theme::ink_3() },
    );
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Choose and order the values of the telemetry")
}

/// The track's gradient in `rect`, from its first color on the left, or from its last when
/// `reversed`
fn paint_ramp(painter: &egui::Painter, rect: Rect, reversed: bool) {
    let steps = 24;
    for i in 0..steps {
        let f0 = i as f32 / steps as f32;
        let f1 = (i + 1) as f32 / steps as f32;
        let cell = Rect::from_x_y_ranges(
            rect.left() + rect.width() * f0..=rect.left() + rect.width() * f1,
            rect.y_range(),
        );
        let level = (f0 + f1) / 2.0;
        let level = if reversed { 1.0 - level } else { level };
        painter.rect_filled(cell, 0.0, ramp(level));
    }
}

/// The forms of the legend: a column of the telemetry on its line, whole, or short, without the
/// values at the ends of its gradient, where it has no room for them; or a strip under the
/// telemetry, its name beside the gradient, where it has no room beside it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Legend {
    Whole,
    Short,
    Under,
}

/// The legend of `size` on the line of the telemetry, in the corner, when it holds there clear
/// of `drawn`, what the bottom of the map already shows
fn legend_on_line(map: Rect, drawn: &[Rect], size: Vec2) -> Option<Rect> {
    let m = Tier::of(map).margin;
    let corner = map.right_bottom() - Vec2::splat(m);
    let rect = Rect::from_min_max(corner - size, corner);
    legend_clear(map, drawn, rect, 2.0 * GAP).then_some(rect)
}

/// Whether the legend at `rect` is in the map with `room` between it and what is drawn
fn legend_clear(map: Rect, drawn: &[Rect], rect: Rect, room: f32) -> bool {
    let m = Tier::of(map).margin;
    rect.left() >= map.left() + m
        && rect.top() >= map.top() + m
        && !drawn.iter().any(|d| d.expand(room).intersects(rect))
}

/// Where the legend goes: on the line of the telemetry, `whole` when it may be and holds there,
/// short otherwise; else as a strip at the bottom of the map, centered, under the telemetry,
/// which rises for it; nowhere on a map narrower than it. `size` gives the size of a form.
fn legend_place(
    map: Rect,
    drawn: &[Rect],
    size: impl Fn(Legend) -> Vec2,
    whole: bool,
) -> Option<(Legend, Rect)> {
    let on_line = [Legend::Whole, Legend::Short]
        .into_iter()
        .filter(|&form| whole || form == Legend::Short)
        .find_map(|form| Some((form, legend_on_line(map, drawn, size(form))?)));
    if on_line.is_some() {
        return on_line;
    }
    let m = Tier::of(map).margin;
    let size = size(Legend::Under);
    let strip = Rect::from_min_size(
        Pos2::new(map.center().x - size.x / 2.0, map.bottom() - m - size.y),
        size,
    );
    (size.x <= map.width() - 2.0 * m).then_some((Legend::Under, strip))
}

/// Where the legend of `map` goes and in which form, by `drawn`, what its bottom shows without
/// it. Whole only where it was on every wider map: `wider` is each map whose overlays were
/// larger, at its narrowest, with what its bottom showed. The overlays of a narrower map are
/// smaller and would leave the room again: whole, short, then whole again as a map narrows.
fn legend_where(
    ui: &Ui,
    view: &MapView,
    units: Units,
    map: Rect,
    drawn: &[Rect],
    wider: &[(Rect, Vec<Rect>)],
) -> Option<(Legend, Rect)> {
    let (by, range) = legend_shown(view, map)?;
    let texts = |map: Rect| LegendText::of(ui.painter(), by, range, units, Tier::of(map).text);
    let whole = wider
        .iter()
        .all(|(map, drawn)| legend_on_line(*map, drawn, texts(*map).size(Legend::Whole)).is_some());
    let texts = texts(map);
    legend_place(map, drawn, |form| texts.size(form), whole)
}

/// What the legend of `map` tells of its track, where it has one: what colors it, and the
/// lowest and highest values of the flight
fn legend_shown(view: &MapView, map: Rect) -> Option<(ColorBy, (f32, f32))> {
    if !view.legend || view.shown == Shown::None || map.height() < 200.0 {
        return None;
    }
    let track = view.track.as_ref()?;
    Some((track.drawn_by, track.range?))
}

/// The texts of the legend at the sizes of a tier: what sets its size
struct LegendText {
    /// Its name, with the chevron beside it
    head: Vec2,
    /// The height of a value of the telemetry
    value: f32,
    /// The values at the ends of the gradient; none where one value is all there is
    ends: Option<[std::sync::Arc<egui::Galley>; 2]>,
    pad: f32,
}

impl LegendText {
    const BAR: Vec2 = vec2(64.0, 6.0);
    const BESIDE: f32 = 6.0;
    const CHEVRON: f32 = 7.0;
    /// The strip under the telemetry: its height, and between its name and its gradient
    const STRIP: f32 = 24.0;
    const STRIP_GAP: f32 = 10.0;

    fn of(
        painter: &egui::Painter,
        by: ColorBy,
        (lo, hi): (f32, f32),
        units: Units,
        text: hud::TelemetryText,
    ) -> LegendText {
        let name = painter.layout_job(widgets::caps(
            by.label(),
            theme::mono(text.label),
            theme::ink_3(),
        ));
        let value = painter
            .layout_no_wrap("0".to_owned(), theme::mono(text.value), theme::ink())
            .size()
            .y;
        let font = theme::mono((text.value * 0.7).max(10.0));
        let end = |value: f32| {
            painter.layout_no_wrap(by.text(value, units), font.clone(), theme::ink_2())
        };
        LegendText {
            head: vec2(name.size().x + 5.0 + Self::CHEVRON, name.size().y),
            value,
            ends: (hi > lo).then(|| [end(lo), end(hi)]),
            pad: text.pad,
        }
    }

    fn size(&self, form: Legend) -> Vec2 {
        if form == Legend::Under {
            let line = self.head.x + Self::STRIP_GAP + Self::BAR.x;
            return vec2(line + 2.0 * self.pad, Self::STRIP);
        }
        let line = match (&self.ends, form) {
            (Some([low, high]), Legend::Whole) => {
                low.size().x + high.size().x + 2.0 * Self::BESIDE + Self::BAR.x
            }
            _ => Self::BAR.x,
        };
        let height = hud::CELL_TOP + self.head.y + hud::NAME_GAP + self.value + hud::CELL_TOP;
        vec2(line.max(self.head.x) + 2.0 * self.pad, height)
    }
}

/// What the track's colors show, as a column of the telemetry on its own plate, at the bottom
/// right of the map: its name over the gradient, from the lowest value of the flight to its
/// highest, with a mark at the value at the playhead. The values grow to the right: where the
/// low ones are the ones to see, the gradient starts with its last color. It names what is
/// drawn: the next the flight has when it has nothing of what its layout asks. A click on it
/// opens the list of what the flight has to color its track by.
///
/// In the `form` and at the place `legend_where` gave: without the values at the ends of its
/// gradient where they have no room, and as a strip under the telemetry, its name beside the
/// gradient, where it has none beside it.
#[profiling::function]
fn legend(
    ui: &mut Ui,
    view: &mut MapView,
    t: f64,
    units: Units,
    map: Rect,
    form: Legend,
    rect: Rect,
) {
    const BAR: Vec2 = LegendText::BAR;
    const BESIDE: f32 = LegendText::BESIDE;
    const CHEVRON: f32 = LegendText::CHEVRON;
    let Some((drawn_by, (lo, hi))) = legend_shown(view, map) else {
        return;
    };
    let Some(track) = view.track.as_ref() else {
        return;
    };
    let asked = track.color_by;
    // One value all along: one color, and no ends to tell apart
    let flat = hi <= lo;
    let now = track.at(t);
    // What the flight has, and what is drawn, which it always has
    let offered: Vec<ColorBy> = ColorBy::ALL
        .into_iter()
        .filter(|by| *by == drawn_by || track.offered.contains(by))
        .collect();

    // As a column of the telemetry: its name in the names' text, the gradient where the
    // values are
    let text = Tier::of(map).text;
    let painter = ui.painter().clone();
    let name = |color| {
        painter.layout_job(widgets::caps(
            drawn_by.label(),
            theme::mono(text.label),
            color,
        ))
    };
    let texts = LegendText::of(&painter, drawn_by, (lo, hi), units, text);
    let (head, head_width, value_height) = (texts.head, texts.head.x, texts.value);

    let id = ui.scope_id().with("map_legend");
    let popup = id.with("list");
    let mut told = Vec::new();
    if let Some(now) = now {
        told.push(format!("{} at the playhead", drawn_by.text(now, units)));
    }
    // The ends of the gradient, where it doesn't show them
    if form != Legend::Whole && !flat {
        let end = |value| drawn_by.text(value, units);
        told.push(format!("From {} to {}", end(lo), end(hi)));
    }
    if asked != drawn_by {
        told.push(format!(
            "{} is not in this flight: its track is colored by {}",
            asked.label(),
            drawn_by.label().to_lowercase()
        ));
    }
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let open = egui::Popup::is_id_open(ui.ctx(), popup);
    let response = if open || told.is_empty() {
        response
    } else {
        response.on_hover_text(told.join("\n"))
    };
    plate(ui, rect);
    let lit = open || response.hovered();
    if lit {
        painter.rect_filled(
            rect.shrink(3.0),
            CornerRadius::same(theme::CONTROL_RADIUS),
            theme::wash_hover(),
        );
    }
    let ink = if lit { theme::ink() } else { theme::ink_3() };
    let inner = rect.shrink2(vec2(text.pad, 0.0));
    let mut bar = inner.x_range();
    let middle = if form == Legend::Under {
        // Its name and the chevron of a list, then the gradient, on a line
        let middle = rect.center().y;
        let left = inner.left();
        painter.galley(Pos2::new(left, middle - head.y / 2.0), name(ink), ink);
        widgets::chevron(
            &painter,
            Pos2::new(left + head_width - CHEVRON / 2.0, middle),
            ink,
        );
        bar.min += head_width + LegendText::STRIP_GAP;
        middle
    } else {
        // Its name and the chevron of a list, centered over the gradient
        let left = rect.center().x - head_width / 2.0;
        let top = rect.top() + hud::CELL_TOP;
        painter.galley(Pos2::new(left, top), name(ink), ink);
        widgets::chevron(
            &painter,
            Pos2::new(left + head_width - CHEVRON / 2.0, top + head.y / 2.0),
            ink,
        );
        // The gradient between its ends, where the telemetry has its values
        top + head.y + hud::NAME_GAP + value_height / 2.0
    };
    if let (Legend::Whole, Some([low, high])) = (form, texts.ends.clone()) {
        let y = |galley: &egui::Galley| middle - galley.size().y / 2.0;
        bar.min += low.size().x + BESIDE;
        bar.max -= high.size().x + BESIDE;
        let at = Pos2::new(inner.left(), y(&low));
        painter.galley(at, low, theme::ink_2());
        let at = Pos2::new(bar.max + BESIDE, y(&high));
        painter.galley(at, high, theme::ink_2());
    }
    let bar = Rect::from_x_y_ranges(bar, middle - BAR.y / 2.0..=middle + BAR.y / 2.0);
    if flat {
        painter.rect_filled(bar, 0.0, ramp(0.5));
    } else {
        paint_ramp(&painter, bar, drawn_by.low_matters());
    }
    // The value at the playhead, as a mark across the gradient
    if let Some(now) = now {
        let level = if flat {
            0.5
        } else {
            ((now - lo) / (hi - lo)).clamp(0.0, 1.0)
        };
        let mark = Rect::from_center_size(
            Pos2::new(bar.left() + bar.width() * level, middle),
            vec2(3.0, BAR.y + 8.0),
        );
        painter.rect(
            mark,
            CornerRadius::same(1),
            theme::ink(),
            Stroke::new(1.0, theme::panel()),
            egui::StrokeKind::Outside,
        );
    }
    let labels: Vec<&str> = offered.iter().map(|by| by.label()).collect();
    let selected = offered.iter().position(|&by| by == drawn_by).unwrap_or(0);
    let picked = theme::window(ui, |ui| {
        widgets::dropdown_list(ui, &response, popup, &labels, selected, rect.width())
    });
    if let Some(index) = picked {
        view.color_by = offered[index];
    }
}

/// The plate under a control: as the other overlays
fn plate(ui: &Ui, rect: Rect) {
    ui.painter().rect(
        rect,
        CornerRadius::same(theme::CONTROL_RADIUS + 3),
        theme::overlay(),
        Stroke::new(1.0, theme::line()),
        egui::StrokeKind::Inside,
    );
}

/// Under a control, close: it lies on the map rather than floats over it
const CONTROL_SHADOW: egui::epaint::Shadow = egui::epaint::Shadow {
    offset: [0, 1],
    blur: 4,
    spread: 0,
    color: Color32::from_black_alpha(60),
};

/// The solid plate of a control, raised over the map
fn control_plate(ui: &Ui, rect: Rect) {
    let radius = CornerRadius::same(theme::CONTROL_RADIUS + 3);
    ui.painter().add(CONTROL_SHADOW.as_shape(rect, radius));
    ui.painter().rect(
        rect,
        radius,
        theme::panel(),
        Stroke::new(1.0, theme::line()),
        egui::StrokeKind::Inside,
    );
}

/// A button over its plate: washed under the pointer, `lit` in the accent
fn button(ui: &Ui, rect: Rect, id: &str, tooltip: &str) -> egui::Response {
    let response = ui
        .interact(rect, ui.scope_id().with(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip);
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    if response.hovered() || open {
        ui.painter().rect_filled(
            rect.shrink(3.0),
            CornerRadius::same(theme::CONTROL_RADIUS),
            theme::wash_hover(),
        );
    }
    response
}

fn icon_button(
    ui: &Ui,
    rect: Rect,
    id: &str,
    icon: Icon,
    tooltip: &str,
    lit: bool,
) -> egui::Response {
    let response = button(ui, rect, id, tooltip);
    let ink = if lit {
        theme::accent()
    } else if response.hovered() {
        theme::ink()
    } else {
        theme::ink_2()
    };
    icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
        icon,
        ink,
    );
    response
}

fn text_button(ui: &Ui, rect: Rect, id: &str, text: &str, tooltip: &str) -> egui::Response {
    let response = button(ui, rect, id, tooltip);
    let ink = if response.hovered() {
        theme::ink()
    } else {
        theme::ink_2()
    };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        theme::mono(12.0),
        ink,
    );
    response
}

/// The compass, round: its needle points north on the map, flat on the screen however the map
/// is tilted. A click turns the map north up.
#[profiling::function]
fn compass(ui: &mut Ui, view: &mut MapView, rect: Rect) {
    let Some(yaw) = view.scene.heading() else {
        return;
    };
    let (center, radius) = (rect.center(), SIDE / 2.0);
    let response = ui
        .interact(rect, ui.scope_id().with("map_compass"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Face north");
    if response.clicked() {
        view.scene.face_north();
    }
    let painter = ui.painter();
    painter.add(CONTROL_SHADOW.as_shape(rect, CornerRadius::same(radius as u8)));
    painter.circle(
        center,
        radius - 0.5,
        theme::panel(),
        Stroke::new(1.0, theme::line()),
    );
    if response.hovered() {
        painter.circle_filled(center, radius - 3.0, theme::wash_hover());
    }
    // The north and the east, turned by where the camera looks
    let (sin, cos) = yaw.sin_cos();
    let north = Vec2::new(-sin, -cos);
    let east = Vec2::new(cos, -sin);
    let (long, wide) = (radius - 5.0, 3.5);
    let tip = center + north * long;
    let tail = center - north * long;
    let (west_side, east_side) = (center - east * wide, center + east * wide);
    // Clockwise on the screen, as egui fills them
    painter.add(Shape::convex_polygon(
        vec![tip, east_side, west_side],
        theme::error(),
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![tail, west_side, east_side],
        theme::ink_3(),
        Stroke::NONE,
    ));
}

/// Between two credits on a line
const CREDITS_GAP: f32 = 8.0;

/// The credits of the map's sources, written small along the bottom of the map as web maps
/// write them, in the margin under its overlays and up to their right edge: nothing moves for
/// them. On one line whatever the map's width, the map's own first and the imagery's last: the
/// first with no room for all of it is cut short, and those after it left out; all of them are
/// told over the one cut.
struct Credits {
    /// The size of their text, and the height of their line
    size: f32,
    height: f32,
}

impl Credits {
    /// Those of `servers` in `map`; none without a source
    fn of(ui: &Ui, map: Rect, servers: &[TileServer]) -> Option<Credits> {
        if servers.is_empty() {
            return None;
        }
        let size = if margin(map) >= 16.0 { 10.0 } else { 9.0 };
        let line = ui.painter().layout_no_wrap(
            servers[0].credit.clone(),
            theme::body(size),
            egui::Color32::PLACEHOLDER,
        );
        Some(Credits {
            size,
            height: line.size().y,
        })
    }

    /// The credits that hold on a line of `room`, in `color`, each with which it is among
    /// them, the map's own first, and whether some are left out: the last is then cut short,
    /// or ends as one cut short when all of it holds but nothing of the next
    fn line(
        &self,
        ui: &Ui,
        servers: &[TileServer],
        room: f32,
        color: egui::Color32,
    ) -> (Vec<(usize, std::sync::Arc<egui::Galley>)>, bool) {
        let painter = ui.painter();
        let lay = |text: String, width: f32| {
            let mut job =
                egui::text::LayoutJob::simple_singleline(text, theme::body(self.size), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(width);
            painter.layout_job(job)
        };
        let mut left = room;
        let mut line = Vec::new();
        for (index, server) in servers.iter().rev().enumerate() {
            let galley = lay(server.credit.clone(), left);
            let after = left - galley.size().x - CREDITS_GAP;
            let last = index + 1 == servers.len();
            if galley.elided {
                line.push((index, galley));
                return (line, true);
            }
            // No room to tell anything of the next
            if !last && after < 3.0 * self.size {
                line.push((index, lay(format!("{}…", server.credit), left)));
                return (line, true);
            }
            line.push((index, galley));
            left = after;
        }
        (line, false)
    }

    /// The room they take at the bottom of the map: its margin `m`, or more when they are
    /// higher than it
    fn strip(&self, m: f32) -> f32 {
        if self.height <= m {
            m
        } else {
            self.height + 2.0
        }
    }

    /// How far the overlays rise for them
    fn lift(&self, m: f32) -> f32 {
        self.strip(m) - m
    }

    /// Over the land without a plate: each letter over a darker one, to read over the imagery.
    /// Each one a link to its page, if it has one.
    #[profiling::function]
    fn written(&self, ui: &mut Ui, map: Rect, servers: &[TileServer]) {
        let m = margin(map);
        let room = map.width() - 2.0 * m;
        let halo = theme::panel().gamma_multiply(0.75);
        let line = |color| self.line(ui, servers, room, color).0;
        let (under, plain, lit) = (line(halo), line(theme::ink_2()), line(theme::ink()));
        let (_, cut) = self.line(ui, servers, room, theme::ink_2());
        let servers: Vec<&TileServer> = servers.iter().rev().collect();
        let all = servers
            .iter()
            .map(|server| server.credit.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        // In the middle of their room, from the right edge
        let top = map.bottom() - (self.strip(m) + self.height) / 2.0;
        let mut right = map.right() - m;
        for (place, (index, galley)) in plain.iter().enumerate().rev() {
            let size = galley.size();
            let at = Pos2::new(right - size.x, top + (self.height - size.y) / 2.0);
            let rect = Rect::from_min_size(at, size);
            right = rect.left() - CREDITS_GAP;
            let server = servers[*index];
            let link = !server.credit_url.is_empty();
            let sense = if link { Sense::click() } else { Sense::hover() };
            let id = ui.scope_id().with(("map_credit", *index));
            let response = ui.interact(rect.expand2(vec2(CREDITS_GAP / 2.0, 0.0)), id, sense);
            let painter = ui.painter();
            for offset in [
                vec2(-1.0, 0.0),
                vec2(1.0, 0.0),
                vec2(0.0, -1.0),
                vec2(0.0, 1.0),
            ] {
                painter.galley(rect.min + offset, under[place].1.clone(), halo);
            }
            if link && response.hovered() {
                painter.galley(rect.min, lit[place].1.clone(), theme::ink());
            } else {
                painter.galley(rect.min, galley.clone(), theme::ink_2());
            }
            // All of them over the one cut short
            let response = if cut && place + 1 == plain.len() {
                response.on_hover_text(all.as_str())
            } else {
                response
            };
            if !link {
                continue;
            }
            let text = server.credit.clone();
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &text));
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab(server.credit_url.clone()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::map::{MapSources, MapView};

    /// A frame of the map's controls, with a click there if any
    fn frame(ctx: &egui::Context, view: &mut MapView, map: Rect, click: Option<Pos2>) {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0))),
            ..Default::default()
        };
        if let Some(at) = click {
            input.events.push(egui::Event::PointerMoved(at));
            for pressed in [true, false] {
                input.events.push(egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
        }
        let mut output = ctx.run_ui(input, |ui| {
            let present = Present::in_flight(&FlightLog::new(Default::default()));
            controls(ui, view, map, &[], &present);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn the_layers_know_what_the_flight_has() {
        use dronerefly_model::{Event, EventOrigin, FlightData, Frames, LogMeta, Series, Severity};

        let none = Present::in_flight(&FlightLog::new(FlightData::default()));
        assert!(!none.photos && !none.obstacles && !none.traffic);
        assert!(!none.battery && !none.attitude && !none.gimbal && !none.sticks);

        let values = |value| Series::F32(vec![value; 2]);
        let present = Present::in_flight(&FlightLog::new(FlightData::from_frames(
            LogMeta::default(),
            Frames {
                t: vec![0.0, 1.0],
                series: [
                    (Channel::Obstacle(Direction::Left), values(5.0)),
                    // Sent, and never known
                    (Channel::Gimbal(Angle::Pitch), values(f32::NAN)),
                    // The charge alone makes no bar
                    (
                        Channel::Battery(BatteryId::Total, BatteryChannel::ChargeLevel),
                        values(80.0),
                    ),
                ]
                .into(),
                events: vec![Event {
                    t: 0.5,
                    kind: EventKind::Photo,
                    severity: Severity::Info,
                    message: None,
                    value: None,
                    count: 1,
                    origin: EventOrigin::Recorded,
                }],
                ..Frames::default()
            },
        )));
        assert!(present.photos && present.obstacles);
        assert!(!present.gimbal && !present.battery);
    }

    #[test]
    fn the_layers_panel_stays_open_while_one_of_its_lists_is() {
        let ctx = egui::Context::default();
        let mut view = MapView::new(&ctx, &MapSources::none());
        let map = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0));
        // Where the layers' button is in the stack
        let m = margin(map);
        let mut top = map.top() + m;
        let mut button = Rect::NOTHING;
        for control in stack(stack_room(map, &[]), MapControls::default()) {
            let rect = Rect::from_min_size(
                Pos2::new(map.right() - m - SIDE, top),
                vec2(SIDE, control.height()),
            );
            if control == Control::Layers {
                button = rect;
            }
            top += control.height() + GAP;
        }
        let away = Pos2::new(100.0, 700.0);
        frame(&ctx, &mut view, map, None);
        frame(&ctx, &mut view, map, Some(button.center()));
        assert!(view.layers_open);
        // A list of its open: a click outside the panel is for the list
        egui::Popup::open_id(&ctx, egui::Id::unique("a list"));
        frame(&ctx, &mut view, map, Some(away));
        assert!(view.layers_open);
        // No list open: a click outside closes it
        egui::Popup::close_all(&ctx);
        frame(&ctx, &mut view, map, None);
        frame(&ctx, &mut view, map, Some(away));
        assert!(!view.layers_open);
    }

    #[test]
    fn the_legend_names_what_the_track_shows_and_a_click_on_it_opens_the_list() {
        use dronerefly_model::{Channel, FlightData, FlightLog, Frames, LogMeta, Series};
        use std::sync::Arc;

        let series = |values: [f32; 4]| Series::F32(values.to_vec());
        let flight = Arc::new(FlightLog::new(FlightData::from_frames(
            LogMeta::default(),
            Frames {
                t: vec![0.0, 1.0, 2.0, 3.0],
                series: [
                    (Channel::Latitude, series([45.0, 45.001, 45.002, 45.003])),
                    (Channel::Longitude, series([6.0; 4])),
                    (Channel::HorizontalSpeed, series([0.0, 4.0, 8.0, 2.0])),
                ]
                .into(),
                ..Frames::default()
            },
        )));
        let ctx = egui::Context::default();
        let mut view = MapView::new(&ctx, &MapSources::none());
        // Asked for the radio link, which this flight has nothing of: by the speed
        view.track = Some(super::super::Track::new(&flight, None, ColorBy::Signal));
        let map = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0));
        let frame = |view: &mut MapView, click: Option<Pos2>, wider: &[(Rect, Vec<Rect>)]| {
            let mut input = egui::RawInput {
                screen_rect: Some(map),
                ..Default::default()
            };
            if let Some(at) = click {
                input.events.push(egui::Event::PointerMoved(at));
                for pressed in [true, false] {
                    input.events.push(egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    });
                }
            }
            let mut drawn = None;
            let mut output = ctx.run_ui(input, |ui| {
                let units = Units::default();
                let at = legend_where(ui, view, units, map, &[], wider);
                if let Some((form, rect)) = at {
                    legend(ui, view, 1.0, units, map, form, rect);
                }
                drawn = at.map(|(_, rect)| rect);
            });
            output.textures_delta.clear();
            drawn
        };
        // In the bottom-right corner, within the margin
        let rect = frame(&mut view, None, &[]).expect("a legend");
        assert_eq!(
            rect.right_bottom(),
            map.right_bottom() - Vec2::splat(margin(map))
        );
        // A click on it opens the list of what the flight has
        assert!(!egui::Popup::is_any_open(&ctx));
        frame(&mut view, Some(rect.center()), &[]);
        frame(&mut view, None, &[]);
        assert!(egui::Popup::is_any_open(&ctx));
        egui::Popup::close_all(&ctx);
        // Short, in the same corner, where a wider map had no room for the whole of it: the
        // smaller overlays of a narrower map don't bring back the values at its ends
        let wide = Rect::from_min_size(Pos2::ZERO, vec2(1024.0, 800.0));
        let across = Rect::from_min_max(
            wide.left_bottom() + vec2(300.0, -80.0),
            wide.right_bottom() - vec2(120.0, 16.0),
        );
        let short = frame(&mut view, None, &[(wide, vec![across])]).expect("a legend");
        assert!(short.width() < rect.width());
        assert_eq!(short.right_bottom(), rect.right_bottom());
        // Whole again when the wider map had the room
        let whole = frame(&mut view, None, &[(wide, vec![])]).expect("a legend");
        assert_eq!(whole, rect);
        // None when switched off
        view.legend = false;
        assert_eq!(frame(&mut view, None, &[]), None);
    }

    #[test]
    fn the_compass_and_the_legend_leave_the_line_of_the_telemetry_together() {
        use dronerefly_model::{Angle, Channel, FlightData, FlightLog, Frames, LogMeta, Series};
        use std::sync::Arc;

        let series = |values: [f32; 4]| Series::F32(values.to_vec());
        let flight = Arc::new(FlightLog::new(FlightData::from_frames(
            LogMeta::default(),
            Frames {
                t: vec![0.0, 1.0, 2.0, 3.0],
                series: [
                    (Channel::Latitude, series([45.0, 45.001, 45.002, 45.003])),
                    (Channel::Longitude, series([6.0; 4])),
                    (Channel::HorizontalSpeed, series([0.0, 4.0, 8.0, 2.0])),
                    (Channel::Attitude(Angle::Pitch), series([0.0; 4])),
                    (Channel::Attitude(Angle::Roll), series([0.0; 4])),
                    (Channel::Attitude(Angle::Yaw), series([0.0; 4])),
                ]
                .into(),
                ..Frames::default()
            },
        )));
        let ctx = egui::Context::default();
        let mut view = MapView::new(&ctx, &MapSources::none());
        view.track = Some(super::super::Track::new(&flight, None, ColorBy::Speed));
        let channels = dronerefly_session::Channels {
            flight: &flight,
            ground: None,
        };
        // Whether the compass and the legend are on the line of the telemetry, on a map so wide;
        // none where the map is too narrow for the compass
        let mut on_line = |width: f32| {
            let map = Rect::from_min_size(Pos2::ZERO, vec2(width, 800.0));
            let input = egui::RawInput {
                screen_rect: Some(map),
                ..Default::default()
            };
            let mut found = None;
            let mut output = ctx.run_ui(input, |ui| {
                let units = Units::default();
                let row = bottom_row(ui, &mut view, channels, 1.0, units, map).drawn;
                // The telemetry, then the compass, then the legend; the legend under the
                // telemetry where the compass has left
                let [telemetry, compass, legend] = row[..] else {
                    let [telemetry, legend] = row[..] else {
                        panic!("the telemetry and the legend");
                    };
                    assert!(legend.top() > telemetry.bottom());
                    found = Some(None);
                    return;
                };
                // Under the telemetry, in the middle, when not on its line
                let under = legend.top() > telemetry.bottom();
                if under {
                    assert_eq!(legend.center().x, telemetry.center().x);
                }
                found = Some(Some((compass.bottom() == telemetry.bottom(), !under)));
            });
            output.textures_delta.clear();
            found.expect("a bottom")
        };
        let all: Vec<Option<(bool, bool)>> =
            (40..=300).rev().map(|w| on_line(w as f32 * 5.0)).collect();
        // The compass leaves a narrow map, and doesn't come back on a narrower one
        assert!(all.last().unwrap().is_none());
        assert!(all
            .windows(2)
            .all(|pair| pair[0].is_some() || pair[1].is_none()));
        let rows: Vec<(bool, bool)> = all.into_iter().flatten().collect();
        // The compass on the line with the legend, over it when the legend is under it
        assert!(rows.iter().all(|(compass, legend)| compass == legend));
        // On the line of a wide map, off it on a narrow one, and never back on it on a
        // narrower one
        assert_eq!(
            (rows[0], rows[rows.len() - 1]),
            ((true, true), (false, false))
        );
        assert!(rows.windows(2).all(|pair| pair[0].0 || !pair[1].0));
    }

    #[test]
    fn a_low_map_keeps_the_telemetry_alone_and_a_narrow_one_the_legend_with_it() {
        use dronerefly_model::{
            Angle, Channel, FlightData, FlightLog, Frames, LogMeta, Series, Stick,
        };
        use std::sync::Arc;

        let series = |values: [f32; 4]| Series::F32(values.to_vec());
        let flight = Arc::new(FlightLog::new(FlightData::from_frames(
            LogMeta::default(),
            Frames {
                t: vec![0.0, 1.0, 2.0, 3.0],
                series: [
                    (Channel::Latitude, series([45.0, 45.001, 45.002, 45.003])),
                    (Channel::Longitude, series([6.0; 4])),
                    (Channel::HorizontalSpeed, series([0.0, 4.0, 8.0, 2.0])),
                    (Channel::Attitude(Angle::Pitch), series([0.0; 4])),
                    (Channel::Attitude(Angle::Roll), series([0.0; 4])),
                    (Channel::Attitude(Angle::Yaw), series([0.0; 4])),
                    (Channel::Stick(Stick::Yaw), series([0.0, 0.5, -0.5, 0.0])),
                ]
                .into(),
                ..Frames::default()
            },
        )));
        let ctx = egui::Context::default();
        let mut view = MapView::new(&ctx, &MapSources::none());
        view.track = Some(super::super::Track::new(&flight, None, ColorBy::Speed));
        let channels = dronerefly_session::Channels {
            flight: &flight,
            ground: None,
        };
        // How many parts the bottom of a map of that size shows, its legend among them, and
        // whether it is too low for more than the telemetry
        let mut parts = |width: f32, height: f32| {
            let map = Rect::from_min_size(Pos2::ZERO, vec2(width, height));
            let input = egui::RawInput {
                screen_rect: Some(map),
                ..Default::default()
            };
            let mut parts = (0, (false, false));
            let mut output = ctx.run_ui(input, |ui| {
                let units = Units::default();
                let row = bottom_row(ui, &mut view, channels, 1.0, units, map);
                parts = (row.drawn.len(), (row.small.low, row.small.narrow));
            });
            output.textures_delta.clear();
            parts
        };
        // The telemetry, the compass, the sticks and the legend, beside or over one another
        assert_eq!(parts(1200.0, 800.0), (4, (false, false)));
        assert_eq!(parts(320.0, 600.0), (4, (false, false)));
        // Down to a bottom of two fifths of the height
        assert_eq!(parts(1200.0, 300.0), (4, (false, false)));
        // The sticks keep the middle: the compass leaves where they would cover it
        assert_eq!(parts(300.0, 600.0), (4, (false, false)));
        assert_eq!(parts(280.0, 600.0), (3, (false, false)));
        assert_eq!(parts(220.0, 600.0), (3, (false, false)));
        // The telemetry alone on a low map, wide or narrow: the legend leaves with them, and
        // the gimbal
        assert_eq!(parts(1200.0, 250.0), (1, (true, false)));
        assert_eq!(parts(320.0, 250.0), (1, (true, false)));
        // The telemetry and the legend on a narrow one, where the compass and the sticks
        // don't hold side by side: the gimbal leaves with them
        assert_eq!(parts(210.0, 600.0), (2, (false, true)));
    }

    #[test]
    fn the_legend_is_on_the_line_of_the_telemetry_or_over_what_leaves_it_no_room() {
        let map = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0));
        let m = margin(map);
        let bottom = map.bottom() - m;
        let size = |form: Legend| match form {
            Legend::Whole => vec2(160.0, 50.0),
            Legend::Short => vec2(90.0, 50.0),
            Legend::Under => vec2(140.0, 24.0),
        };
        let telemetry =
            |x: std::ops::RangeInclusive<f32>| Rect::from_x_y_ranges(x, bottom - 50.0..=bottom);
        // Beside the telemetry, their bottoms on a line, in the corner
        let (form, rect) = legend_place(map, &[telemetry(300.0..=700.0)], size, true).unwrap();
        assert_eq!(
            (form, rect.right(), rect.bottom()),
            (Legend::Whole, 1000.0 - m, bottom)
        );
        // Short where the whole would be on the telemetry, which keeps its place
        let (form, rect) = legend_place(map, &[telemetry(300.0..=850.0)], size, true).unwrap();
        assert_eq!((form, rect.bottom()), (Legend::Short, bottom));
        // Short as well with the room for the whole, where a wider map had it short
        let (form, rect) = legend_place(map, &[telemetry(300.0..=700.0)], size, false).unwrap();
        assert_eq!((form, rect.bottom()), (Legend::Short, bottom));
        // A strip at the bottom of the map, centered, when the telemetry goes across it: the
        // telemetry rises for it
        let across = telemetry(m..=1000.0 - m);
        let (form, rect) = legend_place(map, &[across], size, true).unwrap();
        assert_eq!(
            (form, rect.center().x, rect.bottom()),
            (Legend::Under, 500.0, bottom)
        );
        // Nowhere on a map with no room for it
        let small = Rect::from_min_size(Pos2::ZERO, vec2(80.0, 800.0));
        assert_eq!(legend_place(small, &[], size, true), None);
    }

    #[test]
    fn the_credits_are_written_in_the_margin_on_one_line_cut_short_on_a_narrow_map() {
        let ctx = egui::Context::default();
        let servers = [
            TileServer::open_free_map(),
            TileServer::esri_world_imagery(),
        ];
        // The size of their text, how far the overlays rise for them, how many are written
        // and whether the last is cut short
        let credits = |width: f32, height: f32, servers: &[TileServer]| {
            let map = Rect::from_min_size(Pos2::ZERO, vec2(width, height));
            let mut credits = None;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                credits = Credits::of(ui, map, servers).map(|credits| {
                    let room = map.width() - 2.0 * margin(map);
                    let (line, cut) = credits.line(ui, servers, room, theme::ink());
                    let width: f32 = line.iter().map(|(_, galley)| galley.size().x).sum();
                    assert!(width <= room);
                    (credits.size, credits.lift(margin(map)), line.len(), cut)
                });
            });
            output.textures_delta.clear();
            credits
        };
        // On a line in the margin, smaller in a lower one: nothing rises
        let all = servers.len();
        assert_eq!(
            credits(1500.0, 1000.0, &servers),
            Some((10.0, 0.0, all, false))
        );
        assert_eq!(
            credits(900.0, 600.0, &servers),
            Some((9.0, 0.0, all, false))
        );
        // On one line on a narrow map as well: cut short, within the map
        let (_, _, written, cut) = credits(300.0, 1000.0, &servers).unwrap();
        assert!(written >= 1 && cut);
        // None without a source
        assert_eq!(credits(1500.0, 1000.0, &[]), None);
    }

    #[test]
    fn a_small_map_keeps_fit_and_the_layers_and_leaves_out_the_zoom_first() {
        use Control::*;
        let all = MapControls::default();
        assert_eq!(
            stack(400.0, all),
            vec![Zoom, Fit, Camera, Layers, Dimension, Compass]
        );
        // No room for the zoom's two buttons
        assert_eq!(
            stack(200.0, all),
            vec![Fit, Camera, Layers, Dimension, Compass]
        );
        assert_eq!(stack(150.0, all), vec![Fit, Layers, Dimension, Compass]);
        assert_eq!(stack(60.0, all), vec![Fit, Layers]);
        assert_eq!(stack(0.0, all), vec![Fit, Layers]);
    }

    #[test]
    fn the_controls_a_host_leaves_out_take_no_room() {
        use Control::*;
        let some = MapControls {
            zoom: false,
            layers: false,
            ..MapControls::default()
        };
        assert_eq!(stack(400.0, some), vec![Fit, Camera, Dimension, Compass]);
        let none = MapControls {
            zoom: false,
            fit: false,
            camera: false,
            layers: false,
            dimension: false,
            compass: false,
        };
        assert_eq!(stack(0.0, none), vec![]);
    }
}
