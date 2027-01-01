//! What a view asks its host to draw, in points from its top left corner.

use dronerefly_flight_display::chart::LineColor;
use dronerefly_flight_display::{Hue, Shade};

/// The colors of the views, in light and in dark, as 0xRRGGBB
pub mod palette {
    pub const ACCENT: [u32; 2] = [0x4a8cf0, 0x4a8cf0];
    /// Behind the views
    pub const CONTENT: [u32; 2] = [0xe9edf3, 0x1d2129];
    pub const INK: [u32; 2] = [0x1b2230, 0xe9ecf2];
    /// Of what is pressed, and under a value
    pub const CONTROL: [u32; 2] = [0xd5dce7, 0x2d333e];
    pub const SUCCESS: [u32; 2] = [0x1a7f4e, 0x4cc78a];
    pub const WARNING: [u32; 2] = [0xa86e06, 0xf0b43c];
    pub const ERROR: [u32; 2] = [0xc72f2c, 0xf25f5c];
    /// What is laid over a surface to draw a line on it, or to mark it: of the tint of the surfaces
    pub const WASH: [u32; 2] = [0x2b4470, 0x96b4eb];

    /// How much of `INK` the text beside the main one has, the less the farther
    pub const INK_2: [f32; 2] = [0.78, 0.72];
    pub const INK_3: [f32; 2] = [0.70, 0.56];
    /// The same, of what is off
    pub const INK_4: [f32; 2] = [0.30, 0.28];
    /// What lies over the map is on, and how much of it
    pub const PANE: [u32; 2] = [0xeef2f7, 0x1a1e25];
    pub const PANE_SHARE: [f32; 2] = [0.82, 0.74];
    /// How much of `WASH` a line has
    pub const LINE: [f32; 2] = [0.14, 0.16];
}

/// A color by what it is for
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tint {
    Accent,
    Content,
    Control,
    Ink,
    /// What says what a value is
    Soft,
    /// The values written along an axis
    Faint,
    Off,
    /// Under what lies over the map
    Pane,
    /// Under a menu
    Panel,
    /// The lines of a grid
    Line,
    Success,
    Warning,
    Error,
    Hue(Hue),
    /// Its own in light and in dark, as 0xRRGGBB
    Pair([u32; 2]),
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
            Tint::Content | Tint::Panel => of(palette::CONTENT, FULL),
            Tint::Control => of(palette::CONTROL, FULL),
            Tint::Ink => of(palette::INK, FULL),
            Tint::Soft => of(palette::INK, palette::INK_2),
            Tint::Off => of(palette::INK, palette::INK_4),
            Tint::Pane => of(palette::PANE, palette::PANE_SHARE),
            Tint::Success => of(palette::SUCCESS, FULL),
            Tint::Pair(colors) => of(colors, FULL),
            Tint::Hue(hue) => hue_of(hue),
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

impl From<Shade> for Tint {
    fn from(shade: Shade) -> Tint {
        match shade {
            Shade::Normal => Tint::Hue(Hue::Blue),
            Shade::Automatic => Tint::Hue(Hue::Teal),
            Shade::Assisted => Tint::Hue(Hue::Purple),
            Shade::Neutral => Tint::Hue(Hue::Gray),
            Shade::Success => Tint::Success,
            Shade::Warning => Tint::Warning,
            Shade::Error => Tint::Error,
        }
    }
}

/// The color of a state in its lane, gray where nothing happens
pub fn state(shade: Shade, label: &str) -> Tint {
    match shade {
        Shade::Neutral if label == "On ground" => Tint::Hue(Hue::Gray),
        Shade::Neutral => Tint::Hue(Hue::Blue),
        Shade::Success => Tint::Hue(Hue::Green),
        Shade::Warning => Tint::Hue(Hue::Orange),
        other => other.into(),
    }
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

    pub fn holds(&self, [x, y]: [f32; 2]) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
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

/// Where a text is from its place
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// Of the names
    Sans,
    /// Of the numbers
    Mono,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Font {
    pub face: Face,
    pub weight: u16,
    pub size: f32,
}

impl Font {
    pub const NAMES: Font = Font::new(Face::Sans, 400, 11.0);
    pub const NUMBERS: Font = Font::new(Face::Mono, 400, 11.0);

    pub const fn new(face: Face, weight: u16, size: f32) -> Font {
        Font { face, weight, size }
    }

    /// As a canvas takes it
    pub fn css(self) -> String {
        let face = match self.face {
            Face::Sans => "Inter, sans-serif",
            Face::Mono => "'Geist Mono', monospace",
        };
        format!("{} {}px {face}", self.weight, self.size)
    }

    /// How wide a text is in the font of the numbers, where all letters are as wide
    pub fn width(self, text: &str) -> f32 {
        debug_assert_eq!(self.face, Face::Mono);
        text.chars().count() as f32 * self.size * 0.6
    }
}

/// A text: its middle is at the height of its place, or its foot
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub text: String,
    pub at: [f32; 2],
    pub color: Color,
    pub align: Align,
    pub font: Font,
    pub stands: bool,
    /// Three points wide, half of them around the letters
    pub halo: Option<Color>,
}

impl Written {
    /// A name centered on its place
    pub fn new(text: impl Into<String>, at: [f32; 2], color: impl Into<Color>) -> Written {
        Written {
            text: text.into(),
            at,
            color: color.into(),
            align: Align::Center,
            font: Font::NAMES,
            stands: false,
            halo: None,
        }
    }

    pub fn align(self, align: Align) -> Written {
        Written { align, ..self }
    }

    pub fn font(self, font: Font) -> Written {
        Written { font, ..self }
    }

    /// Its foot at its place
    pub fn standing(self) -> Written {
        Written {
            stands: true,
            ..self
        }
    }

    pub fn halo(self, color: impl Into<Color>) -> Written {
        Written {
            halo: Some(color.into()),
            ..self
        }
    }
}

/// An order
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// Its corners round by a radius
    Rect {
        rect: Rect,
        radius: f32,
        fill: Color,
    },
    /// The edge of one
    Edge {
        rect: Rect,
        radius: f32,
        stroke: Stroke,
    },
    /// Through points, two at least
    Line {
        points: Vec<[f32; 2]>,
        stroke: Stroke,
    },
    /// Closed
    Loop {
        points: Vec<[f32; 2]>,
        stroke: Stroke,
    },
    /// Closed, and filled
    Shape {
        points: Vec<[f32; 2]>,
        fill: Color,
    },
    /// A disc, and its edge
    Dot {
        at: [f32; 2],
        radius: f32,
        fill: Color,
        edge: Option<Stroke>,
    },
    /// A part of a circle, from an angle to another: in radians from the right, clockwise
    Arc {
        at: [f32; 2],
        radius: f32,
        angles: [f32; 2],
        stroke: Stroke,
    },
    Text(Written),
    /// Nothing is drawn out of it until `Back`
    Clip {
        rect: Rect,
        radius: f32,
    },
    /// The same, of a disc
    ClipDisc {
        at: [f32; 2],
        radius: f32,
    },
    /// Until `Back` all is drawn from a place, turned around it in radians clockwise, and larger
    Place {
        at: [f32; 2],
        turn: f32,
        scale: f32,
    },
    /// As before the last `Clip`, `ClipDisc` or `Place`
    Back,
}

/// The orders, in the order to carry them out
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawing(pub Vec<Op>);

impl Drawing {
    pub fn rect(&mut self, rect: Rect, fill: impl Into<Color>) {
        self.round_rect(rect, 0.0, fill);
    }

    pub fn round_rect(&mut self, rect: Rect, radius: f32, fill: impl Into<Color>) {
        let fill = fill.into();
        self.0.push(Op::Rect { rect, radius, fill });
    }

    pub fn shape(&mut self, points: Vec<[f32; 2]>, fill: impl Into<Color>) {
        let fill = fill.into();
        self.0.push(Op::Shape { points, fill });
    }

    pub fn disc(&mut self, at: [f32; 2], radius: f32, fill: impl Into<Color>) {
        let (fill, edge) = (fill.into(), None);
        self.0.push(Op::Dot {
            at,
            radius,
            fill,
            edge,
        });
    }

    pub fn arc(&mut self, at: [f32; 2], radius: f32, angles: [f32; 2], stroke: Stroke) {
        self.0.push(Op::Arc {
            at,
            radius,
            angles,
            stroke,
        });
    }

    pub fn circle(&mut self, at: [f32; 2], radius: f32, stroke: Stroke) {
        self.arc(at, radius, [0.0, std::f32::consts::TAU], stroke);
    }

    pub fn segment(&mut self, from: [f32; 2], to: [f32; 2], stroke: Stroke) {
        self.line(vec![from, to], stroke);
    }

    pub fn line(&mut self, points: Vec<[f32; 2]>, stroke: Stroke) {
        self.0.push(Op::Line { points, stroke });
    }

    /// A number, or a time
    pub fn text(&mut self, text: String, at: [f32; 2], align: Align, color: impl Into<Color>) {
        self.write(
            Written::new(text, at, color)
                .align(align)
                .font(Font::NUMBERS),
        );
    }

    pub fn write(&mut self, written: Written) {
        self.0.push(Op::Text(written));
    }

    /// Draws within a room only
    pub fn clipped(&mut self, rect: Rect, draw: impl FnOnce(&mut Drawing)) {
        self.within(Op::Clip { rect, radius: 0.0 }, draw);
    }

    /// Draws after an order that has to be undone
    pub fn within(&mut self, op: Op, draw: impl FnOnce(&mut Drawing)) {
        self.0.push(op);
        draw(self);
        self.0.push(Op::Back);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_has_its_opacity_and_that_of_its_tint() {
        let line = Tint::Line.opacity(0.5);
        assert_eq!(line.rgba(false), Rgba([0x2b, 0x44, 0x70], 0.07));
        assert_eq!(line.rgba(true), Rgba([0x96, 0xb4, 0xeb], 0.08));
        let given = Tint::Of(LineColor::Given([1, 2, 3, 0]));
        assert_eq!(Color::from(given).rgba(true), Rgba([1, 2, 3], 1.0));
    }
}
