//! The names of a chart's lines and their values, above them, for a host that has only a canvas:
//! a press on one hides its line.

use dronerefly_flight_display::ChartOptions;
use dronerefly_model::Channel;

use crate::chart::{Lines, Read, LEFT};
use crate::paint::{Align, Drawing, Face, Font, Rect, Tint, Written};

/// How wide a text is in a font, as the host writes it
pub type Measure<'a> = &'a dyn Fn(Font, &str) -> f32;

const ROW: f32 = 20.0;
const NAME: Font = Font::new(Face::Sans, 400, 12.0);
const VALUE: Font = Font::new(Face::Mono, 400, 12.0);
/// The letters a value has at least, so that the next ones stay where they are
const LEAST: usize = 7;
const MARK: f32 = 15.0;
const GAP: f32 = 14.0;

/// The legend of a chart, and where each of its lines is in it
#[derive(Debug, Default, PartialEq)]
pub struct Legend {
    pub drawing: Drawing,
    pub height: f32,
    pub places: Vec<(Rect, Channel)>,
}

impl Legend {
    /// The one of a chart `w` wide, its values at `t`: nothing where its host wants none
    pub fn new(
        lines: &Lines,
        options: &ChartOptions,
        read: &Read,
        t: f64,
        w: f32,
        measure: Measure,
    ) -> Legend {
        let mut legend = Legend::default();
        if !options.legend || lines.traces.is_empty() {
            return legend;
        }
        let [mut x, mut y] = [LEFT, 2.0];
        for line in &lines.traces {
            let value = lines.value(line, read, t);
            let name = measure(NAME, &line.name);
            let letters = value.chars().count().max(LEAST);
            let wide = MARK + name + 6.0 + letters as f32 * VALUE.size * 0.6;
            if x > LEFT && x + wide > w - 4.0 {
                (x, y) = (LEFT, y + ROW);
            }
            let middle = y + ROW / 2.0;
            let is_hidden = options.hidden.contains(&line.channel.id());
            let (mark, ink, soft) = match is_hidden {
                true => (Tint::Off, Tint::Off, Tint::Off),
                false => (Tint::Of(line.color), Tint::Ink, Tint::Soft),
            };
            let drawing = &mut legend.drawing;
            drawing.round_rect(Rect::new(x, middle - 1.5, 10.0, 3.0), 1.5, mark);
            let mut write = |text: &str, x: f32, font: Font, ink: Tint| {
                let text = Written::new(text, [x, middle], ink);
                drawing.write(text.align(Align::Left).font(font));
            };
            write(&line.name, x + MARK, NAME, soft);
            if !is_hidden {
                write(&value, x + MARK + name + 6.0, VALUE, ink);
            }
            let place = Rect::new(x, y, wide, ROW);
            legend.places.push((place, line.channel));
            x += wide + GAP;
        }
        legend.height = y + ROW + 2.0;
        legend
    }

    /// The line named at a place
    pub fn at(&self, [x, y]: [f32; 2]) -> Option<Channel> {
        let mut places = self.places.iter();
        let found = places.find(|(place, _)| place.holds([x, y]));
        found.map(|(_, channel)| *channel)
    }
}
