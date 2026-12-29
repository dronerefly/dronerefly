//! The events of the flight: a click moves the playhead to the event, and the list follows the
//! playhead from one event to the next

use dronerefly_model::{Event, EventKind, Flight, Severity};
use dronerefly_session::Call;
use egui::{Align2, CornerRadius, Sense, Ui, Vec2};
use serde_json::json;

use crate::theme;
use crate::ui::widgets;
use crate::units::Units;

const ROW_HEIGHT: f32 = 22.0;
const ROW_GAP: f32 = 2.0;

/// What the list keeps between frames
#[derive(Clone, Copy)]
struct Followed {
    /// The event at the playhead last frame: the list goes to it when it changes, and is free to
    /// scroll until then
    current: Option<usize>,
    /// The event last clicked: in sight already, the list stays where it is
    clicked: Option<usize>,
}

#[profiling::function]
pub fn ui(ui: &mut Ui, flight: &Flight, playhead: f64, units: Units, calls: &mut Vec<Call>) {
    if flight.events().is_empty() {
        let pane = super::Pane::Events;
        widgets::placeholder(ui, pane.icon(), pane.title(), "No events in this flight");
        return;
    }
    let start = 0.0;
    // The last event at or before the playhead
    let current = flight
        .events()
        .partition_point(|e| e.t <= playhead)
        .checked_sub(1);
    let id = ui.make_persistent_id("events_followed");
    let last = ui.data(|d| d.get_temp::<Followed>(id));
    let mut followed = Followed {
        current,
        clicked: last.and_then(|l| l.clicked),
    };
    let changed = last.is_none_or(|l| l.current != current);
    let follow = changed && (current.is_none() || followed.clicked != current);
    if changed {
        followed.clicked = None;
    }
    ui.spacing_mut().item_spacing.y = ROW_GAP;
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .content_margin(egui::Margin::same(super::PANEL_MARGIN))
        .show_rows(ui, ROW_HEIGHT, flight.events().len(), |ui, rows| {
            if follow {
                // From the first row drawn, the event's own may not be
                let first = ui.max_rect().left_top();
                let rows_down = current.unwrap_or(0) as f32 - rows.start as f32;
                let rect = egui::Rect::from_min_size(
                    first + Vec2::new(0.0, rows_down * (ROW_HEIGHT + ROW_GAP)),
                    Vec2::new(ui.available_width(), ROW_HEIGHT),
                );
                // At once where the list is new
                let animation = if last.is_some() {
                    ui.style().scroll_animation
                } else {
                    egui::style::ScrollAnimation::none()
                };
                ui.scroll_to_rect_animation(rect, Some(egui::Align::Center), animation);
            }
            for index in rows {
                let event = &flight.events()[index];
                if row(ui, event, event.t - start, current == Some(index), units) {
                    // The last one at that time, which the playhead then is at
                    followed.clicked = flight
                        .events()
                        .partition_point(|e| e.t <= event.t)
                        .checked_sub(1);
                    calls.push(Call::new("playback_seek", json!({ "t": event.t })));
                }
            }
        });
    ui.data_mut(|d| d.insert_temp(id, followed));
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
        dronerefly_flight_display::format::clock(since_start),
        theme::mono(12.0),
        theme::ink_3(),
    );
    let text_rect = rect
        .with_min_x(rect.left() + 62.0)
        .shrink2(Vec2::new(0.0, 2.0));
    // One line, cut with an ellipsis
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.to_owned(), theme::body(13.0), theme::ink());
    job.wrap = egui::text::TextWrapping::truncate_at_width(text_rect.width());
    let galley = painter.layout_job(job);
    painter.galley(
        egui::pos2(text_rect.left(), y - galley.size().y / 2.0),
        galley,
        theme::ink(),
    );
    response.clicked()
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
        EventKind::Snapshot => "Snapshot",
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

    #[test]
    fn the_list_follows_the_playhead_and_scrolls_freely_between_two_events() {
        let events = (0..200)
            .map(|i| Event {
                t: f64::from(i) * 10.0,
                kind: EventKind::Photo,
                severity: Severity::Info,
                message: None,
                value: None,
                count: 1,
                origin: dronerefly_model::EventOrigin::Recorded,
            })
            .collect();
        let flight = Flight::new(dronerefly_model::FlightData::from_frames(
            dronerefly_model::LogMeta::default(),
            dronerefly_model::FrameData {
                events,
                ..Default::default()
            },
        ));
        let ctx = egui::Context::default();
        let mut time = 0.0;
        // Half a second of frames at `playhead`: the times of the events in sight, and the seeks
        let mut show = |playhead: f64, mut events: Vec<egui::Event>| {
            let mut calls = Vec::new();
            let mut clocks = Vec::new();
            for _ in 0..60 {
                time += 1.0 / 60.0;
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(300.0, 300.0),
                    )),
                    time: Some(time),
                    events: std::mem::take(&mut events),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |panel| {
                    ui(panel, &flight, playhead, Units::default(), &mut calls);
                });
                output.textures_delta.clear();
                clocks = output
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) if s.clip_rect.contains(t.pos) => {
                            Some((t.galley.text().to_owned(), t.pos.y))
                        }
                        _ => None,
                    })
                    .collect();
            }
            (clocks, calls.len())
        };
        let y_of = |shown: &[(String, f32)], t: f64| {
            let clock = dronerefly_flight_display::format::clock(t);
            shown.iter().find(|(text, _)| *text == clock).map(|s| s.1)
        };

        assert!(y_of(&show(0.0, vec![]).0, 0.0).is_some());
        // An event far below, then the next: each at the middle
        for t in [1000.0, 1010.0] {
            let y = y_of(&show(t + 1.0, vec![]).0, t).expect("in sight");
            assert!((y - 150.0).abs() < 30.0, "{t} at {y}");
        }
        // The user's scroll stays while the event is the same, and the next one brings it back
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -900.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Unknown,
        };
        let over = egui::Event::PointerMoved(egui::pos2(150.0, 250.0));
        show(1012.0, vec![over, wheel]);
        assert_eq!(y_of(&show(1013.0, vec![]).0, 1010.0), None);
        let (shown, _) = show(1021.0, vec![]);
        assert!(y_of(&shown, 1020.0).is_some());

        // A click on another event leaves the list where it is
        let button = |pressed| egui::Event::PointerButton {
            pos: egui::pos2(150.0, 250.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let before = y_of(&shown, 1050.0).expect("in sight");
        let (_, seeks) = show(1021.0, vec![button(true), button(false)]);
        assert_eq!(seeks, 1);
        // The row under the pointer
        let row = (1020..1100)
            .step_by(10)
            .map(f64::from)
            .find(|&t| y_of(&shown, t).is_some_and(|y| (y - 2.0..y + 20.0).contains(&250.0)))
            .expect("a row under the pointer");
        assert_eq!(y_of(&show(row, vec![]).0, 1050.0), Some(before));
    }
}
