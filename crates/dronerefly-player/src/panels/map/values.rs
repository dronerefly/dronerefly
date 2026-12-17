//! The values under the map: those the user picked, in their order, from a short list of what
//! matters while the flight plays. Picked and ordered in a menu beside the layers' panel, a value
//! dragged by its row; the last one leaves first when the map has no room for them all.

use dronerefly_flight_map::ground;
use dronerefly_model::{BatteryChannel, BatteryId, Channel, Derived};
use dronerefly_session::Channels;
use egui::{vec2, CornerRadius, CursorIcon, Rect, Sense, Stroke, Ui};
use serde::{Deserialize, Serialize};

use crate::theme;
use crate::ui::widgets;

/// A value under the map
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapValue {
    Height,
    Dist,
    VSpeed,
    HSpeed,
    Vps,
    Agl,
    Altitude,
    Flown,
    Speed,
    Heading,
    Wind,
    Voltage,
}

/// What a value tells beyond its value now, in its hint
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extremes {
    Highest,
    Lowest,
    /// The fastest up and the fastest down
    UpAndDown,
    None,
}

impl MapValue {
    pub const ALL: [MapValue; 12] = [
        MapValue::Height,
        MapValue::Dist,
        MapValue::VSpeed,
        MapValue::HSpeed,
        MapValue::Vps,
        MapValue::Agl,
        MapValue::Altitude,
        MapValue::Flown,
        MapValue::Speed,
        MapValue::Heading,
        MapValue::Wind,
        MapValue::Voltage,
    ];

    /// Those shown at first
    pub fn defaults() -> Vec<MapValue> {
        MapValue::ALL[..6].to_vec()
    }

    /// Its name over its column
    pub fn name(self) -> &'static str {
        match self {
            MapValue::Height => "Height",
            MapValue::Dist => "Dist",
            MapValue::VSpeed => "V speed",
            MapValue::HSpeed => "H speed",
            MapValue::Vps => "VPS",
            MapValue::Agl => "AGL",
            MapValue::Altitude => "Alt",
            MapValue::Flown => "Flown",
            MapValue::Speed => "Speed",
            MapValue::Heading => "Heading",
            MapValue::Wind => "Wind",
            MapValue::Voltage => "Volts",
        }
    }

    /// Its name in full, in its hint and in the menu
    pub fn title(self) -> &'static str {
        match self {
            MapValue::Height => "Height",
            MapValue::Dist => "Distance to home",
            MapValue::VSpeed => "Vertical speed",
            MapValue::HSpeed => "Horizontal speed",
            MapValue::Vps => "Vision height",
            MapValue::Agl => "Height above ground",
            MapValue::Altitude => "Altitude",
            MapValue::Flown => "Distance flown",
            MapValue::Speed => "3D speed",
            MapValue::Heading => "Heading",
            MapValue::Wind => "Wind speed",
            MapValue::Voltage => "Battery voltage",
        }
    }

    /// The channel it shows of a flight: the distance is from the takeoff where the log doesn't
    /// tell the one to home
    pub fn channel_of(self, flight: Channels) -> Channel {
        let takeoff = Channel::Derived(Derived::DistanceToTakeoff);
        match self {
            MapValue::Dist if flight.has(takeoff) => takeoff,
            _ => self.channel(),
        }
    }

    fn channel(self) -> Channel {
        match self {
            MapValue::Height => Channel::HeightAboveTakeoff,
            MapValue::Dist => Channel::DistanceToHome,
            MapValue::VSpeed => Channel::VerticalSpeed,
            MapValue::HSpeed => Channel::HorizontalSpeed,
            MapValue::Vps => Channel::HeightAboveGroundMeasured,
            MapValue::Agl => ground::ABOVE_GROUND,
            MapValue::Altitude => Channel::AltitudeMsl,
            MapValue::Flown => Channel::DistanceTraveled,
            MapValue::Speed => Channel::Derived(Derived::Speed3d),
            MapValue::Heading => Channel::Attitude(dronerefly_model::Angle::Yaw),
            MapValue::Wind => Channel::WindSpeed,
            MapValue::Voltage => Channel::Battery(BatteryId::Total, BatteryChannel::Voltage),
        }
    }

    /// The digits after the point
    pub fn precision(self) -> usize {
        match self {
            MapValue::Dist | MapValue::Flown | MapValue::Heading => 0,
            MapValue::Voltage => 2,
            _ => 1,
        }
    }

    pub fn extremes(self) -> Extremes {
        match self {
            MapValue::VSpeed => Extremes::UpAndDown,
            MapValue::Voltage => Extremes::Lowest,
            MapValue::Vps | MapValue::Heading => Extremes::None,
            _ => Extremes::Highest,
        }
    }

    /// From its id, as the state and `VIEWER_TELEMETRY` write it
    pub fn from_id(id: &str) -> Option<MapValue> {
        serde_json::from_value(serde_json::Value::String(id.trim().to_owned())).ok()
    }
}

/// Moves the value shown at `from` to `to` among those shown
pub fn reorder(shown: &mut Vec<MapValue>, from: usize, to: usize) {
    if from >= shown.len() || from == to {
        return;
    }
    let value = shown.remove(from);
    shown.insert(to.min(shown.len()), value);
}

/// Shows a value at the end of those shown, or no longer
pub fn toggle(shown: &mut Vec<MapValue>, value: MapValue) {
    match shown.iter().position(|&v| v == value) {
        Some(index) => {
            shown.remove(index);
        }
        None => shown.push(value),
    }
}

const ROW: f32 = 24.0;
const WIDTH: f32 = 200.0;

/// The menu of the values: those shown first in their order, each dragged by its row to another
/// place, then the others; a click shows a value or no longer. Those the flight doesn't have are
/// faded. A reset to those shown at first at the bottom.
pub fn menu(ui: &mut Ui, shown: &mut Vec<MapValue>, has: impl Fn(MapValue) -> bool) {
    ui.set_width(WIDTH);
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let rows: Vec<MapValue> = shown
        .iter()
        .copied()
        .chain(MapValue::ALL.into_iter().filter(|v| !shown.contains(v)))
        .collect();
    let mut cells = Vec::with_capacity(shown.len());
    let mut dragged = None;
    let mut dropped = None;
    let mut clicked = None;
    for (index, &value) in rows.iter().enumerate() {
        let on = index < shown.len();
        // A line between those shown and the others
        if index == shown.len() && index > 0 {
            rule(ui);
        }
        let (rect, response) = ui.allocate_exact_size(
            vec2(WIDTH, ROW),
            if on {
                Sense::click_and_drag()
            } else {
                Sense::click()
            },
        );
        if on {
            cells.push(rect);
        }
        if response.dragged() {
            dragged = Some(index);
        }
        if response.drag_stopped() {
            dropped = Some(index);
        }
        if response.clicked() {
            clicked = Some(value);
        }
        let present = has(value);
        let response = if present {
            response
        } else {
            response.on_hover_text("Not in this flight")
        };
        paint_row(
            ui,
            rect,
            value,
            on,
            present,
            response.hovered() || response.dragged(),
        );
        if on && !response.dragged() {
            response.on_hover_cursor(CursorIcon::Grab);
        }
    }
    rule(ui);
    let (rect, reset) = ui.allocate_exact_size(vec2(WIDTH, ROW), Sense::click());
    if reset.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme::CONTROL_RADIUS),
            theme::wash_hover(),
        );
    }
    ui.painter().text(
        rect.left_center() + vec2(8.0, 0.0),
        egui::Align2::LEFT_CENTER,
        "Reset",
        theme::body(13.0),
        theme::ink_2(),
    );
    if reset.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        *shown = MapValue::defaults();
        return;
    }

    // Where a dragged value would go: a line across there
    if let Some(from) = dragged {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if let Some(to) = drop_index(ui, &cells, from) {
            if to != from {
                let y = if to > from {
                    cells[to].bottom()
                } else {
                    cells[to].top()
                };
                ui.painter().hline(
                    cells[to].x_range().shrink(4.0),
                    y,
                    Stroke::new(2.0, theme::accent()),
                );
            }
        }
    }
    if let Some(from) = dropped {
        if let Some(to) = drop_index(ui, &cells, from) {
            reorder(shown, from, to);
        }
    } else if let Some(value) = clicked {
        toggle(shown, value);
    }
}

/// The place among those shown a value dragged from `from` would take, from the pointer
fn drop_index(ui: &Ui, cells: &[Rect], from: usize) -> Option<usize> {
    let y = ui.input(|i| i.pointer.interact_pos())?.y;
    let before = cells
        .iter()
        .enumerate()
        .filter(|(index, cell)| *index != from && cell.center().y < y)
        .count();
    Some(before)
}

/// A value's row: a grip on the left when shown, its name, a check on the right when shown
fn paint_row(ui: &Ui, rect: Rect, value: MapValue, on: bool, present: bool, lit: bool) {
    let painter = ui.painter();
    if lit {
        painter.rect_filled(
            rect,
            CornerRadius::same(theme::CONTROL_RADIUS),
            theme::wash_hover(),
        );
    }
    if on {
        // Two columns of three dots
        let center = rect.left_center() + vec2(10.0, 0.0);
        for dx in [-2.0, 2.0] {
            for dy in [-4.0, 0.0, 4.0] {
                painter.circle_filled(center + vec2(dx, dy), 1.0, theme::ink_4());
            }
        }
    }
    let ink = match (present, on || lit) {
        (false, _) => theme::ink_4(),
        (true, true) => theme::ink(),
        (true, false) => theme::ink_2(),
    };
    painter.text(
        rect.left_center() + vec2(22.0, 0.0),
        egui::Align2::LEFT_CENTER,
        value.title(),
        theme::body(13.0),
        ink,
    );
    if on {
        widgets::check(
            painter,
            egui::pos2(rect.right() - 12.0, rect.center().y),
            theme::ink_2(),
        );
    }
}

/// A line across the menu, with room around it
fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(WIDTH, 9.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, theme::line()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_written_and_read_by_its_id() {
        for value in MapValue::ALL {
            let id = serde_json::to_value(value).unwrap();
            assert_eq!(MapValue::from_id(id.as_str().unwrap()), Some(value));
        }
        assert_eq!(MapValue::from_id("v_speed"), Some(MapValue::VSpeed));
        assert_eq!(MapValue::from_id("nope"), None);
    }

    #[test]
    fn a_value_moves_among_those_shown() {
        let mut shown = MapValue::defaults();
        reorder(&mut shown, 5, 0);
        assert_eq!(shown[0], MapValue::Agl);
        assert_eq!(shown[1], MapValue::Height);
        reorder(&mut shown, 0, 5);
        assert_eq!(shown, MapValue::defaults());
        // Past the end, to the end
        reorder(&mut shown, 0, 9);
        assert_eq!(shown.last(), Some(&MapValue::Height));
    }

    #[test]
    fn a_value_shown_goes_last_and_hidden_leaves() {
        let mut shown = vec![MapValue::Height, MapValue::Dist];
        toggle(&mut shown, MapValue::Wind);
        assert_eq!(shown, [MapValue::Height, MapValue::Dist, MapValue::Wind]);
        toggle(&mut shown, MapValue::Height);
        assert_eq!(shown, [MapValue::Dist, MapValue::Wind]);
    }
}
