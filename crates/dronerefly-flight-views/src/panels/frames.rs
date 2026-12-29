//! The log as a table: a row per step of time at a rate chosen, 1, 10 or 50 a second, every
//! channel's value then, those worked out between the records of their stream in grey; or a row per
//! record of one stream, its channels as recorded. Its time first, then a column per channel the
//! user chose. The header stays at the top while the rows scroll under it, and scrolls
//! sideways with them. The row at the playhead is lit, and kept in view when the playhead moves
//! from elsewhere: all along while it plays, the rows free to scroll while it is paused; a click on
//! a row moves the playhead to its frame. A drag of a column's edge
//! in the header widens or narrows it, a drag of its name moves it among the others, the pointer
//! over its name tells what it is; the columns
//! shown go to a CSV. The events of the log are marked in a margin before the time, on the frame
//! they happened in, their messages under the pointer.

use std::collections::BTreeMap;

use dronerefly_model::table::{Cell, Rows, Table};
use dronerefly_model::{
    alerts, Angle, BatteryChannel, BatteryId, Channel, Derived, Flight, Link, LogKind,
    MotorChannel, Quantity, Stick,
};
use dronerefly_session::{Call, Session};
use egui::{Align2, CornerRadius, Rect, Sense, Stroke, Ui, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::events;
use crate::theme;
use crate::ui::icons::Icon;
use crate::ui::widgets::{self, Kind};
use crate::units::Units;

const ROW_HEIGHT: f32 = 22.0;
/// The panel's margin, inside the rows' scrolling and around the toolbar
const PAD: f32 = super::PANEL_MARGIN as f32;
/// The margin of the events, before the time
const EVENTS_MARGIN: f32 = 14.0;
const HEADER_HEIGHT: f32 = 26.0;
const TOOLBAR_HEIGHT: f32 = 28.0;
/// The room inside a cell, on each side
const CELL_PAD: f32 = 10.0;
const MIN_COLUMN: f32 = 64.0;
const TIME_COLUMN: f32 = 78.0;
const COLUMNS_MENU_WIDTH: f32 = 260.0;
/// How wide the grip on a column's edge is, in the header
const GRIP: f32 = 8.0;
/// The id of the time's column among the widths
const TIME: &str = "time";

/// The columns shown until the user chooses, those the flight has: how it flew, then its
/// battery down to each cell and their deviation, then its link. An FPV quad's are those of its
/// pilot and its flight controller
fn default_columns(flight: &Flight) -> Vec<Channel> {
    if LogKind::of(&flight.meta) == LogKind::Fpv {
        return fpv_columns(flight);
    }
    let battery = |channel| Channel::Battery(BatteryId::Total, channel);
    let cells = (1..=u8::MAX).map_while(|cell| {
        let channel = battery(BatteryChannel::CellVoltage(cell));
        flight.values(channel).is_some().then_some(channel)
    });
    [
        Channel::FlightMode,
        Channel::GnssSatellites,
        Channel::HeightAboveTakeoff,
        Channel::HeightAboveGroundMeasured,
        Channel::HorizontalSpeed,
        Channel::DistanceToHome,
        Channel::Derived(Derived::DistanceToTakeoff),
        Channel::Attitude(Angle::Yaw),
        Channel::Gimbal(Angle::Pitch),
        battery(BatteryChannel::ChargeLevel),
        battery(BatteryChannel::Voltage),
    ]
    .into_iter()
    .chain(cells)
    .chain([
        battery(BatteryChannel::CellImbalance),
        Channel::Signal(Link::Uplink),
    ])
    .filter(|&c| has_values(flight, c))
    .collect()
}

/// The [`default_columns`] of an FPV quad: what the pilot asks for, how the quad turns, what its
/// motors give, then its battery and its flight where it has a GPS
fn fpv_columns(flight: &Flight) -> Vec<Channel> {
    const AXES: [Angle; 3] = [Angle::Roll, Angle::Pitch, Angle::Yaw];
    let battery = |channel| Channel::Battery(BatteryId::Total, channel);
    let motors = (1..=u8::MAX).map(|motor| Channel::Motor(motor, MotorChannel::Output));
    let motors = motors.take_while(|&motor| flight.values(motor).is_some());
    let sticks = [Stick::Throttle, Stick::Roll, Stick::Pitch, Stick::Yaw];
    let mut columns = vec![Channel::FlightMode];
    columns.extend(sticks.map(Channel::Stick));
    columns.extend(AXES.map(Channel::Rate));
    columns.extend(AXES.map(Channel::Attitude));
    columns.extend(motors);
    columns.extend([
        battery(BatteryChannel::Voltage),
        battery(BatteryChannel::Current),
        Channel::HeightAboveTakeoff,
        Channel::HorizontalSpeed,
        Channel::DistanceToHome,
        Channel::GnssSatellites,
        Channel::Signal(Link::Uplink),
    ]);
    columns.retain(|&channel| has_values(flight, channel));
    columns
}

/// What the user chose of a table
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FramesOptions {
    /// The columns, by channel id, in their order; the default ones while none
    pub columns: Option<Vec<String>>,
    /// The widths given to columns, by channel id, the time's as `time`
    pub widths: BTreeMap<String, f32>,
    /// The rows: every channel at a rate, or one stream as recorded
    pub rows: Rows,
}

/// What a table keeps between frames
#[derive(Default)]
pub struct FramesView {
    /// The playhead last frame: the rows follow it when it moves
    playhead: Option<f64>,
    /// Where the table last sent the playhead: it doesn't follow a move of its own
    seeked: Option<f64>,
    /// The id of the rows' scrolling, to tell when it is new
    rows_id: Option<egui::Id>,
    /// How far the rows are scrolled sideways, for the header over them
    offset_x: f32,
    /// The column being dragged to another place, by its index
    moving: Option<usize>,
}

impl FramesOptions {
    /// The columns of this flight: those chosen that it has, in their order
    fn columns(&self, flight: &Flight) -> Vec<Channel> {
        match &self.columns {
            Some(ids) => ids
                .iter()
                .filter_map(|id| flight.channels().find(|c| c.id() == *id))
                .collect(),
            None => default_columns(flight),
        }
    }

    fn set_columns(&mut self, columns: &[Channel]) {
        self.columns = Some(columns.iter().map(Channel::id).collect());
    }
}

/// Whether a channel has something to show: a sampled one with a value, or a state one
fn has_values(flight: &Flight, channel: Channel) -> bool {
    flight.values(channel).is_some_and(|s| s.has_values()) || flight.states(channel).is_some()
}

/// A column: its channel, its header and its width
struct Column {
    channel: Channel,
    id: String,
    header: String,
    width: f32,
}

/// The table. Gives its columns when the user asks for them as a file, with `can_export`.
#[profiling::function]
pub fn ui(
    ui: &mut Ui,
    view: &mut FramesView,
    options: &mut FramesOptions,
    session: &Session,
    units: Units,
    can_export: bool,
    calls: &mut Vec<Call>,
) -> Option<Vec<Channel>> {
    let flight = session.flight()?;
    let table = Table::new(flight, &options.rows);
    let count = table.len();
    let start = 0.0;
    let playhead = session.playhead();
    let current = table.row_at(playhead);
    // Those chosen that the rows have; all of a stream's when it has none of them
    let mut channels: Vec<Channel> = options
        .columns(flight)
        .into_iter()
        .filter(|&channel| table.has(channel))
        .collect();
    if channels.is_empty() && matches!(table.rows(), Rows::Stream(_)) {
        channels = table.channels();
    }

    let margin = egui::Margin {
        left: PAD as i8,
        right: PAD as i8,
        top: PAD as i8,
        bottom: 0,
    };
    let export = egui::Frame::new()
        .inner_margin(margin)
        .show(ui, |ui| {
            toolbar(ui, options, flight, &table, &channels, can_export)
        })
        .inner;
    let export = export.then(|| channels.clone());

    let font = theme::mono(12.0);
    let header_font = theme::medium(12.0);
    let columns: Vec<Column> = channels
        .iter()
        .map(|&channel| {
            let header = header(channel, units);
            let id = channel.id();
            // As wide as its name, or as its values at the start, middle, end and playhead
            let width = options.widths.get(&id).copied().unwrap_or_else(|| {
                let measure = |text: String, font: &egui::FontId| {
                    ui.painter()
                        .layout_no_wrap(text, font.clone(), theme::ink())
                        .size()
                        .x
                };
                let values = [Some(0), Some(count / 2), count.checked_sub(1), current]
                    .into_iter()
                    .flatten()
                    .filter_map(|frame| value(&table, channel, frame, units))
                    .map(|text| measure(text, &font))
                    .fold(0.0, f32::max);
                (measure(header.clone(), &header_font).max(values) + 2.0 * CELL_PAD).max(MIN_COLUMN)
            });
            Column {
                channel,
                id,
                header,
                width,
            }
        })
        .collect();
    let time_width = options.widths.get(TIME).copied().unwrap_or(TIME_COLUMN) + EVENTS_MARGIN;
    let content_width = time_width + columns.iter().map(|c| c.width).sum::<f32>();

    // The header, scrolled sideways as the rows were last frame
    let (header_rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), HEADER_HEIGHT),
        Sense::hover(),
    );
    let painter = ui.painter_at(header_rect);
    painter.hline(
        header_rect.x_range(),
        header_rect.bottom() - 0.5,
        egui::Stroke::new(1.0, theme::line()),
    );
    // Where the rows start, their margin scrolling with them
    let mut x = header_rect.left() + PAD - view.offset_x;
    let y = header_rect.center().y;
    let cut = |text: &str, width: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            header_font.clone(),
            theme::ink_2(),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width((width - 2.0 * CELL_PAD).max(0.0));
        ui.painter().layout_job(job)
    };
    let galley = cut("Time", time_width - EVENTS_MARGIN);
    painter.galley(
        egui::pos2(x + EVENTS_MARGIN + CELL_PAD, y - galley.size().y / 2.0),
        galley,
        theme::ink_2(),
    );
    let mut edges = vec![(TIME.to_owned(), x + time_width, time_width - EVENTS_MARGIN)];
    // The columns' places in the header, for a column dragged among them
    let mut places = Vec::with_capacity(columns.len());
    let mut moved_to = None;
    x += time_width;
    for column in &columns {
        let galley = cut(&column.header, column.width);
        painter.galley(
            egui::pos2(
                x + column.width - CELL_PAD - galley.size().x,
                y - galley.size().y / 2.0,
            ),
            galley,
            theme::ink_2(),
        );
        // What the column is, under the pointer
        let cell = Rect::from_min_size(
            egui::pos2(x, header_rect.top()),
            Vec2::new(column.width, HEADER_HEIGHT),
        )
        .intersect(header_rect)
        .shrink2(Vec2::new(GRIP / 2.0, 0.0));
        places.push(x..x + column.width);
        if cell.is_positive() {
            let channel = column.channel;
            let index = places.len() - 1;
            let response = ui.interact(
                cell,
                ui.scope_id().with(("frames_header", &column.id)),
                Sense::drag(),
            );
            if response.drag_started() {
                view.moving = Some(index);
            }
            if response.dragged() || view.moving == Some(index) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            if response.drag_stopped() {
                moved_to = response.interact_pointer_pos().map(|p| p.x);
            }
            if view.moving.is_some() {
                continue_header(&mut x, column, &mut edges);
                continue;
            }
            response
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_ui(|ui| {
                    ui.set_max_width(260.0);
                    ui.label(
                        egui::RichText::new(channel.label())
                            .font(theme::medium(12.0))
                            .color(theme::ink()),
                    );
                    ui.label(
                        egui::RichText::new(channel.description())
                            .font(theme::body(12.0))
                            .color(theme::ink_2()),
                    );
                });
        }
        continue_header(&mut x, column, &mut edges);
    }
    // The column dragged: lit where it was, a line where it goes
    if let Some(from) = view.moving {
        let place = |p: f32| {
            places
                .iter()
                .filter(|r| (r.start + r.end) / 2.0 < p)
                .count()
        };
        if let (Some(range), Some(pointer)) = (places.get(from), ui.ctx().pointer_hover_pos()) {
            painter.rect_filled(
                Rect::from_x_y_ranges(
                    egui::Rangef::new(range.start, range.end),
                    header_rect.y_range(),
                ),
                CornerRadius::same(theme::CONTROL_RADIUS),
                theme::wash_selected(),
            );
            let to = place(pointer.x);
            let edge = match places.get(to) {
                Some(range) => range.start,
                None => places.last().map_or(range.end, |r| r.end),
            };
            painter.vline(
                edge,
                header_rect.y_range(),
                egui::Stroke::new(2.0, theme::accent()),
            );
        }
        let released = !ui.input(|i| i.pointer.primary_down());
        if let Some(x) = moved_to.or_else(|| {
            released
                .then(|| ui.ctx().pointer_latest_pos().map(|p| p.x))
                .flatten()
        }) {
            if let Some(order) = moved(&channels, from, place(x)) {
                options.set_columns(&order);
            }
            view.moving = None;
        } else if released {
            view.moving = None;
        }
    }
    // Each column's right edge widens or narrows it, marked faintly
    for (id, edge, width) in edges {
        if !header_rect.x_range().contains(edge) {
            continue;
        }
        let grip = Rect::from_center_size(
            egui::pos2(edge, header_rect.center().y),
            Vec2::new(GRIP, HEADER_HEIGHT),
        );
        let response = ui
            .interact(
                grip,
                ui.scope_id().with(("frames_edge", &id)),
                Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeColumn);
        let lit = response.hovered() || response.dragged();
        painter.vline(
            edge - 0.5,
            header_rect.y_range().shrink(6.0),
            egui::Stroke::new(1.0, if lit { theme::ink_3() } else { theme::line() }),
        );
        if response.dragged() {
            let width = (width + response.drag_delta().x).max(MIN_COLUMN);
            options.widths.insert(id, width);
        }
    }

    // The rows follow the playhead when it moves from elsewhere, and at first: also when the
    // panel is new where it is (moved, or its tab opened), its scrolling not kept yet
    // (under the id the area gives itself: it isn't the one this panel would make from its name)
    let fresh = view
        .rows_id
        .is_none_or(|id| egui::scroll_area::State::load(ui.ctx(), id).is_none());
    let moved = fresh
        || view.playhead.is_none_or(|p| p != playhead)
            && !view.seeked.is_some_and(|t| (t - playhead).abs() < 1e-9);
    view.playhead = Some(playhead);
    let spacing = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    // The margin inside what scrolls: the rows run under the panel's edges, the bars on them
    let mut area = egui::ScrollArea::both()
        .id_salt("frames_rows")
        .auto_shrink(false)
        .content_margin(egui::Margin {
            left: PAD as i8,
            right: PAD as i8,
            top: 0,
            bottom: PAD as i8,
        });
    if let Some(frame) = current.filter(|_| moved) {
        let height = ui.available_height();
        let offset = (frame as f32 * ROW_HEIGHT - (height - ROW_HEIGHT) / 2.0).max(0.0);
        area = area.vertical_scroll_offset(offset);
    }
    let mut seek = None;
    let output = area.show_rows(ui, ROW_HEIGHT, count, |ui, rows| {
        ui.set_min_width(content_width);
        for index in rows {
            let (rect, response) = ui.allocate_exact_size(
                Vec2::new(content_width.max(ui.available_width()), ROW_HEIGHT),
                Sense::click(),
            );
            let painter = ui.painter();
            let radius = CornerRadius::same(theme::CONTROL_RADIUS);
            if response.hovered() {
                painter.rect_filled(rect, radius, theme::wash());
            }
            // The playhead's row outlined in the accent, over the hover
            if current == Some(index) {
                painter.rect_stroke(
                    rect,
                    radius,
                    Stroke::new(1.0, theme::accent()),
                    egui::StrokeKind::Inside,
                );
            }
            let t = table.times()[index];
            let y = rect.center().y;
            let mut x = rect.left();
            // The events of this frame: from its time to the next frame's
            let next = table
                .times()
                .get(index + 1)
                .copied()
                .unwrap_or(f64::INFINITY);
            let from = flight.events().partition_point(|e| e.t < t);
            let to = flight.events().partition_point(|e| e.t < next);
            let events = &flight.events()[from..to.max(from)];
            let mut marked = None;
            if let Some(worst) = events.iter().max_by_key(|e| e.severity) {
                let center = egui::pos2(x + EVENTS_MARGIN / 2.0 + 2.0, y);
                painter.circle_filled(center, 3.0, events::severity_color(worst.severity));
                marked = Some(Rect::from_center_size(center, Vec2::splat(ROW_HEIGHT)));
            }
            x += EVENTS_MARGIN;
            painter.text(
                egui::pos2(x + CELL_PAD, y),
                Align2::LEFT_CENTER,
                time(t - start),
                font.clone(),
                theme::ink_3(),
            );
            x += time_width - EVENTS_MARGIN;
            let lowest = lowest_cells(&table, &columns, index);
            for column in &columns {
                let cell = Rect::from_min_size(
                    egui::pos2(x, rect.top()),
                    Vec2::new(column.width, ROW_HEIGHT),
                );
                let raw = raw(&table, column.channel, index);
                // A value that calls for attention on a wash of its color, written in it
                let alert = alerts::alert(flight, column.channel, t, raw);
                if let Some(alert) = alert {
                    painter.rect_filled(
                        cell.shrink2(Vec2::new(1.0, 2.0)),
                        CornerRadius::same(3),
                        theme::alert(alert).gamma_multiply(0.16),
                    );
                }
                // Worked out between the records of its stream: grey, its alert's color faded
                let computed = table.computed(column.channel, index);
                let (text, color) = match value(&table, column.channel, index, units) {
                    Some(text) if computed => (
                        text,
                        alert.map_or(theme::ink_3(), |a| theme::alert(a).gamma_multiply(0.6)),
                    ),
                    Some(text) => (text, alert.map_or(theme::ink(), theme::alert)),
                    None => ("—".to_owned(), theme::ink_4()),
                };
                // Cut to the cell: a long state never runs into the next one
                let mut job = egui::text::LayoutJob::simple_singleline(text, font.clone(), color);
                job.wrap = egui::text::TextWrapping::truncate_at_width(
                    (column.width - 2.0 * CELL_PAD).max(0.0),
                );
                let galley = painter.layout_job(job);
                let at = egui::pos2(
                    cell.right() - CELL_PAD - galley.size().x,
                    y - galley.size().y / 2.0,
                );
                // The lowest cell of its battery underlined: which one lags, not an alert
                if lowest.contains(&column.channel) {
                    let under = at.y + galley.size().y + 1.0;
                    painter.hline(
                        at.x..=at.x + galley.size().x,
                        under,
                        Stroke::new(1.0, color.gamma_multiply(0.7)),
                    );
                }
                painter.galley(at, galley, color);
                x += column.width;
            }
            let over_mark = marked.is_some_and(|mark| {
                ui.ctx()
                    .pointer_hover_pos()
                    .is_some_and(|p| mark.contains(p))
            });
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            let response = if over_mark {
                response.on_hover_ui_at_pointer(|ui| {
                    for event in events {
                        let text = events::text(event, units);
                        ui.label(
                            egui::RichText::new(text)
                                .font(theme::body(12.0))
                                .color(events::severity_color(event.severity)),
                        );
                    }
                })
            } else {
                response
            };
            if response.clicked() {
                seek = Some(t);
            }
        }
    });
    ui.spacing_mut().item_spacing.y = spacing;
    view.rows_id = Some(output.id);
    if (output.state.clamped_offset().x - view.offset_x).abs() > f32::EPSILON {
        view.offset_x = output.state.clamped_offset().x;
        ui.ctx().request_repaint();
    }
    if let Some(t) = seek {
        view.seeked = Some(t);
        calls.push(Call::new("playback_seek", json!({ "t": t })));
    }
    export
}

/// The columns with the one at `from` put before the one at `place` (at the end past the last),
/// none when it stays where it is
fn moved<T: Clone>(columns: &[T], from: usize, place: usize) -> Option<Vec<T>> {
    // Its place among the others, once taken out
    let to = if place > from { place - 1 } else { place };
    if to == from || from >= columns.len() {
        return None;
    }
    let mut order = columns.to_vec();
    let column = order.remove(from);
    order.insert(to.min(order.len()), column);
    Some(order)
}

/// Past a column of the header: its right edge kept for its grip
fn continue_header(x: &mut f32, column: &Column, edges: &mut Vec<(String, f32, f32)>) {
    *x += column.width;
    edges.push((column.id.clone(), *x, column.width));
}

/// The choice of the columns and of the rows first, the count of rows, and the export of the
/// columns: true when asked for
fn toolbar(
    ui: &mut Ui,
    options: &mut FramesOptions,
    flight: &Flight,
    table: &Table,
    shown: &[Channel],
    can_export: bool,
) -> bool {
    let mut export = false;
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(width, TOOLBAR_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(Vec2::new(width, TOOLBAR_HEIGHT));
            // The actions together on the left, alike; what the log holds on the right
            let response = widgets::button(ui, Kind::Secondary, Some(Icon::Table), "Columns");
            columns_menu(&response, options, table, flight, shown);
            ui.add_space(6.0);
            rows_choice(ui, options, flight, table);
            if can_export {
                ui.add_space(6.0);
                export = widgets::button(ui, Kind::Secondary, Some(Icon::Export), "CSV")
                    .on_hover_text("Export these columns, in the log's own units")
                    .clicked();
            }
            let count = thousands(table.len());
            let text = match table.rows() {
                Rows::Rate(_) => format!("{count} rows"),
                Rows::Stream(_) => match rate(table.times()) {
                    Some(rate) => format!("{count} records, {rate}"),
                    None => format!("{count} records"),
                },
            };
            let galley = (ui.painter()).layout_no_wrap(text, theme::mono(11.0), theme::ink_3());
            // Left out of a panel too narrow for it, rather than over the actions
            if galley.size().x + 6.0 <= ui.available_width() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(galley);
                });
            }
        },
    );
    ui.add_space(4.0);
    export
}

/// The rows of the table: every channel at one of the rates, or one of the flight's streams at the
/// rate it was recorded
fn rows_choice(ui: &mut Ui, options: &mut FramesOptions, flight: &Flight, table: &Table) {
    let streams = Table::streams(flight);
    // Up to the fastest stream's rate
    let rates = Table::rates(flight);
    let mut labels: Vec<String> = rates.iter().map(|hz| format!("All at {hz} Hz")).collect();
    labels.extend(streams.iter().map(|name| {
        let stream = flight.streams().iter().find(|s| s.name == *name);
        match stream.and_then(|stream| rate(stream.t())) {
            Some(rate) => format!("{} at {rate}", stream_label(name)),
            // A record alone has no rate
            None => stream_label(name),
        }
    }));
    let selected = match table.rows() {
        Rows::Rate(hz) => rates
            .iter()
            .position(|&r| f64::from(r) == *hz)
            .unwrap_or_default(),
        Rows::Stream(name) => {
            rates.len() + streams.iter().position(|s| s == name).unwrap_or_default()
        }
    };
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    if let Some(picked) =
        widgets::dropdown_in_two(ui, "frames_rows", &labels, selected, Some(rates.len()))
    {
        options.rows = match rates.get(picked) {
            Some(&hz) => Rows::Rate(f64::from(hz)),
            None => Rows::Stream(streams[picked - rates.len()].to_owned()),
        };
    }
}

/// The channels of the flight by group, each checked when shown: a click adds it at the end or
/// takes it away
fn columns_menu(
    response: &egui::Response,
    options: &mut FramesOptions,
    table: &Table,
    flight: &Flight,
    shown: &[Channel],
) {
    let popup = egui::Popup::menu(response)
        .width(COLUMNS_MENU_WIDTH)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    widgets::fitted_menu(popup, response, false, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
        let mut channels: Vec<Channel> = flight
            .channels()
            .filter(|&c| has_values(flight, c) && table.has(c))
            .collect();
        channels.sort();
        let mut toggled = None;
        let mut last = None;
        for channel in channels {
            let group = group(channel);
            if last != Some(group) {
                // A line between the groups, then the group's name
                if last.is_some() {
                    ui.add_space(4.0);
                    widgets::menu_separator(ui);
                }
                widgets::menu_heading(ui, group);
                last = Some(group);
            }
            let checked = shown.contains(&channel);
            if check_row(ui, &channel.label(), checked).clicked() {
                toggled = Some(channel);
            }
        }
        widgets::menu_separator(ui);
        let defaults = options.columns.is_some();
        ui.add_enabled_ui(defaults, |ui| {
            if widgets::menu_row(ui, None, "Default columns", None, false).clicked() {
                options.columns = None;
            }
        });
        if let Some(channel) = toggled {
            let mut columns = shown.to_vec();
            match columns.iter().position(|&c| c == channel) {
                Some(index) => {
                    columns.remove(index);
                }
                None => columns.push(channel),
            }
            options.set_columns(&columns);
        }
    });
}

/// A row of the menu of the columns: a box, checked when the column shows, and its name
fn check_row(ui: &mut Ui, label: &str, checked: bool) -> egui::Response {
    const BOX: f32 = 14.0;
    const PAD: f32 = 8.0;
    let width = ui.available_width();
    let (row, response) =
        ui.allocate_exact_size(Vec2::new(width, widgets::COMPACT_HEIGHT), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, checked, label));
    if ui.is_rect_visible(row) {
        let painter = ui.painter();
        if response.hovered() {
            painter.rect_filled(
                row,
                CornerRadius::same(theme::CONTROL_RADIUS),
                theme::wash_hover(),
            );
        }
        let square = Rect::from_center_size(
            egui::pos2(row.left() + PAD + BOX / 2.0, row.center().y),
            Vec2::splat(BOX),
        );
        let radius = CornerRadius::same(3);
        if checked {
            painter.rect_filled(square, radius, theme::ink());
            widgets::check(painter, square.center(), theme::chrome());
        } else {
            painter.rect_stroke(
                square,
                radius,
                egui::Stroke::new(1.0, theme::ink_3()),
                egui::StrokeKind::Inside,
            );
        }
        let ink = if checked || response.hovered() {
            theme::ink()
        } else {
            theme::ink_2()
        };
        painter.text(
            egui::pos2(square.right() + 8.0, row.center().y),
            Align2::LEFT_CENTER,
            label,
            theme::body(13.0),
            ink,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The group of a channel in the menu of the columns, in the order of the channels
fn group(channel: Channel) -> &'static str {
    use Channel::*;
    match channel {
        Latitude | Longitude | HeightAboveTakeoff | AltitudeMsl | HeightAboveGroundMeasured => {
            "Position"
        }
        Velocity(_) | Airspeed | HorizontalSpeed | VerticalSpeed | DirectionOfTravel | Rate(_) => {
            "Motion"
        }
        Attitude(_) | Gimbal(_) => "Attitude",
        HomeLatitude | HomeLongitude | DistanceToHome | DistanceTraveled | ReturnHomeHeight
        | HeightLimit => "Home",
        Battery(..) => "Battery",
        Stick(_) | Signal(_) | PilotLatitude | PilotLongitude => "Remote",
        GnssSatellites
        | GnssSignalLevel
        | GnssHorizontalAccuracy
        | GnssVerticalAccuracy
        | GnssJamming
        | Rtk(_) => "Navigation",
        WindSpeed | WindDirection | Obstacle(_) | Traffic => "Surroundings",
        AttitudeSetpoint(_) | LatitudeSetpoint | LongitudeSetpoint | VelocitySetpoint(_)
        | RateSetpoint(_) | RateUnfiltered(_) | Pid(..) | Motor(..) | Servo(_)
        | Acceleration(_) => "Tuning",
        FlightMode | ReturnHomeStatus | MotorsOn | OnGround | GimbalMode | CameraRecording
        | RemoteModeSwitch | PositionSource | RtkSolution | GnssUnused | MotorStartFailure
        | MotorFailure | CameraStorageState | SignalLostAction => "States",
        Flag(_) => "Flags",
        Derived(_) => "Computed",
        _ => "Other",
    }
}

/// A column's header: the channel's name, and its unit in the user's units
fn header(channel: Channel, units: Units) -> String {
    let quantity = channel.info().quantity;
    let unit = match (channel, quantity) {
        // Written as a point of the compass
        (Channel::WindDirection, _) | (_, Quantity::Duration) => "",
        _ => units.channel_unit(channel),
    };
    let name = short_name(channel);
    if unit.is_empty() {
        name
    } else {
        format!("{name} ({unit})")
    }
}

/// A column's name, short for the table to stay narrow: the pointer over it tells it whole
/// The cells shown that are the lowest of their battery at a frame: none for a battery whose
/// cells shown are fewer than two, or all alike
fn lowest_cells(table: &Table, columns: &[Column], frame: usize) -> Vec<Channel> {
    let mut batteries: BTreeMap<BatteryId, Vec<(Channel, f64)>> = BTreeMap::new();
    for column in columns {
        if let Channel::Battery(id, BatteryChannel::CellVoltage(_)) = column.channel {
            let value = raw(table, column.channel, frame);
            if value.is_finite() {
                batteries
                    .entry(id)
                    .or_default()
                    .push((column.channel, value));
            }
        }
    }
    batteries
        .into_values()
        .filter(|cells| cells.len() > 1)
        .filter_map(|cells| {
            let low = cells.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
            let high = cells.iter().map(|c| c.1).fold(f64::NEG_INFINITY, f64::max);
            // Cells alike to the millivolt shown: none lags
            (high - low >= 0.0005).then(|| {
                cells
                    .into_iter()
                    .filter(move |c| c.1 - low < 0.0005)
                    .map(|c| c.0)
            })
        })
        .flatten()
        .collect()
}

fn short_name(channel: Channel) -> String {
    let battery = |channel| match channel {
        BatteryChannel::ChargeLevel => "Charge".to_owned(),
        BatteryChannel::Voltage => "Voltage".to_owned(),
        BatteryChannel::Current => "Current".to_owned(),
        BatteryChannel::Temperature => "Temp.".to_owned(),
        BatteryChannel::RemainingCapacity => "Capacity".to_owned(),
        BatteryChannel::CellVoltage(cell) => format!("Cell {cell}"),
        BatteryChannel::CellImbalance => "Deviation".to_owned(),
        BatteryChannel::RemainingFlightTime => "Time left".to_owned(),
        _ => Channel::Battery(BatteryId::Total, channel).label(),
    };
    match channel {
        Channel::FlightMode => "Mode".into(),
        Channel::GnssSatellites => "Sats".into(),
        Channel::HeightAboveTakeoff => "Height".into(),
        Channel::HeightAboveGroundMeasured => "VPS".into(),
        Channel::HorizontalSpeed => "Speed".into(),
        Channel::VerticalSpeed => "V. speed".into(),
        Channel::DistanceToHome => "To home".into(),
        Channel::Derived(Derived::DistanceToTakeoff) => "To takeoff".into(),
        Channel::Gimbal(angle) => format!("Gimbal {}", format!("{angle:?}").to_lowercase()),
        Channel::Signal(Link::Uplink) => "Uplink".into(),
        Channel::Signal(Link::Downlink) => "Downlink".into(),
        Channel::Latitude => "Lat.".into(),
        Channel::Longitude => "Lon.".into(),
        Channel::Battery(BatteryId::Total, channel) => battery(channel),
        // The pack first, as on the charts
        Channel::Battery(BatteryId::Pack(pack), channel) => format!("B{pack} {}", battery(channel)),
        channel => channel.label(),
    }
}

/// A sampled channel's value at a row, missing where it has none
fn raw(table: &Table, channel: Channel, row: usize) -> f64 {
    match table.cell(channel, row) {
        Some(Cell::Number(value)) => value,
        _ => f64::NAN,
    }
}

/// A channel's value at a row, in the user's units; none where it has none
fn value(table: &Table, channel: Channel, frame: usize, units: Units) -> Option<String> {
    let value = match table.cell(channel, frame)? {
        Cell::State(state) => return Some(state.label.clone()),
        Cell::Number(value) => value,
    };
    if !value.is_finite() {
        return None;
    }
    let info = channel.info();
    if channel == Channel::WindDirection {
        return Some(format!("From {}", compass(value)));
    }
    Some(match info.quantity {
        Quantity::Duration => dronerefly_flight_display::format::clock(value),
        quantity => widgets::number(units.convert(quantity, value), usize::from(info.precision)),
    })
}

/// The point of the compass nearest to a direction, of eight
fn compass(degrees: f64) -> &'static str {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    POINTS[(degrees.rem_euclid(360.0) / 45.0).round() as usize % 8]
}

/// A time from the start of the log, to the tenth of a second: frames come several a second
fn time(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    let (whole, tenth) = (tenths / 10, tenths % 10);
    format!(
        "{}.{tenth}",
        dronerefly_flight_display::format::clock(whole as f64)
    )
}

/// The name of a stream for people: "gps" is GPS, "ekf_tests" EKF tests, "battery2" Battery 2
fn stream_label(name: &str) -> String {
    // The frames of a Blackbox log its flight controller writes at each of its loops
    if name == "main" {
        return "Flight controller".to_owned();
    }
    let letters = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let number = &name[letters.len()..];
    let mut words: Vec<String> = letters.split('_').map(str::to_owned).collect();
    words.retain(|word| !word.is_empty());
    for (i, word) in words.iter_mut().enumerate() {
        if ["gps", "ekf", "rssi", "pid", "esc", "imu"].contains(&word.as_str()) {
            word.make_ascii_uppercase();
        } else if let Some(first) = word.get_mut(..1).filter(|_| i == 0) {
            first.make_ascii_uppercase();
        }
    }
    if !number.is_empty() {
        words.push(number.to_owned());
    }
    words.join(" ")
}

/// The usual records a second of times, as "50 Hz": to the tenth under 10, a slow stream isn't at 0
fn rate(t: &[f64]) -> Option<String> {
    let intervals = t.windows(2).map(|w| w[1] - w[0]);
    let mut intervals: Vec<f64> = intervals.filter(|interval| *interval > 0.0).collect();
    if intervals.is_empty() {
        return None;
    }
    let middle = intervals.len() / 2;
    let (_, usual, _) = intervals.select_nth_unstable_by(middle, f64::total_cmp);
    let hz = 1.0 / *usual;
    let tenths = (hz * 10.0).round() / 10.0;
    Some(match hz {
        10.0.. => format!("{hz:.0} Hz"),
        0.05.. => format!("{tenths} Hz"),
        _ => "under 0.1 Hz".to_owned(),
    })
}

/// A count with a thin space between thousands
fn thousands(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_has_a_name_for_people() {
        let names = [
            "main",
            "gps",
            "ekf_tests",
            "pid_roll",
            "battery2",
            "gyro_batches",
        ];
        let labels = names.map(stream_label);
        let expected = [
            "Flight controller",
            "GPS",
            "EKF tests",
            "PID roll",
            "Battery 2",
            "Gyro batches",
        ];
        assert_eq!(labels, expected);
    }

    #[test]
    fn the_rate_of_a_stream_is_that_of_most_of_its_records() {
        let every = |step: f64| -> Vec<f64> { (0..20).map(|i| f64::from(i) * step).collect() };
        let rates = [0.001, 0.0201, 0.1, 0.4, 0.999, 5.0, 60.0].map(|step| rate(&every(step)));
        let expected = [
            "1000 Hz",
            "50 Hz",
            "10 Hz",
            "2.5 Hz",
            "1 Hz",
            "0.2 Hz",
            "under 0.1 Hz",
        ];
        assert_eq!(rates, expected.map(|rate| Some(rate.to_owned())));
        // A gap in the log, and two records at the same time
        assert_eq!(
            rate(&[0.0, 0.1, 0.1, 0.2, 30.0, 30.1]).as_deref(),
            Some("10 Hz")
        );
        assert_eq!(rate(&[1.0]), None);
    }

    #[test]
    fn a_direction_of_the_wind_reads_as_a_point_of_the_compass() {
        let points = [0.0, 44.0, 90.0, 200.0, 338.0, 359.0].map(compass);
        assert_eq!(points, ["N", "NE", "E", "S", "N", "N"]);
    }

    #[test]
    fn a_column_dragged_goes_before_the_one_it_is_dropped_on() {
        let columns = ['a', 'b', 'c', 'd'];
        assert_eq!(moved(&columns, 0, 2), Some(vec!['b', 'a', 'c', 'd']));
        assert_eq!(moved(&columns, 0, 4), Some(vec!['b', 'c', 'd', 'a']));
        assert_eq!(moved(&columns, 3, 0), Some(vec!['d', 'a', 'b', 'c']));
        assert_eq!(moved(&columns, 1, 1), None);
        assert_eq!(moved(&columns, 1, 2), None);
    }

    #[test]
    fn the_default_columns_have_each_cell_then_the_deviation_and_only_what_the_flight_has() {
        use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        let flight = Flight::new(FlightData::from_frames(
            LogMeta::default(),
            FrameData {
                t: vec![0.0, 1.0],
                series: [
                    Channel::HeightAboveTakeoff,
                    battery(BatteryChannel::Voltage),
                    battery(BatteryChannel::CellVoltage(1)),
                    battery(BatteryChannel::CellVoltage(2)),
                    battery(BatteryChannel::CellImbalance),
                    Channel::Signal(Link::Uplink),
                ]
                .into_iter()
                .map(|channel| (channel, Values::F32(vec![1.0, 2.0])))
                .collect(),
                ..FrameData::default()
            },
        ));
        assert_eq!(
            default_columns(&flight),
            [
                Channel::HeightAboveTakeoff,
                battery(BatteryChannel::Voltage),
                battery(BatteryChannel::CellVoltage(1)),
                battery(BatteryChannel::CellVoltage(2)),
                battery(BatteryChannel::CellImbalance),
                Channel::Signal(Link::Uplink),
            ]
        );
    }

    #[test]
    fn an_fpv_quad_shows_its_sticks_its_gyro_and_its_motors() {
        use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

        let motor = |n| Channel::Motor(n, MotorChannel::Output);
        // In the order of the columns, without a GPS
        let expected = [
            Channel::Stick(Stick::Throttle),
            Channel::Stick(Stick::Roll),
            Channel::Rate(Angle::Roll),
            Channel::Attitude(Angle::Pitch),
            motor(1),
            motor(2),
            Channel::Battery(BatteryId::Total, BatteryChannel::Voltage),
        ];
        let mut meta = LogMeta::default();
        meta.source.format = "blackbox".to_owned();
        let series = |channel: &Channel| (*channel, Values::F32(vec![1.0, 2.0]));
        let flight = Flight::new(FlightData::from_frames(
            meta,
            FrameData {
                t: vec![0.0, 1.0],
                series: expected.iter().map(series).collect(),
                ..FrameData::default()
            },
        ));
        assert_eq!(default_columns(&flight), expected);
    }

    #[test]
    fn the_lowest_cell_of_each_battery_is_found_unless_they_are_alike() {
        use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

        let cell = |id, n| Channel::Battery(id, BatteryChannel::CellVoltage(n));
        let (one, two) = (BatteryId::Pack(1), BatteryId::Pack(2));
        let values = [
            (cell(one, 1), [3.72, 3.70]),
            (cell(one, 2), [3.70, 3.70]),
            (cell(one, 3), [3.74, 3.70]),
            (cell(two, 1), [3.80, 3.80]),
        ];
        let flight = Flight::new(FlightData::from_frames(
            LogMeta::default(),
            FrameData {
                t: vec![0.0, 1.0],
                series: values
                    .iter()
                    .map(|(channel, v)| (*channel, Values::F32(v.to_vec())))
                    .collect(),
                ..FrameData::default()
            },
        ));
        let columns: Vec<Column> = values
            .iter()
            .map(|(channel, _)| Column {
                channel: *channel,
                id: channel.id(),
                header: String::new(),
                width: 80.0,
            })
            .collect();
        // A row a second: the records
        let table = Table::new(&flight, &Rows::Rate(1.0));
        // The second pack has one cell shown: none to compare with
        assert_eq!(lowest_cells(&table, &columns, 0), [cell(one, 2)]);
        // Alike: none lags
        assert_eq!(lowest_cells(&table, &columns, 1), []);
    }

    #[test]
    fn short_names_keep_the_table_narrow() {
        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        assert_eq!(
            short_name(battery(BatteryChannel::CellVoltage(3))),
            "Cell 3"
        );
        assert_eq!(
            short_name(battery(BatteryChannel::CellImbalance)),
            "Deviation"
        );
        assert_eq!(
            short_name(Channel::Battery(
                BatteryId::Pack(2),
                BatteryChannel::Voltage
            )),
            "B2 Voltage"
        );
        assert_eq!(short_name(Channel::HeightAboveTakeoff), "Height");
    }

    #[test]
    fn times_and_counts_read_as_people_write_them() {
        assert_eq!(time(83.44), "1:23.4");
        assert_eq!(time(0.0), "0:00.0");
        assert_eq!(thousands(9512), "9,512");
        assert_eq!(thousands(512), "512");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }
}

/// The rows' scrolling, driven as the user does
#[cfg(test)]
mod scrolling {
    use super::*;
    use dronerefly_model::{FlightData, FrameData, LogMeta, Values};
    use std::sync::Arc;

    /// A frame of the panel, the pointer over the rows and the wheel turned by `wheel`: where
    /// the rows are scrolled to after it
    fn frame(ctx: &egui::Context, view: &mut FramesView, session: &Session, wheel: f32) -> f32 {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(800.0, 600.0),
            )),
            ..Default::default()
        };
        input
            .events
            .push(egui::Event::PointerMoved(egui::pos2(400.0, 300.0)));
        if wheel != 0.0 {
            input.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, wheel),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
                source: egui::MouseWheelSource::Unknown,
            });
        }
        let mut output = ctx.run_ui(input, |panel| {
            super::ui(
                panel,
                view,
                &mut super::FramesOptions::default(),
                session,
                Units::default(),
                true,
                &mut Vec::new(),
            );
        });
        output.textures_delta.clear();
        let id = view.rows_id.expect("the rows drawn");
        egui::scroll_area::State::load(ctx, id).map_or(-1.0, |s| s.clamped_offset().y)
    }

    #[test]
    fn the_rows_scroll_freely_when_paused_and_follow_the_playhead_when_playing() {
        let n = 2000;
        let flight = Flight::new(FlightData::from_frames(
            LogMeta::default(),
            FrameData {
                t: (0..n).map(|i| f64::from(i) * 0.1).collect(),
                series: [(
                    Channel::HeightAboveTakeoff,
                    Values::F32((0..n).map(|i| i as f32).collect()),
                )]
                .into(),
                ..FrameData::default()
            },
        ));
        let mut session = Session::new();
        session.set_flight(Arc::new(flight));
        let call = |name, args| dronerefly_session::Call::new(name, args);
        pollster::block_on(session.run(call("playback_seek", json!({ "t": 100.0 })))).unwrap();
        let ctx = egui::Context::default();
        let mut view = FramesView::default();

        // Paused: on the playhead at first, then where the wheel takes them, and kept there
        let at_playhead = frame(&ctx, &mut view, &session, 0.0);
        frame(&ctx, &mut view, &session, 0.0);
        frame(&ctx, &mut view, &session, -300.0);
        // The wheel's scroll eases over a few frames
        let mut scrolled = 0.0;
        for _ in 0..30 {
            scrolled = frame(&ctx, &mut view, &session, 0.0);
        }
        assert!(scrolled > at_playhead + 200.0, "{at_playhead} → {scrolled}");
        for _ in 0..5 {
            assert_eq!(frame(&ctx, &mut view, &session, 0.0), scrolled);
        }

        // Playing: back on the playhead, and there whatever the wheel
        pollster::block_on(session.run(call("playback_play", json!({})))).unwrap();
        let mut last = 0.0;
        for wheel in [0.0, -300.0, 300.0, 0.0] {
            session.tick(0.1);
            frame(&ctx, &mut view, &session, wheel);
            last = frame(&ctx, &mut view, &session, 0.0);
            let row = flight_row(&session) as f32 * ROW_HEIGHT;
            assert!((row - last).abs() < 600.0, "row at {row}, rows at {last}");
        }
        assert!((last - at_playhead).abs() < 100.0, "{at_playhead} → {last}");
    }

    fn flight_row(session: &Session) -> usize {
        let flight = session.flight().unwrap();
        flight
            .main_timeline()
            .unwrap()
            .frame_at(session.playhead())
            .unwrap()
    }
}
