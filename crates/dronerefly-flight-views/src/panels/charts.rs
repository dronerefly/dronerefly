//! The charts, one per panel, which the user can tab, split and move. They share the time axis,
//! the pointer and the playhead: zooming one zooms them all, hovering one shows its time on all.
//! A click moves the playhead, a drag of the playhead line scrubs; the wheel and a drag elsewhere
//! zoom and pan the time, a double click shows it all. The charts open on a minute around the
//! playhead and, when it moves by playing or from outside them, follow it: it stays in the middle
//! and the lines move under it. The wheel widens or narrows the time they show. A click on a
//! line's name above a chart hides or shows that line.

use std::collections::HashSet;
use std::sync::Arc;

use dronerefly_flight_display::chart::{
    line_value, traces, two_packs, value_text, Pen, Trace, PACKS,
};
pub use dronerefly_flight_display::chart::{
    motor_hue, Chart, ChartOptions, LineSpec, LineStyle, Tone, ValueRange, Zone,
};
use dronerefly_flight_display::format::{lower_first, minutes, signed_clock};
use dronerefly_flight_display::states::{mode_at, span_at, Lane};
use dronerefly_flight_display::window::{decimals_for, following, within, Rescale, FOLLOW_SPAN};
use dronerefly_flight_display::Curves;
use dronerefly_model::{Channel, Flight};
use dronerefly_session::{Call, Channels, Session};
use egui::{Id, Stroke, Ui};
use egui_plot::{AxisHints, Line, Plot, PlotPoints, Points, Polygon};
use serde_json::json;

use super::states;
use super::ViewId;
use crate::theme::{self, Hue};
use crate::ui::icons::Icon;
use crate::ui::widgets;
use crate::units::Units;

/// Points drawn per point of width at most: more adds nothing visible
const POINTS_PER_PIXEL: f32 = 3.0;
/// How close to the playhead, in points, the pointer grabs it
const GRAB_DISTANCE: f32 = 5.0;
/// The height of the row of values above a chart, and with the choice of a pack
const VALUES_HEIGHT: f32 = 14.0;
const PACK_CHOICE_HEIGHT: f32 = 20.0;
/// How opaque the relief of the ground is under the height
const GROUND_FILL: f32 = 0.18;

/// What the charts share between frames
#[derive(Default)]
pub struct ChartsView {
    /// What they are drawn from
    curves: Curves,
    /// The top of the lanes shown that the scroll bar of a view asks for, from the next frame on
    lanes_top: Option<(ViewId, f64)>,
    /// The charts whose scale the user set, by dragging it: theirs to keep and to move up and
    /// down, until a double click or another flight
    scaled: HashSet<(ViewId, Chart)>,
    /// The time under the pointer, on any chart, last frame: every chart shows its values there
    hover: Option<f64>,
    /// The pointer was close enough to the playhead to grab it, last frame
    near_playhead: bool,
    /// The view whose playhead is being dragged
    scrubbing: Option<ViewId>,
    /// The viewport of its chart: a host may draw each view in a viewport of its own, whose
    /// input the others' passes don't have
    scrubbing_in: Option<egui::ViewportId>,
    /// What the charts see this frame, shown from the next one
    next_hover: Option<f64>,
    next_near_playhead: bool,
    /// The time shown around the playhead when following it, in seconds
    span: f64,
    /// The playhead and the time shown, last frame: what moved since
    playhead: Option<f64>,
    width: Option<f64>,
    /// Where the charts last sent the playhead: they don't follow a move of their own
    seeked: Option<f64>,
    /// What the charts see this frame, kept for the next one
    next_playhead: Option<f64>,
    next_width: Option<f64>,
    /// The time the charts show, from the last frame one was drawn in
    shown: Option<(f64, f64)>,
    next_shown: Option<(f64, f64)>,
}

impl ChartsView {
    /// The time the charts show, from `from` to `to` seconds: the last a chart showed, else the
    /// span they follow the playhead with, around it
    pub fn time_shown(&self, flight: &Arc<Flight>, playhead: f64) -> (f64, f64) {
        let same = self.curves.is_of(flight);
        match self.shown.filter(|_| same) {
            Some(shown) => shown,
            None => {
                let span = if same { self.span } else { FOLLOW_SPAN };
                following(playhead, span.min(flight.end()), 0.0, flight.end())
            }
        }
    }

    /// Another flight starts unzoomed
    fn prepare(&mut self, flight: &Arc<Flight>, ground: Option<&Arc<Flight>>) {
        if self.curves.prepare(flight, ground) {
            self.scaled.clear();
            self.shown = None;
            self.span = FOLLOW_SPAN;
            self.playhead = None;
            self.width = None;
            self.seeked = None;
        }
    }

    /// Once every panel is drawn: what the charts saw becomes what they show. A chart drawn
    /// before the hovered one learns the time a frame late, so a change asks for one more.
    pub fn end_frame(&mut self, ctx: &egui::Context) {
        if self.next_hover != self.hover || self.next_near_playhead != self.near_playhead {
            ctx.request_repaint();
        }
        // A drag ended while its chart wasn't drawn, in the viewport whose input this is: in
        // another, its chart ends it once drawn, as the button's release draws it
        let same = self.scrubbing_in == Some(ctx.viewport_id());
        if same && !ctx.input(|i| i.pointer.primary_down()) {
            self.scrubbing = None;
        }
        if let Some(playhead) = self.next_playhead.take() {
            self.playhead = Some(playhead);
        }
        if let Some(width) = self.next_width.take() {
            self.width = Some(width);
        }
        if let Some(shown) = self.next_shown.take() {
            self.shown = Some(shown);
        }
        self.hover = self.next_hover.take();
        self.near_playhead = std::mem::take(&mut self.next_near_playhead);
    }
}

#[profiling::function]
#[expect(clippy::too_many_arguments, reason = "what a chart is drawn from")]
pub fn ui(
    ui: &mut Ui,
    view: &mut ChartsView,
    id: ViewId,
    options: &mut ChartOptions,
    session: &Session,
    ground: Option<&Arc<Flight>>,
    units: Units,
    calls: &mut Vec<Call>,
    pane: &mut Chart,
) {
    let Some(flight) = session.flight() else {
        return;
    };
    let chart = *pane;
    view.prepare(flight, ground);
    let channels = Channels {
        flight,
        ground: ground.map(|g| &**g),
    };
    let two_packs = two_packs(flight);
    let mut series = traces(chart, options, two_packs, channels, units);
    for line in &series {
        view.curves.ensure(line.channel, channels);
    }
    // The lines the user hid are only named above the chart, struck through
    let hidden: Vec<bool> = series
        .iter()
        .map(|s| s.drawn && options.hidden.contains(&s.channel.id()))
        .collect();
    let has_data = match chart {
        Chart::States => !view.curves.lanes.is_empty(),
        _ => series.iter().any(|s| view.curves.has(s.channel)),
    };
    if !has_data {
        let detail = if options.lines.is_some() || chart == Chart::Lines {
            "This log has none of the chart's channels".to_owned()
        } else {
            format!("This log has no {}", lower_first(chart.title()))
        };
        widgets::placeholder(ui, Icon::Chart, chart.title(), &detail);
        return;
    }

    let area = ui.max_rect();
    let start = 0.0;
    let end = flight.end();
    let playhead = session.playhead();
    let scrubbing = view.scrubbing.is_some();
    // The values shown: under the pointer, on any chart, else at the playhead
    let hover = view.hover.filter(|_| !scrubbing);
    let grab = view.near_playhead || scrubbing;
    // The time shown follows the playhead when it plays or moves from elsewhere, and from the
    // first frame, so that playing keeps the scale: not when the charts move it, under the pointer
    let duration = (end - start).max(f64::EPSILON);
    let moved = view.playhead.is_none_or(|p| p != playhead)
        && !view.seeked.is_some_and(|t| (t - playhead).abs() < 1e-9);
    let follow = (session.is_playing() || moved) && !scrubbing;
    view.next_playhead = Some(playhead);
    let window = follow.then(|| following(playhead, view.span.min(duration), start, end));
    // The vertical lines are known once the chart is drawn, but go under its curves: their place
    // is kept here, before them
    let lines = ui.painter().add(egui::Shape::Noop);

    ui.spacing_mut().item_spacing.y = 0.0;
    if chart != Chart::States && options.legend {
        let pack = match chart {
            Chart::Cells(pack) if two_packs => Some(pack),
            _ => None,
        };
        let (chosen, toggled) = legend(ui, &series, &hidden, channels, pack);
        if let Some(pack) = chosen {
            *pane = Chart::Cells(pack);
        }
        if let Some(channel) = toggled {
            let channel = channel.id();
            if !options.hidden.remove(&channel) {
                options.hidden.insert(channel);
            }
        }
    }
    for (line, hidden) in series.iter_mut().zip(&hidden) {
        line.drawn &= !hidden;
    }
    let scaled = view.scaled.contains(&(id, chart));
    // The scale the host set, or two of them for its lines of two units: worked out each frame
    // from what the time shown has, rather than fitted by the plot
    let right_drawn = series.iter().any(|s| s.right && s.drawn);
    let given_scale = options.range.is_some() || right_drawn;
    let left_quantity = series
        .iter()
        .find(|s| !s.right)
        .map(|s| s.channel.info().quantity);
    let from_si = move |value: f64| left_quantity.map_or(value, |q| units.convert(q, value));
    let rescale: std::rc::Rc<std::cell::Cell<Option<Rescale>>> = Default::default();
    // One group per flight, so that a new flight starts unzoomed
    let group = Id::unique(("charts", Arc::as_ptr(flight)));
    let plot = Plot::new(("chart", chart, Arc::as_ptr(flight)))
        .height(ui.available_height())
        .link_axis(group, [true, false])
        .default_x_bounds(start, end)
        // The time is zoomed and moved in the plot, held within the flight
        .allow_zoom([false, false])
        .allow_scroll([false, false])
        .allow_axis_zoom_drag([false, true])
        // Up and down once the scale is the user's: it no longer holds all the values by
        // itself. Grabbing the playhead drags it rather than the scale
        .allow_drag([false, !grab && scaled])
        .allow_boxed_zoom(false)
        .show_background(false)
        .show_crosshair(false)
        .grid_color(theme::line())
        .grid_spacing(egui::Rangef::new(14.0, 120.0))
        .custom_x_axes(vec![axis(AxisHints::new_x())
            .formatter(move |mark, _| signed_clock(mark.value - start))
            // Closer than the default, for charts side by side
            .label_spacing(egui::Rangef::new(40.0, 56.0))])
        .label_formatter(|_| None);
    let plot = if given_scale {
        let mut axes = vec![value_axis()];
        if right_drawn {
            let rescale = rescale.clone();
            axes.push(
                axis(AxisHints::new_y())
                    .placement(egui_plot::HPlacement::Right)
                    .formatter(move |mark, _| {
                        rescale.get().map_or_else(String::new, |scale| {
                            let decimals = decimals_for(scale.right.1 - scale.right.0);
                            format!("{:.*}", decimals, scale.to_right(mark.value))
                        })
                    })
                    .label_spacing(egui::Rangef::new(14.0, 20.0))
                    .min_thickness(36.0),
            );
        }
        plot.auto_bounds([false, false]).custom_y_axes(axes)
    } else if chart == Chart::States {
        // One lane per unit of the y axis, the first at the top, named above its bar: no axis
        // on the left, the bars take the whole width
        let count = view.curves.lanes.len();
        plot.default_y_bounds(0.0, count as f64)
            .show_grid([false, false])
            .show_axes([true, false])
    } else if let Some((low, high)) = chart.scale(flight, &series, units, view.curves.yaw_shown) {
        // Not only what the time shown has, so that the scale holds still as it moves
        let plot = plot.auto_bounds([false, false]).default_y_bounds(low, high);
        match chart {
            // In minutes and seconds, a line every minute or five as the time shown grows
            Chart::FlightTime => plot
                .y_grid_spacer(egui_plot::uniform_grid_spacer(|input| {
                    let span = input.bounds.1 - input.bounds.0;
                    if span > 1200.0 {
                        [60.0, 300.0, 900.0]
                    } else if span > 300.0 {
                        [30.0, 60.0, 300.0]
                    } else {
                        [10.0, 30.0, 60.0]
                    }
                }))
                .custom_y_axes(vec![value_axis().formatter(|mark, _| minutes(mark.value))]),
            // A line at each edge of the zones, a faint one every hundredth
            Chart::CellImbalance => plot
                .y_grid_spacer(egui_plot::uniform_grid_spacer(|_| [0.01, 0.05, 0.1]))
                .custom_y_axes(vec![
                    value_axis().formatter(|mark, _| format!("{:.2}", mark.value))
                ]),
            _ => plot.custom_y_axes(vec![value_axis()]),
        }
    } else {
        plot.auto_bounds([false, true])
            .custom_y_axes(vec![value_axis()])
    };
    // The charts whose scale holds the values of the time shown, until the user sets it
    let fitted = !scaled
        && !given_scale
        && !matches!(
            chart,
            Chart::States
                | Chart::FlightTime
                | Chart::Battery
                | Chart::Obstacles
                | Chart::CellImbalance
                | Chart::YawResponse
        );
    let lane_count = view.curves.lanes.len();
    let lanes_top = view
        .lanes_top
        .take_if(|(of, _)| *of == id)
        .map(|(_, top)| top);
    let response = plot.show(ui, |plot_ui| {
        // Before the time shown is set, which this would else undo
        if fitted {
            fit_values(plot_ui);
        }
        if let Some((from, to)) = time_shown(plot_ui, window, area, follow, grab, start, end) {
            plot_ui.set_plot_bounds_x(from..=to);
        }
        if chart == Chart::States {
            // As many lanes as fit at their least height, from the first one at first, scrolled
            // up and down here rather than by the plot: it would move them past the first or
            // the last before they are held back, and they would shake there
            let height = plot_ui.transform().frame().height();
            let shown = states::lanes_shown(height, lane_count);
            // Over the lanes or their scroll bar, which is over them
            let scroll = if plot_ui.response().contains_pointer() {
                plot_ui.ctx().input(|i| i.smooth_scroll_delta.y)
            } else {
                0.0
            };
            let top = lanes_top.unwrap_or(plot_ui.plot_bounds().max()[1])
                + f64::from(scroll / height.max(1.0)) * shown;
            // From the first lane, which stays at the top when they all fit
            let count = lane_count as f64;
            let top = top.clamp(shown.min(count), count);
            plot_ui.set_plot_bounds_y(top - shown..=top);
        }
        // The time shown: the one just set, where the plot still has the last frame's
        let bounds = plot_ui.plot_bounds();
        let (from, to) = window.unwrap_or((bounds.min()[0], bounds.max()[0]));
        let width = plot_ui.response().rect.width();
        let max = (width * POINTS_PER_PIXEL).max(64.0) as usize;
        // The bounds of the left scale this frame, which the plot tells from the next one on
        let mut given_left = None;
        if given_scale {
            let left = series.iter().filter(|s| s.drawn && !s.right);
            let data = view.curves.extent(left, (from, to), max, units);
            let range = options.range.unwrap_or_default();
            let low = range.min.map(from_si).or(data.map(|d| d.0));
            let high = range.max.map(from_si).or(data.map(|d| d.1));
            let last = plot_ui.plot_bounds();
            let mut left = (last.min()[1], last.max()[1]);
            if let (false, Some(low), Some(high)) = (scaled, low, high) {
                if high > low {
                    // The plot shows them from now on, but tells the last frame's until then
                    plot_ui.set_plot_bounds_y(low..=high);
                    left = (low, high);
                    given_left = Some(left);
                }
            }
            let right = series.iter().filter(|s| s.drawn && s.right);
            rescale.set(
                view.curves
                    .extent(right, (from, to), max, units)
                    .map(|right| Rescale { right, left }),
            );
        }
        let bounds = plot_ui.plot_bounds();
        let rescale = rescale.get();
        let drawn_at = |line: &Trace, value: f64| {
            let value = line_value(line, units, value);
            match (line.right, rescale) {
                (true, Some(scale)) => scale.to_left(value),
                _ => value,
            }
        };
        // Under the lines: the host's bands, else the chart's own
        let zones = match &options.zones {
            Some(zones) => zones
                .iter()
                .map(|zone| Zone {
                    from: from_si(zone.from),
                    to: from_si(zone.to),
                    ..*zone
                })
                .collect(),
            None => {
                let lines = series.iter().filter(|s| s.drawn && !s.right);
                let extent = || view.curves.extent(lines, (from, to), max, units);
                let highest = || extent().map_or(0.0, |(_, high)| high);
                // Past the top of the chart, however far its scale is dragged
                let ceiling = bounds.max()[1] + bounds.height();
                chart.zones(flight, units, highest, ceiling)
            }
        };
        for Zone {
            from: low,
            to: high,
            tone,
        } in zones
        {
            let color = match tone {
                Tone::Caution => theme::warning(),
                Tone::Danger => theme::error(),
            };
            plot_ui.polygon(
                Polygon::new(
                    "zone",
                    PlotPoints::new(vec![[from, low], [to, low], [to, high], [from, high]]),
                )
                .id(("zone", low.to_bits(), high.to_bits()))
                .fill_color(color.gamma_multiply(0.1))
                .stroke(egui::Stroke::NONE)
                .allow_hover(false),
            );
        }
        if options.zones.is_none() {
            for at in chart.limits(flight) {
                plot_ui.hline(
                    egui_plot::HLine::new("limit", at)
                        .id(("limit", at.to_bits()))
                        .color(theme::error().gamma_multiply(0.6))
                        .style(DASHED)
                        .allow_hover(false),
                );
            }
        }
        if chart == Chart::YawResponse {
            // Each turn measured: a band from the stick leaving the center to the heading
            // turning, under the lines, its delay at the top
            let (low, high) = (bounds.min()[1], bounds.max()[1]);
            let shown = view
                .curves
                .yaw_turns
                .iter()
                .filter(|turn| turn.t + turn.delay >= from && turn.t <= to);
            for turn in shown {
                let (start, end) = (turn.t, turn.t + turn.delay);
                plot_ui.polygon(
                    Polygon::new(
                        "turn",
                        PlotPoints::new(vec![[start, low], [end, low], [end, high], [start, high]]),
                    )
                    .id(("turn", start.to_bits()))
                    .fill_color(theme::hue(Hue::Pink).gamma_multiply(0.15))
                    .stroke(egui::Stroke::NONE)
                    .allow_hover(false),
                );
                let delay = egui::RichText::new(format!("{:.2} s", turn.delay))
                    .size(10.0)
                    .color(theme::ink_3());
                plot_ui.text(
                    egui_plot::Text::new("delay", egui_plot::PlotPoint::new(start, high), delay)
                        .id(("delay", start.to_bits()))
                        .anchor(egui::Align2::LEFT_TOP)
                        .allow_hover(false),
                );
            }
        }
        // The ground under the lines, filled down to the bottom of the chart: its scale holds
        // the ground's lowest, so that nothing is under it
        let bottom = given_left.map_or(bounds.min()[1], |(low, _)| low) as f32;
        let areas_first = series
            .iter()
            .filter(|s| s.pen == Pen::Area)
            .chain(series.iter().filter(|s| s.pen != Pen::Area));
        for line in areas_first.filter(|s| s.drawn) {
            let channel = line.channel;
            if line.right && rescale.is_none() {
                continue;
            }
            let color = match line.pen {
                Pen::Faint => theme::line_color(line.color).gamma_multiply(0.55),
                _ => theme::line_color(line.color),
            };
            let runs = view.curves.runs(channel, from, to, max);
            for (part, mut points) in runs.enumerate() {
                for point in &mut points {
                    point[1] = drawn_at(line, point[1]);
                }
                let width = match line.pen {
                    Pen::Solid => 1.5,
                    Pen::Thin | Pen::Area | Pen::Faint => 1.0,
                };
                let mut drawn = Line::new(channel.label(), PlotPoints::new(points))
                    .id(("line", channel.id(), part))
                    .color(color)
                    .width(width)
                    // The pyramid already thins the points: egui_plot's own bands draw
                    // steep segments thinner than flat ones
                    .allow_band(false)
                    .allow_hover(false);
                if line.pen == Pen::Area {
                    drawn = drawn.fill(bottom).fill_alpha(GROUND_FILL);
                }
                plot_ui.line(drawn);
            }
        }
        if let Some(t) = hover {
            for line in series.iter().filter(|s| s.drawn) {
                let channel = line.channel;
                let Some(value) = channels.value_at(channel, t).filter(|v| v.is_finite()) else {
                    continue;
                };
                plot_ui.points(
                    Points::new(channel.label(), vec![[t, drawn_at(line, value)]])
                        .id(("hover", channel.id()))
                        .color(theme::line_color(line.color))
                        .radius(3.5)
                        .allow_hover(false),
                );
            }
        }
    });
    let transform = response.transform;
    let frame = *transform.frame();
    // The wheel zooms the time shown, a double click shows it all: the width the charts follow
    // the playhead with from then on
    let width = transform.bounds().width();
    let expected = if follow {
        Some(view.span.min(duration))
    } else {
        view.width
    };
    // The scale dragged: the user's from then on, back to the chart's own with a double click
    let dragged_from = ui.input(|i| {
        (i.pointer.primary_down() && i.pointer.is_decidedly_dragging())
            .then(|| i.pointer.press_origin())
            .flatten()
    });
    if chart != Chart::States && dragged_from.is_some_and(|at| on_scale(at, area, frame)) {
        view.scaled.insert((id, chart));
    }
    if response.response.double_clicked() {
        view.scaled.remove(&(id, chart));
    }
    if follow && response.response.double_clicked() {
        view.span = duration;
    } else if expected.is_some_and(|w| (w - width).abs() > 1e-6 * duration) {
        view.span = width.clamp(1.0, duration);
    }
    view.next_width = Some(width);
    view.next_shown = Some((transform.bounds().min()[0], transform.bounds().max()[0]));
    let x_of = |t: f64| transform.position_from_point_x(t);
    let t_of = |x: f32| {
        transform
            .value_from_position(egui::pos2(x, frame.center().y))
            .x
    };

    // The pointer counts anywhere over the panel, values included, at the time under it
    let pointer = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|p| frame.x_range().contains(p.x) && ui.rect_contains_pointer(area));
    let near_playhead = pointer.is_some_and(|p| (p.x - x_of(playhead)).abs() <= GRAB_DISTANCE);
    if let Some(p) = pointer {
        view.next_hover = Some(t_of(p.x));
        // The values at that time beside the pointer, over the curves only
        if chart != Chart::States && frame.contains(p) && !scrubbing {
            let response = &response.response;
            let t = t_of(p.x);
            let time = signed_clock(t - start);
            // The mode too, whose name may not fit behind the lines
            let title = match mode_at(&view.curves.modes, t).filter(|_| options.modes) {
                Some(mode) => format!("{time}  {}", mode.label),
                None => time,
            };
            values_tooltip(response, chart, &series, channels, units, t, &title);
        }
    }
    view.next_near_playhead |= near_playhead;

    let mut seek = None;
    if response.response.clicked() {
        seek = response.response.interact_pointer_pos().map(|p| t_of(p.x));
    }
    // A press on the playhead drags it until the button is released, wherever the pointer goes
    if view.near_playhead && near_playhead && ui.input(|i| i.pointer.primary_pressed()) {
        view.scrubbing = Some(id);
        view.scrubbing_in = Some(ui.ctx().viewport_id());
    }
    if view.scrubbing == Some(id) {
        let (down, at) = ui.input(|i| (i.pointer.primary_down(), i.pointer.interact_pos()));
        match (down, at) {
            (true, Some(at)) => seek = Some(t_of(at.x)),
            _ => view.scrubbing = None,
        }
    }
    if scrubbing || near_playhead {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }

    // The pointer's line, and the playhead's over it
    let line = |x: f32, stroke: Stroke| {
        frame
            .x_range()
            .contains(x)
            .then(|| egui::Shape::vline(x, frame.y_range(), stroke))
    };
    let pointer_x = pointer.map(|p| p.x).or(hover.map(x_of));
    let width = if grab || near_playhead { 2.0 } else { 1.0 };
    let shapes: Vec<egui::Shape> = [
        pointer_x
            .filter(|_| !scrubbing)
            .and_then(|x| line(x, Stroke::new(1.0, theme::ink_4()))),
        line(x_of(playhead), Stroke::new(width, theme::ink())),
        (frame.x_range().contains(x_of(playhead)))
            .then(|| widgets::playhead_head(egui::pos2(x_of(playhead), frame.top()), theme::ink())),
    ]
    .into_iter()
    .flatten()
    .collect();
    // The spans of the states go under the lines, their names over them
    let shapes = if chart == Chart::States {
        let mut all = states::fills(&view.curves.lanes, &transform);
        all.extend(shapes);
        states::labels(
            &ui.painter().with_clip_rect(frame),
            &view.curves.lanes,
            &transform,
        );
        state_tooltip(
            &view.curves.lanes,
            &response.response,
            pointer,
            &t_of,
            &transform,
            start,
        );
        all
    } else if options.modes && options.zones.is_none() && !chart.has_zones() {
        let mut all = states::mode_bands(ui.painter(), &view.curves.modes, &transform);
        all.extend(shapes);
        all
    } else {
        shapes
    };
    ui.painter().set(lines, egui::Shape::Vec(shapes));
    if chart == Chart::States {
        let over = response.response.contains_pointer();
        let scrolling = over && ui.input(|i| i.smooth_scroll_delta.y != 0.0);
        let bar = response.response.id.with("lanes_scroll");
        // In the panel's margin, on its edge
        let edge = ui.clip_rect().right();
        if let Some(top) =
            states::scroll_bar(ui, bar, edge, &transform, lane_count, over, scrolling)
        {
            view.lanes_top = Some((id, top));
        }
    }

    if let Some(t) = seek {
        let t = t.clamp(start, end);
        view.seeked = Some(t);
        calls.push(Call::new("playback_seek", json!({ "t": t })));
    }
}

/// The value of each channel in its color at a time: the hovered one, else the playhead. The chart's name is on its tab. With the `pack` shown, the choice of the other,
/// returned once made. With several lines drawn, a click on one's name hides or shows it: the
/// channel clicked, returned. A hidden line keeps its value, struck through; the last line drawn
/// can't be hidden.
fn legend(
    ui: &mut Ui,
    series: &[Trace],
    hidden: &[bool],
    channels: Channels,
    pack: Option<u8>,
) -> (Option<u8>, Option<Channel>) {
    let mut chosen = None;
    let mut toggled = None;
    let has_values = |channel| channels.values(channel).is_some_and(|s| s.has_values());
    // The lines that can be hidden: drawn, with values, more than one
    let drawn = series
        .iter()
        .filter(|s| s.drawn && has_values(s.channel))
        .count();
    let visible = series
        .iter()
        .zip(hidden)
        .filter(|(s, hidden)| s.drawn && !**hidden && has_values(s.channel))
        .count();
    // A row of text, not of controls: as high as the text, right under the tab
    let previous = ui.spacing().interact_size.y;
    // Higher with the choice of the pack, a control
    let height = if pack.is_some() {
        PACK_CHOICE_HEIGHT
    } else {
        VALUES_HEIGHT
    };
    ui.spacing_mut().interact_size.y = height;
    ui.horizontal(|ui| {
        ui.set_height(height);
        ui.spacing_mut().item_spacing.x = 8.0;
        if let Some(pack) = pack {
            chosen = pack_choice(ui, pack);
            // Apart from the values, which belong to the pack chosen
            ui.add_space(8.0);
        }
        for (line, &hidden) in series.iter().zip(hidden) {
            let channel = line.channel;
            if !has_values(channel) {
                continue;
            }
            let toggles = line.drawn && drawn > 1;
            let keyed = widgets::keyed(
                ui,
                Some(theme::line_color(line.color)),
                hidden,
                &line.name,
                "",
            );
            // A hidden line can always come back; the last one shown stays
            if hidden || (toggles && visible > 1) {
                let verb = if hidden { "Show" } else { "Hide" };
                let response = ui
                    .interact(keyed.rect, keyed.id.with("toggle"), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("{verb} {}", line.name));
                if response.clicked() {
                    toggled = Some(channel);
                }
            }
        }
    });
    ui.spacing_mut().interact_size.y = previous;
    (chosen, toggled)
}

/// The choice of the pack whose cells are drawn. Returns the other once chosen.
fn pack_choice(ui: &mut Ui, shown: u8) -> Option<u8> {
    let names = PACKS.map(|(_, _, name)| name);
    let selected = PACKS
        .iter()
        .position(|(pack, ..)| *pack == shown)
        .unwrap_or(0);
    widgets::segmented_sized(ui, &names, selected, 11.0, PACK_CHOICE_HEIGHT)
        .map(|index| PACKS[index].0)
}

/// The values of the lines drawn at the time under the pointer, by their color and name, as
/// dashboards show them: the legend over the chart has only the names
fn values_tooltip(
    response: &egui::Response,
    chart: Chart,
    series: &[Trace],
    channels: Channels,
    units: Units,
    t: f64,
    title: &str,
) {
    let has_values = |channel| channels.values(channel).is_some_and(|s| s.has_values());
    let rows: Vec<(&Trace, String)> = (series.iter())
        .filter(|line| line.drawn && has_values(line.channel))
        .map(|line| (line, value_text(chart, line, channels, units, t)))
        .collect();
    if rows.is_empty() {
        return;
    }
    let rows: Vec<_> = (rows.into_iter())
        .map(|(line, value)| (theme::line_color(line.color), line.name.clone(), value))
        .collect();
    widgets::values_tooltip(response, title, &rows);
}

/// The value under the pointer, with its times, on the lanes of the states
fn state_tooltip(
    lanes: &[Lane],
    response: &egui::Response,
    pointer: Option<egui::Pos2>,
    t_of: &dyn Fn(f32) -> f64,
    transform: &egui_plot::PlotTransform,
    start: f64,
) {
    let Some(p) = pointer.filter(|p| transform.frame().contains(*p)) else {
        return;
    };
    let y = transform.value_from_position(p).y;
    let Some(span) = states::lane_at(y, lanes.len()).and_then(|i| span_at(&lanes[i], t_of(p.x)))
    else {
        return;
    };
    let text = format!(
        "{}  {} – {}",
        span.label,
        signed_clock(span.from - start),
        signed_clock(span.to - start)
    );
    // At once and while the pointer moves, not after it rests as egui's tooltips do
    egui::Tooltip::for_widget(response).at_pointer().show(|ui| {
        // On one line: the tooltip keeps the width of the last text, which may be narrower
        let text = egui::RichText::new(text)
            .font(theme::mono(11.0))
            .color(theme::ink());
        ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
    });
}

/// The one dash of every dashed line over a plot, limits, references and ranges alike, as
/// `egui::Shape::dashed_line(.., 4.0, 2.5)` draws them on the maps: 4 points on, a little less off
pub(crate) const DASHED: egui_plot::LineStyle = egui_plot::LineStyle::Dashed { length: 4.0 };

/// Tick labels small and quiet, in the mono font of the values
pub(crate) fn axis(hints: AxisHints<'_>) -> AxisHints<'_> {
    hints
        .tick_label_font(theme::mono(10.0))
        .tick_label_color(theme::ink_3())
}

/// The axis of the values, on the left
fn value_axis() -> AxisHints<'static> {
    axis(AxisHints::new_y())
        .label_spacing(egui::Rangef::new(14.0, 20.0))
        .min_thickness(36.0)
}

/// Whether a place of a chart's panel is on its scale: left of the plot's frame, beside it
fn on_scale(at: egui::Pos2, panel: egui::Rect, frame: egui::Rect) -> bool {
    (panel.left()..frame.left()).contains(&at.x) && frame.y_range().contains(at.y)
}

/// The time a chart shows this frame, moved here rather than by the plot, which would show it
/// past the start or the end of the flight for a frame before it is held back: the time
/// `window` sets when it follows the playhead, else the last frame's, zoomed by the wheel or a
/// drag of the time axis, and moved by a drag or a sideways scroll unless it follows or the
/// playhead is grabbed. `None` when the plot keeps its own.
fn time_shown(
    plot_ui: &egui_plot::PlotUi<'_>,
    window: Option<(f64, f64)>,
    panel: egui::Rect,
    follow: bool,
    grab: bool,
    start: f64,
    end: f64,
) -> Option<(f64, f64)> {
    let last = plot_ui.plot_bounds();
    let (last_from, last_to) = (last.min()[0], last.max()[0]);
    let known = last_from.is_finite() && last_to.is_finite() && last_to > last_from;
    let (mut from, mut to) = window.or(known.then_some((last_from, last_to)))?;
    let transform = plot_ui.transform();
    let frame = *transform.frame();
    let per_point = transform.dvalue_dpos()[0];
    let time_at = |x: f32| {
        transform
            .value_from_position(egui::pos2(x, frame.center().y))
            .x
    };
    let response = plot_ui.response();
    let (pointer, delta, wheel, scroll, axis_drag) = plot_ui.ctx().input(|i| {
        let dragging = i.pointer.primary_down() && i.pointer.is_decidedly_dragging();
        let axis_drag = i
            .pointer
            .press_origin()
            .filter(|at| dragging && at.y > frame.bottom() && panel.contains(*at));
        (
            i.pointer.hover_pos(),
            i.pointer.delta().x,
            i.zoom_delta_2d().x,
            i.smooth_scroll_delta.x,
            axis_drag,
        )
    });
    let mut shift = 0.0;
    let mut zoom = (1.0_f32, 0.0);
    if !follow && !grab && response.dragged_by(egui::PointerButton::Primary) {
        plot_ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        shift -= f64::from(response.drag_delta().x) * per_point;
    }
    if let Some(at) = axis_drag {
        zoom = (1.0 + (0.02 * delta).clamp(-1.0, 1.0), time_at(at.x));
    }
    if let (true, Some(at)) = (response.contains_pointer(), pointer) {
        if wheel != 1.0 {
            zoom = (zoom.0 * wheel, time_at(at.x));
        }
        if !follow {
            shift -= f64::from(scroll) * per_point;
        }
    }
    from += shift;
    to += shift;
    let (factor, center) = zoom;
    if factor != 1.0 && factor > 0.0 {
        from = center + (from - center) / f64::from(factor);
        to = center + (to - center) / f64::from(factor);
    }
    let shown = within(from, to, start, end);
    (window.is_some() || shown != (last_from, last_to)).then_some(shown)
}

/// Keeps a plot's scale on the values it is given. egui_plot stops fitting both axes for good
/// once the time shown is scrolled, though only the time moved: the scale then stays the one
/// of the values shown at that time, and those of another time go out of the chart. Its time
/// axis is left as it is.
fn fit_values(plot_ui: &mut egui_plot::PlotUi<'_>) {
    let fitted = plot_ui.auto_bounds();
    plot_ui.set_auto_bounds([fitted.x, true]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::Pane;

    #[test]
    fn a_drag_is_on_the_scale_left_of_the_plot_beside_it() {
        let panel = egui::Rect::from_min_max(egui::pos2(100.0, 50.0), egui::pos2(700.0, 400.0));
        let frame = egui::Rect::from_min_max(egui::pos2(136.0, 80.0), egui::pos2(700.0, 380.0));
        assert!(on_scale(egui::pos2(118.0, 200.0), panel, frame));
        // On the plot, on the values over it, on the times under it, on the panel beside
        assert!(!on_scale(egui::pos2(300.0, 200.0), panel, frame));
        assert!(!on_scale(egui::pos2(118.0, 60.0), panel, frame));
        assert!(!on_scale(egui::pos2(118.0, 390.0), panel, frame));
        assert!(!on_scale(egui::pos2(90.0, 200.0), panel, frame));
    }

    #[test]
    fn the_scale_holds_the_values_shown_after_the_time_is_scrolled() {
        let ctx = egui::Context::default();
        // A frame of a chart as ours, with values from `low` up, and its scale
        let frame = |events: Vec<egui::Event>, low: f64| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut scale = (0.0, 0.0);
            let mut output = ctx.run_ui(input, |ui| {
                let response = Plot::new("chart")
                    .auto_bounds([false, true])
                    .default_x_bounds(0.0, 10.0)
                    .allow_zoom([true, false])
                    .allow_scroll([true, false])
                    .allow_drag([true, false])
                    .show(ui, |plot_ui| {
                        fit_values(plot_ui);
                        let points = vec![[0.0, low], [10.0, low + 1.0]];
                        plot_ui.line(Line::new("line", PlotPoints::new(points)));
                    });
                let bounds = response.transform.bounds();
                scale = (bounds.min()[1], bounds.max()[1]);
            });
            output.textures_delta.clear();
            scale
        };
        let holds = |scale: (f64, f64), low: f64| scale.0 <= low && scale.1 >= low + 1.0;
        assert!(holds(
            frame(
                vec![egui::Event::PointerMoved(egui::pos2(300.0, 200.0))],
                0.0
            ),
            0.0
        ));
        // The time scrolled, over the chart
        let scroll = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(40.0, 0.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Unknown,
        };
        frame(vec![scroll], 0.0);
        for _ in 0..5 {
            frame(vec![], 0.0);
        }
        // Other values later, as the playhead takes the time shown elsewhere
        let scale = frame(vec![], 20.0);
        assert!(holds(scale, 20.0), "{scale:?}");
    }

    #[test]
    fn a_chart_is_found_by_the_id_of_its_panel() {
        assert_eq!(
            Pane::from("chart_cell_imbalance".to_owned()),
            Pane::Chart(Chart::CellImbalance)
        );
    }
}
