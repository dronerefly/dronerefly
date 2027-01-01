//! The colors of the views, and those a host gives over them.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use dronerefly_flight_drawing::paint::{Color, Rgba, Tint};

/// Red, green, blue and the opacity
type Given = [u8; 4];

/// The colors a host gives for a theme, in place of the views' own
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Colors {
    pub accent: Option<Given>,
    pub background: Option<Given>,
    /// Under what floats over a view
    pub panel: Option<Given>,
    pub controls: Option<Given>,
    /// Of the text, the strongest first
    pub ink: Option<[Given; 4]>,
    pub line: Option<Given>,
    /// What a line is drawn with, without one of its own
    pub wash: Option<Given>,
    pub warning: Option<Given>,
    pub error: Option<Given>,
}

impl Colors {
    /// What a color is in a theme
    pub fn rgba(&self, color: Color, dark: bool) -> Rgba {
        let own = color.rgba(dark);
        let ink = |index: usize| self.ink.map(|ink| ink[index]);
        // As little of it as the views have of their own
        let faint = |given: Option<Given>, tint: Tint| {
            let Rgba(_, share) = tint.both()[usize::from(dark)];
            given.map(|[r, g, b, a]| [r, g, b, (f32::from(a) * share).round() as u8])
        };
        let given = match color.tint {
            Tint::Accent => self.accent,
            Tint::Content => self.background,
            Tint::Panel => self.panel,
            Tint::Pane => faint(self.panel, Tint::Pane),
            Tint::Control => self.controls,
            Tint::Ink => ink(0),
            Tint::Soft => ink(1),
            Tint::Faint => ink(2),
            Tint::Off => ink(3),
            Tint::Line => self.line.or(faint(self.wash, Tint::Line)),
            Tint::Warning => self.warning,
            Tint::Error => self.error,
            Tint::Success | Tint::Hue(_) | Tint::Pair(_) | Tint::Of(_) => None,
        };
        match given {
            Some([r, g, b, a]) => Rgba([r, g, b], f32::from(a) / 255.0 * color.opacity),
            None => own,
        }
    }

    /// The same, as a page writes it
    pub fn css(&self, color: Color, dark: bool) -> String {
        let Rgba([r, g, b], opacity) = self.rgba(color, dark);
        format!("rgba({r},{g},{b},{opacity})")
    }
}

/// A color as CSS writes it in hexadecimal: `#rgb`, `#rrggbb` or `#rrggbbaa`
pub fn color(text: &str) -> Result<[u8; 4], String> {
    let wrong = || format!("the color {text} isn't #rgb, #rrggbb or #rrggbbaa");
    let digits = text.strip_prefix('#').ok_or_else(wrong)?;
    let values: Vec<u8> = digits
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()
        .ok_or_else(wrong)?;
    let pair = |i: usize| values[i] * 16 + values[i + 1];
    match values.len() {
        3 => Ok([values[0] * 17, values[1] * 17, values[2] * 17, 255]),
        6 => Ok([pair(0), pair(2), pair(4), 255]),
        8 => Ok([pair(0), pair(2), pair(4), pair(6)]),
        _ => Err(wrong()),
    }
}

#[cfg(test)]
mod tests {
    use dronerefly_flight_drawing::paint::palette;

    use super::*;

    #[test]
    fn a_given_color_takes_the_place_of_the_view_s() {
        let colors = Colors {
            ink: Some([
                [1, 1, 1, 255],
                [2, 2, 2, 255],
                [3, 3, 3, 255],
                [4, 4, 4, 51],
            ]),
            wash: Some([9, 9, 9, 255]),
            ..Colors::default()
        };
        let of = |tint: Tint| colors.rgba(tint.into(), true);
        assert_eq!(of(Tint::Soft), Rgba([2, 2, 2], 1.0));
        assert_eq!(of(Tint::Accent), Color::from(Tint::Accent).rgba(true));
        assert_eq!(colors.css(Tint::Off.opacity(0.5), true), "rgba(4,4,4,0.1)");
        // A line has as little of it as of the views' own
        let Rgba(ink, share) = of(Tint::Line);
        assert!(ink == [9; 3] && (share - palette::LINE[1]).abs() < 0.01);
    }
}
