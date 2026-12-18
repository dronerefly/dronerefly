//! The events of the flight: a click moves the playhead to the event

use dronerefly_model::{Event, EventKind, FlightLog, Severity};
use dronerefly_session::Call;
use egui::{Align2, CornerRadius, Sense, Ui, Vec2};
use serde_json::json;

use crate::theme;
use crate::ui::widgets;
use crate::units::Units;

const ROW_HEIGHT: f32 = 22.0;

#[profiling::function]
pub fn ui(ui: &mut Ui, flight: &FlightLog, playhead: f64, units: Units, calls: &mut Vec<Call>) {
    if flight.events.is_empty() {
        let pane = super::Pane::Events;
        widgets::placeholder(ui, pane.icon(), pane.title(), "No events in this flight");
        return;
    }
    let start = flight.timeline.t.first().copied().unwrap_or(0.0);
    // The last event at or before the playhead
    let current = flight
        .events
        .partition_point(|e| e.t <= playhead)
        .checked_sub(1);
    ui.spacing_mut().item_spacing.y = 2.0;
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .content_margin(egui::Margin::same(super::PANEL_MARGIN))
        .show_rows(ui, ROW_HEIGHT, flight.events.len(), |ui, rows| {
            for index in rows {
                let event = &flight.events[index];
                if row(ui, event, event.t - start, current == Some(index), units) {
                    calls.push(Call::new("playback_seek", json!({ "t": event.t })));
                }
            }
        });
}

/// One event; true when clicked
fn row(ui: &mut Ui, event: &Event, since_start: f64, current: bool, units: Units) -> bool {
    let size = Vec2::new(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let text = text(event, units);
    let text = text.as_str();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    let painter = ui.painter();
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    if current {
        painter.rect_filled(rect, radius, theme::wash_selected());
    }
    if response.hovered() {
        painter.rect_filled(rect, radius, theme::wash());
    }
    let color = severity_color(event.severity);
    let y = rect.center().y;
    painter.circle_filled(egui::pos2(rect.left() + 7.0, y), 2.5, color);
    painter.text(
        egui::pos2(rect.left() + 16.0, y),
        Align2::LEFT_CENTER,
        crate::timeline::clock(since_start),
        theme::mono(12.0),
        theme::ink_3(),
    );
    let text_rect = rect
        .with_min_x(rect.left() + 62.0)
        .shrink2(Vec2::new(0.0, 2.0));
    // One line, cut with an ellipsis: the whole text is in the tooltip
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.to_owned(), theme::body(13.0), theme::ink());
    job.wrap = egui::text::TextWrapping::truncate_at_width(text_rect.width());
    let galley = painter.layout_job(job);
    painter.galley(
        egui::pos2(text_rect.left(), y - galley.size().y / 2.0),
        galley,
        theme::ink(),
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(text)
        .clicked()
}

/// The color of an event's dot
pub(super) fn severity_color(severity: Severity) -> egui::Color32 {
    match severity {
        Severity::Info => theme::ink_3(),
        Severity::Caution => theme::ink_2(),
        Severity::Warning => theme::warning(),
        Severity::Critical => theme::error(),
    }
}

/// The name of an event without its own message
pub fn kind_label(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Message => "Message",
        EventKind::Photo => "Photo",
        EventKind::VideoStart => "Video started",
        EventKind::VideoStop => "Video stopped",
        EventKind::Takeoff => "Takeoff",
        EventKind::Landing => "Landing",
        EventKind::LowBattery => "Low battery",
        EventKind::CriticalBattery => "Critical battery",
        EventKind::AutomaticAction => "Automatic action",
        EventKind::FlightMode => "Flight mode",
        EventKind::ReturnHome => "Return home",
        EventKind::HomePoint => "Home point",
        EventKind::Setting => "Setting",
        EventKind::BatteryLevel => "Battery level",
        EventKind::Farthest => "Farthest point",
        EventKind::GnssUnused => "GPS not used",
        EventKind::SignalLost => "Signal lost",
        EventKind::Unknown => "Event",
    }
}

/// What an event says, its value in the user's units, or else the name of its kind
pub fn text(event: &Event, units: Units) -> String {
    event
        .text(|quantity, value| {
            let shown = units.convert(quantity, value);
            format!("{shown:.0} {}", units.unit(quantity))
        })
        .unwrap_or_else(|| match (event.kind, event.count) {
            (EventKind::Photo, count @ 2..) => format!("Series of {count} photos"),
            (kind, _) => kind_label(kind).to_owned(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_series_of_photos_tells_how_many() {
        let photos = |count: u32| Event {
            t: 0.0,
            kind: EventKind::Photo,
            severity: Severity::Info,
            message: None,
            value: None,
            count,
            origin: dronerefly_model::EventOrigin::Recorded,
        };
        assert_eq!(text(&photos(1), Units::default()), "Photo");
        assert_eq!(text(&photos(5), Units::default()), "Series of 5 photos");
    }
}
