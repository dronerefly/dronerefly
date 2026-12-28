//! How the library folds and unfolds: the flight comes in from its right and pushes it into a
//! column, or covers it, and goes back the same way

use egui::emath::GuiRounding;

/// Seconds from one place to the other
const LASTS: f32 = 0.34;
/// The longest step of a frame: a flight that takes long to draw the first time doesn't skip it
const STEP: f32 = 1.0 / 30.0;

/// What the window shows
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    /// The library
    Library,
    /// The library in a column, and the flight
    Column,
    /// The flight
    Flight,
}

/// Where things are between two places
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shape {
    /// The left of the flight
    pub edge: f32,
    /// From 0 without the flight to 1 with it
    pub open: f32,
    /// From 0 with the library whole to 1 in its column
    pub fold: f32,
}

impl Shape {
    fn between(self, to: Shape, part: f32) -> Shape {
        Shape {
            edge: egui::lerp(self.edge..=to.edge, part),
            open: egui::lerp(self.open..=to.open, part),
            fold: egui::lerp(self.fold..=to.fold, part),
        }
    }
}

#[derive(Default)]
pub struct Slide {
    place: Option<Place>,
    from: Shape,
    /// The last one given
    now: Shape,
    /// How far it is on its way, by the time: 1 when it is there
    part: f32,
    /// The edge of the flight where it is open: it is as wide on its way
    opened: f32,
    /// `VIEWER_SLIDE`: stops at this part of its way, for a capture
    pub stop: Option<f32>,
}

impl Slide {
    /// Without a flight nothing slides: the library takes its place at once
    pub fn forget(&mut self) {
        self.place = None;
    }

    /// Where things are in this frame, the window showing `place`, whose left is `left` and where the
    /// flight's edge is `edge`
    pub fn follow(&mut self, place: Place, edge: f32, left: f32, ctx: &egui::Context) -> Shape {
        let mut to = Shape {
            edge,
            open: if place == Place::Library { 0.0 } else { 1.0 },
            fold: if place == Place::Column { 1.0 } else { 0.0 },
        };
        if place != Place::Library {
            self.opened = edge;
        }
        if self.place != Some(place) {
            self.from = self.now;
            // Nothing is seen of the library: it is already as it will be
            if self.from.edge <= left {
                self.from.fold = to.fold;
            }
            self.part = if self.place.is_some() { 0.0 } else { 1.0 };
            self.place = Some(place);
        } else if self.is_moving() {
            let step = ctx.input(|i| i.unstable_dt).min(STEP);
            self.part = (self.part + step / LASTS).min(self.stop.unwrap_or(1.0));
        }
        // Under the flight, the library stays as it was
        if place == Place::Flight {
            to.fold = self.from.fold;
        }
        let eased = 1.0 - (1.0 - self.part).powi(3);
        self.now = match self.is_moving() {
            true => self.from.between(to, eased),
            false => to,
        };
        // Between two pixels, the texts would tremble
        self.now.edge = self.now.edge.round_to_pixels(ctx.pixels_per_point());
        if self.is_moving() && self.stop.is_none_or(|stop| self.part < stop) {
            ctx.request_repaint();
        }
        self.now
    }

    pub fn is_moving(&self) -> bool {
        self.part < 1.0
    }

    /// Whether the flight has yet to be there
    pub fn is_coming(&self) -> bool {
        self.place == Some(Place::Library) || self.part < self.stop.unwrap_or(1.0)
    }

    /// Where the flight starts when it is open, for its width not to change as it comes and goes
    pub fn opened(&self) -> f32 {
        self.opened
    }

    /// Whether the flight comes to be alone, or was
    pub fn is_alone(&self, left: f32) -> bool {
        self.opened <= left
    }
}

/// What goes out is gone, from 1 to 0, before what comes in its place is seen, from 0 to 1
pub fn faded(part: f32) -> (f32, f32) {
    const HALF: f32 = 0.45;
    let gone = 1.0 - (part / HALF).min(1.0);
    (gone, ((part - HALF) / (1.0 - HALF)).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_from_place_to_place_and_turns_back_from_where_it_is() {
        let ctx = egui::Context::default();
        let mut slide = Slide::default();
        let mut now = 0.0;
        let mut frame = |place, edge| {
            now += 1.0 / 60.0;
            let input = egui::RawInput {
                time: Some(now),
                ..Default::default()
            };
            let mut shape = Shape::default();
            let mut output = ctx.run_ui(input, |ui| {
                shape = slide.follow(place, edge, 0.0, ui.ctx());
            });
            output.textures_delta.clear();
            (shape, slide.is_moving())
        };
        // There at once the first time
        let (whole, moving) = frame(Place::Library, 1000.0);
        assert_eq!((whole.edge, whole.open, moving), (1000.0, 0.0, false));
        let mut last = whole;
        for _ in 0..10 {
            let (shape, moving) = frame(Place::Column, 280.0);
            assert!(moving && shape.edge <= last.edge && shape.fold >= last.fold);
            last = shape;
        }
        // Closed on its way
        let (back, _) = frame(Place::Library, 1000.0);
        assert_eq!(back, last);
        let shapes: Vec<_> = (0..40).map(|_| frame(Place::Library, 1000.0)).collect();
        assert_eq!(shapes.last(), Some(&(whole, false)));
        // Under the flight alone the library doesn't fold, and it comes back in its column
        for _ in 0..40 {
            assert_eq!(frame(Place::Flight, 0.0).0.fold, 0.0);
        }
        assert_eq!(frame(Place::Column, 280.0).0.fold, 1.0);
    }
}
