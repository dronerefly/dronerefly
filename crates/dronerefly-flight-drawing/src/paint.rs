//! What a view asks its host to draw, in points from its top left corner.

use dronerefly_flight_display::chart::LineColor;
use dronerefly_flight_display::Hue;

/// The colors of the views, in light and in dark, as 0xRRGGBB
pub mod palette {
    pub const ACCENT: [u32; 2] = [0x2f8cff, 0x2f8cff];
    /// Behind the views
    pub const CONTENT: [u32; 2] = [0xfbfbfc, 0x131417];
    pub const INK: [u32; 2] = [0x16181d, 0xeceef1];
    pub const WARNING: [u32; 2] = [0xb87a0b, 0xf0b43c];
    pub const ERROR: [u32; 2] = [0xd63a37, 0xf25f5c];
    /// What is laid over a surface to draw a line on it
    pub const WASH: [u32; 2] = [0x000000, 0xffffff];

    /// How much of `INK` the text beside the main one has
    pub const INK_3: [f32; 2] = [0.64, 0.56];
    /// How much of `WASH` a line has
    pub const LINE: [f32; 2] = [0.10, 0.09];
}

/// A color by what it is for
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tint {
    Accent,
    Content,
    /// The values written along an axis
    Faint,
    /// The lines of a grid
    Line,
    Warning,
    Error,
    /// Of a line of a chart
    Of(LineColor),
}

/// Red, green and blue, then the opacity from 0 to 1
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba(pub [u8; 3], pub f32);

impl Tint {
    /// In light, then in dark
    pub fn both(self) -> [Rgba; 2] {
        let of = |colors: [u32; 2], opacity: [f32; 2]| {
            [0, 1].map(|i| {
                let [_, r, g, b] = colors[i].to_be_bytes();
                Rgba([r, g, b], opacity[i])
            })
        };
        const FULL: [f32; 2] = [1.0, 1.0];
        match self {
            Tint::Accent => of(palette::ACCENT, FULL),
            Tint::Content => of(palette::CONTENT, FULL),
            Tint::Faint => of(palette::INK, palette::INK_3),
            Tint::Line => of(palette::WASH, palette::LINE),
            Tint::Warning => of(palette::WARNING, FULL),
            Tint::Error => of(palette::ERROR, FULL),
            Tint::Of(LineColor::Hue(hue)) => hue_of(hue),
            // Its own opacity is left out, as the app does
            Tint::Of(LineColor::Given([r, g, b, _])) => [Rgba([r, g, b], 1.0); 2],
        }
    }
}

fn hue_of(hue: Hue) -> [Rgba; 2] {
    [false, true].map(|dark| Rgba(hue.rgb(dark), 1.0))
}

/// A color and how much of it is seen
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub tint: Tint,
    pub opacity: f32,
}

impl Tint {
    pub fn opacity(self, opacity: f32) -> Color {
        Color {
            tint: self,
            opacity,
        }
    }
}

impl From<Tint> for Color {
    fn from(tint: Tint) -> Color {
        tint.opacity(1.0)
    }
}

impl Color {
    pub fn rgba(self, dark: bool) -> Rgba {
        let Rgba(rgb, opacity) = self.tint.both()[usize::from(dark)];
        Rgba(rgb, opacity * self.opacity)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    /// Never of a size under 0
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        let (w, h) = (w.max(0.0), h.max(0.0));
        Rect { x, y, w, h }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    pub color: Color,
    pub width: f32,
    /// Rounds the ends, the joints always being so
    pub is_round: bool,
    /// The length of the dashes and of what is between them
    pub dash: Option<f32>,
}

impl Stroke {
    pub fn new(color: impl Into<Color>, width: f32) -> Stroke {
        Stroke {
            color: color.into(),
            width,
            is_round: false,
            dash: None,
        }
    }

    pub fn round(self) -> Stroke {
        Stroke {
            is_round: true,
            ..self
        }
    }

    pub fn dashed(self, dash: f32) -> Stroke {
        Stroke {
            dash: Some(dash),
            ..self
        }
    }
}

/// Where a text is from its place: its middle is always at its height
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// The size of the texts, all in the font of the numbers
pub const TEXT: f32 = 11.0;

/// An order
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Rect {
        rect: Rect,
        fill: Color,
    },
    /// Through points, two at least
    Line {
        points: Vec<[f32; 2]>,
        stroke: Stroke,
    },
    /// Closed, and filled
    Shape {
        points: Vec<[f32; 2]>,
        fill: Color,
    },
    /// A disc and its edge
    Dot {
        at: [f32; 2],
        radius: f32,
        fill: Color,
        edge: Stroke,
    },
    Text {
        text: String,
        at: [f32; 2],
        align: Align,
        color: Color,
    },
    /// Nothing is drawn out of it until `Unclip`
    Clip(Rect),
    Unclip,
}

/// The orders, in the order to carry them out
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawing(pub Vec<Op>);

impl Drawing {
    pub fn rect(&mut self, rect: Rect, fill: impl Into<Color>) {
        let fill = fill.into();
        self.0.push(Op::Rect { rect, fill });
    }

    pub fn segment(&mut self, from: [f32; 2], to: [f32; 2], stroke: Stroke) {
        self.line(vec![from, to], stroke);
    }

    pub fn line(&mut self, points: Vec<[f32; 2]>, stroke: Stroke) {
        self.0.push(Op::Line { points, stroke });
    }

    pub fn text(&mut self, text: String, at: [f32; 2], align: Align, color: impl Into<Color>) {
        let color = color.into();
        self.0.push(Op::Text {
            text,
            at,
            align,
            color,
        });
    }

    /// Draws within a room only
    pub fn clipped(&mut self, room: Rect, draw: impl FnOnce(&mut Drawing)) {
        self.0.push(Op::Clip(room));
        draw(self);
        self.0.push(Op::Unclip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_has_its_opacity_and_that_of_its_tint() {
        let line = Tint::Line.opacity(0.5);
        assert_eq!(line.rgba(false), Rgba([0, 0, 0], 0.05));
        assert_eq!(line.rgba(true), Rgba([255, 255, 255], 0.045));
        let given = Tint::Of(LineColor::Given([1, 2, 3, 0]));
        assert_eq!(Color::from(given).rgba(true), Rgba([1, 2, 3], 1.0));
    }
}
