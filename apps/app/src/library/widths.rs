//! How wide the parts of the library are: their edges are dragged, a double click puts one back

use dronerefly_flight_views::internal::theme;
use egui::{CursorIcon, Rect, Sense, Stroke, Ui};
use serde::{Deserialize, Serialize};

/// Those the user chose. The others follow the window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Widths {
    /// The tags, aircraft and batteries
    filters: Option<f32>,
    /// What is told of the flight chosen
    flight: Option<f32>,
    /// The flights beside the player
    beside: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Filters,
    Flight,
    Beside,
}

/// The least the list of flights, or the player, keeps
const LIST: f32 = 300.0;
const PLAYER: f32 = 480.0;

impl Part {
    fn least(self) -> f32 {
        match self {
            Part::Filters => 160.0,
            Part::Flight => 240.0,
            Part::Beside => 220.0,
        }
    }

    fn most(self) -> f32 {
        match self {
            Part::Filters => 400.0,
            Part::Flight | Part::Beside => 560.0,
        }
    }
}

impl Widths {
    fn of(&mut self, part: Part) -> &mut Option<f32> {
        match part {
            Part::Filters => &mut self.filters,
            Part::Flight => &mut self.flight,
            Part::Beside => &mut self.beside,
        }
    }

    /// At the left and at the right of the list, in a room this wide. What was chosen is kept as
    /// it is when a smaller window leaves less.
    pub fn library(&self, room: f32) -> (f32, f32) {
        let (left, right) = match room < 1150.0 {
            true => (180.0, 276.0),
            false => (208.0, 320.0),
        };
        let left = within(self.filters.unwrap_or(left), Part::Filters, room);
        let right = within(self.flight.unwrap_or(right), Part::Flight, room);
        let right = right.min(room - LIST - left).max(Part::Flight.least());
        let left = left.min(room - LIST - right).max(Part::Filters.least());
        (left, right)
    }

    pub fn beside(&self, room: f32) -> f32 {
        let width = within(self.beside.unwrap_or(284.0), Part::Beside, room);
        width.min(room - PLAYER).max(Part::Beside.least())
    }

    /// Past there, the edge of the flights beside the player closes it
    pub fn unfolds_at(room: f32) -> f32 {
        const PAST: f32 = 80.0;
        Part::Beside.most().min(room - PLAYER) + PAST
    }

    /// The edge of a part, `rect` being where it is caught. `width` is that of the part with the
    /// pointer at a place. Whether there is a new width to keep.
    pub fn edge(
        &mut self,
        part: Part,
        rect: Rect,
        width: impl Fn(f32) -> f32,
        ui: &mut Ui,
    ) -> bool {
        let id = ui.scope_id().with(("library edge", part as u8));
        let response = ui
            .interact(rect, id, Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        if response.hovered() || response.dragged() {
            let line = Stroke::new(2.0, theme::accent());
            ui.painter().vline(rect.center().x, rect.y_range(), line);
        }
        if response.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            if let Some(at) = response.interact_pointer_pos() {
                let width = width(at.x).clamp(part.least(), part.most());
                *self.of(part) = Some(width);
            }
        }
        if response.double_clicked() {
            *self.of(part) = None;
        }
        response.drag_stopped() || response.double_clicked()
    }
}

fn within(width: f32, part: Part, room: f32) -> f32 {
    // Not a number, from a file changed by hand
    let width = if width.is_finite() { width } else { room };
    width.clamp(part.least(), part.most())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_keeps_its_room() {
        let widths = Widths {
            filters: Some(400.0),
            flight: Some(560.0),
            beside: Some(560.0),
        };
        assert_eq!(widths.library(1600.0), (400.0, 560.0));
        for room in [744.0, 900.0, 1100.0] {
            let (left, right) = widths.library(room);
            assert!(room - left - right >= LIST, "{room}: {left} {right}");
        }
        assert_eq!(widths.beside(1600.0), 560.0);
        assert_eq!(widths.beside(760.0), 280.0);
        assert_eq!(Widths::default().library(1400.0), (208.0, 320.0));
    }
}
