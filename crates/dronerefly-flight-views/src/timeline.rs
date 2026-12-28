//! The timeline at the bottom of the viewer: the playback controls, the clock, the time bar with
//! its playhead, and the playback speed

use dronerefly_model::Flight;
use dronerefly_session::{Call, Session};
use egui::{Align, CornerRadius, Layout, Rect, Sense, Stroke, Ui, Vec2};
use serde_json::json;

use crate::theme;
use crate::ui::icons::Icon;
use crate::ui::widgets;

/// The radius of the playhead on the time bar
const KNOB_RADIUS: f32 = 6.0;

/// Playback speeds offered in the timeline, and in a host's menus
pub const SPEEDS: [(f64, &str); 6] = [
    (0.25, "0.25×"),
    (0.5, "0.5×"),
    (1.0, "1×"),
    (2.0, "2×"),
    (5.0, "5×"),
    (10.0, "10×"),
];

/// The buttons of the timeline under a finger: wider than high, to leave room to the flight
const TOUCH_WIDTH: f32 = 44.0;
const TOUCH_HEIGHT: f32 = 36.0;

/// Draws the timeline, and gives the commands it asks for
pub fn ui(session: &Session, ui: &mut Ui) -> Vec<Call> {
    let flight = session.flight().cloned();
    let mut calls = Vec::new();
    ui.add_enabled_ui(flight.is_some(), |ui| {
        ui.horizontal(|ui| {
            ui.set_height(theme::CONTROL_HEIGHT);
            buttons(session, ui, Vec2::splat(theme::CONTROL_HEIGHT), &mut calls);
            ui.add_space(4.0);
            time(session, flight.as_deref(), ui);
            ui.add_space(8.0);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                speeds(session, ui, &mut calls);
                ui.add_space(8.0);
                let shown = (flight.as_deref(), session.selection());
                let size = Vec2::new(ui.available_width(), theme::CONTROL_HEIGHT);
                if let Some(t) = scrubber(ui, size, shown, session.playhead()) {
                    calls.push(Call::new("playback_seek", json!({ "t": t })));
                }
            });
        });
    });
    calls
}

/// The timeline for a thumb on a narrow screen: the time bar from edge to edge, and under it the
/// clock, the buttons at the middle and the speed
pub fn touch(session: &Session, ui: &mut Ui) -> Vec<Call> {
    let flight = session.flight().cloned();
    let mut calls = Vec::new();
    ui.add_enabled_ui(flight.is_some(), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let shown = (flight.as_deref(), session.selection());
        let size = Vec2::new(ui.available_width(), 26.0);
        if let Some(t) = scrubber(ui, size, shown, session.playhead()) {
            calls.push(Call::new("playback_seek", json!({ "t": t })));
        }
        let size = Vec2::new(ui.available_width(), TOUCH_HEIGHT);
        let (row, _) = ui.allocate_exact_size(size, Sense::hover());
        let part = |ui: &mut Ui, rect: Rect, layout: Layout| {
            ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout))
        };
        let from_left = Layout::left_to_right(Align::Center);
        let mut left = part(ui, row, from_left);
        time(session, flight.as_deref(), &mut left);
        // At the middle, or after the clock of a flight of hours
        let width = 3.0 * TOUCH_WIDTH;
        let x = (row.center().x - width / 2.0).max(left.min_rect().right() + 4.0);
        let middle = Rect::from_min_size(egui::pos2(x, row.top()), Vec2::new(width, TOUCH_HEIGHT));
        buttons(
            session,
            &mut part(ui, middle, from_left),
            Vec2::new(TOUCH_WIDTH, TOUCH_HEIGHT),
            &mut calls,
        );
        let mut right = part(ui, row, Layout::right_to_left(Align::Center));
        speeds(session, &mut right, &mut calls);
    });
    calls
}

/// To the event before, play or pause, to the next one: side by side, without room between them
fn buttons(session: &Session, ui: &mut Ui, size: Vec2, calls: &mut Vec<Call>) {
    // Shift and an arrow, as the system writes them
    let shift = if ui.ctx().os().is_mac() {
        "⇧"
    } else {
        "Shift+"
    };
    let spacing = std::mem::take(&mut ui.spacing_mut().item_spacing.x);
    let tip = format!("Previous event ({shift}←)");
    if widgets::icon_button_sized(ui, Icon::Previous, &tip, size).clicked() {
        calls.push(Call::new(
            "playback_step_event",
            json!({ "direction": "previous" }),
        ));
    }
    let (icon, tip, id) = if session.is_playing() {
        (Icon::Pause, "Pause (Space)", "playback_pause")
    } else {
        (Icon::Play, "Play (Space)", "playback_play")
    };
    if widgets::icon_button_sized(ui, icon, tip, size).clicked() {
        calls.push(Call::new(id, json!({})));
    }
    let tip = format!("Next event ({shift}→)");
    if widgets::icon_button_sized(ui, Icon::Next, &tip, size).clicked() {
        calls.push(Call::new(
            "playback_step_event",
            json!({ "direction": "next" }),
        ));
    }
    ui.spacing_mut().item_spacing.x = spacing;
}

/// The clock
fn time(session: &Session, flight: Option<&Flight>, ui: &mut Ui) {
    let (start, end) = flight.map_or((0.0, 0.0), |f| (first(f), last(f)));
    ui.label(
        egui::RichText::new(elapsed(session.playhead() - start, end - start))
            .font(theme::mono(13.0))
            .color(theme::ink_2()),
    );
}

/// The choice of the playback speed
fn speeds(session: &Session, ui: &mut Ui, calls: &mut Vec<Call>) {
    let labels = SPEEDS.map(|(_, label)| label);
    let selected = SPEEDS
        .iter()
        .position(|(speed, _)| (speed - session.speed()).abs() < 1e-9)
        .unwrap_or(2);
    if let Some(index) = widgets::dropdown(ui, "speed", &labels, selected) {
        calls.push(Call::new(
            "playback_set_speed",
            json!({ "speed": SPEEDS[index].0 }),
        ));
    }
}

/// The time bar and the playhead, in `size`. Returns the time clicked or dragged to.
fn scrubber(
    ui: &mut Ui,
    size: Vec2,
    (flight, selection): (Option<&Flight>, Option<std::ops::Range<f64>>),
    playhead: f64,
) -> Option<f64> {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, ui.is_enabled(), "Playhead"));
    // The playhead's knob stays inside the bar's room at both ends
    let bar = Rect::from_center_size(
        rect.center(),
        Vec2::new(rect.width() - 2.0 * KNOB_RADIUS, 8.0),
    );
    let painter = ui.painter();
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    painter.rect_filled(bar, radius, theme::sunken());
    let flight = flight?;
    let (start, end) = (first(flight), last(flight));
    if end <= start {
        return None;
    }
    let x = |t: f64| bar.left() + ((t - start) / (end - start)) as f32 * bar.width();

    let px = x(playhead);
    painter.rect_filled(
        Rect::from_x_y_ranges(bar.left()..=px, bar.y_range()),
        radius,
        theme::accent(),
    );
    // The selection, In to Out: a band over the bar, its ends marked
    if let Some(range) = selection {
        let (left, right) = (x(range.start), x(range.end));
        let band = Rect::from_x_y_ranges(left..=right, bar.y_range().expand(4.0));
        painter.rect_filled(band, 2.0, theme::accent().gamma_multiply(0.25));
        for edge in [left, right] {
            painter.line_segment(
                [
                    egui::pos2(edge, band.top()),
                    egui::pos2(edge, band.bottom()),
                ],
                Stroke::new(2.0, theme::accent()),
            );
        }
    }
    painter.circle(
        egui::pos2(px, bar.center().y),
        KNOB_RADIUS,
        theme::ink(),
        Stroke::new(2.0, theme::chrome()),
    );

    // The time moves sideways, as on the charts
    let mut response = response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    // Also while dragging, wherever the pointer goes: the time it is at
    let pointer = if response.dragged() {
        response.interact_pointer_pos()
    } else {
        response.hover_pos()
    };
    if let Some(pointer) = pointer {
        let x = pointer.x.clamp(bar.left(), bar.right());
        response = hover(ui, response, bar, x, start..end);
    }
    if response.dragged() {
        // Kept while the drag goes beyond the bar
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if response.is_pointer_button_down_on() || response.clicked() {
        let pointer = response.interact_pointer_pos()?;
        let fraction = ((pointer.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
        return Some(start + f64::from(fraction) * (end - start));
    }
    None
}

/// Under the pointer: the time, with a mark on the bar
fn hover(
    ui: &Ui,
    response: egui::Response,
    bar: Rect,
    x: f32,
    span: std::ops::Range<f64>,
) -> egui::Response {
    let std::ops::Range { start, end } = span;
    let t = start + f64::from((x - bar.left()) / bar.width()).clamp(0.0, 1.0) * (end - start);
    ui.painter().line_segment(
        [
            egui::pos2(x, bar.top() - 3.0),
            egui::pos2(x, bar.bottom() + 3.0),
        ],
        Stroke::new(1.0, theme::ink_3()),
    );
    // At once and while the pointer moves, not after it rests as egui's tooltips do; centered
    // above the bar at the pointer
    let mut tooltip = egui::Tooltip::for_widget(&response);
    tooltip.popup = tooltip
        .popup
        .at_position(egui::pos2(x, bar.top() - 4.0))
        .align(egui::RectAlign::TOP)
        .align_alternatives(&[]);
    tooltip.show(|ui| {
        let time = clock(t - start);
        ui.label(
            egui::RichText::new(time)
                .font(theme::mono(11.0))
                .color(theme::ink()),
        );
    });
    response
}

fn first(_flight: &Flight) -> f64 {
    0.0
}

fn last(flight: &Flight) -> f64 {
    flight.end()
}

/// The time at the playhead over the flight's duration, the first as wide as the second: the
/// clock keeps its width as the minutes gain a digit, and what is beside it its place
fn elapsed(at: f64, duration: f64) -> String {
    let total = clock(duration);
    format!("{:>width$} / {total}", clock(at), width = total.len())
}

/// `m:ss`, or `h:mm:ss` past an hour
pub fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::{clock, elapsed};
    #[test]
    fn the_clock_keeps_its_width_as_the_minutes_gain_a_digit() {
        assert_eq!(elapsed(599.0, 951.0), " 9:59 / 15:51");
        assert_eq!(elapsed(600.0, 951.0), "10:00 / 15:51");
        assert_eq!(elapsed(5.0, 3725.0), "   0:05 / 1:02:05");
        assert_eq!(elapsed(5.0, 65.0), "0:05 / 1:05");
    }

    #[test]
    fn clock_reads_minutes_then_hours() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(65.4), "1:05");
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(clock(-3.0), "0:00");
    }
}
