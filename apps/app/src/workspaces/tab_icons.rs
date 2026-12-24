//! The icons the user can give a tab: line icons on the same grid as the app's own, made by
//! `cargo xtask icons`

use std::sync::LazyLock;

use dronerefly_flight_views::internal::icons::{self, Icon};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};

use crate::workspaces::default_tabs::DefaultTab;
use crate::workspaces::Tab;

/// An icon to choose
pub struct LibraryIcon {
    /// What a tab keeps
    pub name: &'static str,
    /// Its lines on a 24-unit grid; a closed one ends where it starts
    lines: Vec<Vec<Pos2>>,
}

static ICONS: LazyLock<Vec<LibraryIcon>> = LazyLock::new(|| {
    include_str!("../../assets/icons/icons.txt")
        .lines()
        .filter_map(parse)
        .collect()
});

fn parse(line: &'static str) -> Option<LibraryIcon> {
    let mut parts = line.split('\t');
    let (name, lines) = (parts.next()?, parts.next()?);
    let lines = lines.split(';').map(|line| {
        let numbers: Vec<f32> = line.split(' ').filter_map(|n| n.parse().ok()).collect();
        let points = numbers.as_chunks::<2>().0.iter();
        points.map(|&[x, y]| Pos2::new(x, y)).collect()
    });
    Some(LibraryIcon {
        name,
        lines: lines.collect(),
    })
}

/// Every icon, in the order to show them
pub fn all() -> &'static [LibraryIcon] {
    &ICONS
}

/// The icon a tab names; none when it is no longer there
pub fn by_name(name: &str) -> Option<&'static LibraryIcon> {
    all().iter().find(|icon| icon.name == name)
}

impl LibraryIcon {
    /// Its name in words: "Battery full"
    pub fn title(&self) -> String {
        let name = self.name.replace('-', " ");
        let mut letters = name.chars();
        match letters.next() {
            Some(first) => first.to_uppercase().chain(letters).collect(),
            None => name,
        }
    }

    /// Paints it in the square `rect`, as [`dronerefly_flight_views::internal::icons::paint`]
    pub fn paint(&self, painter: &Painter, rect: Rect, color: Color32) {
        let color = dronerefly_flight_views::internal::theme::over(
            color,
            dronerefly_flight_views::internal::theme::bg(),
        );
        let scale = rect.width().min(rect.height()) / 24.0;
        let origin = rect.center() - Vec2::splat(12.0 * scale);
        let stroke = Stroke::new((1.75 * scale).max(1.0), color);
        for line in &self.lines {
            let points: Vec<Pos2> = (line.iter())
                .map(|point| origin + point.to_vec2() * scale)
                .collect();
            let (Some(first), Some(last)) = (line.first(), line.last()) else {
                continue;
            };
            painter.add(if line.len() <= 2 && first.distance(*last) < 0.1 {
                // A dot, as a line with no length and round ends
                Shape::circle_filled(points[0], 0.65 * stroke.width, color)
            } else if first == last {
                Shape::closed_line(points[1..].to_vec(), stroke)
            } else {
                Shape::line(points, stroke)
            });
        }
    }
}

/// Paints a tab's icon: the one chosen, else the app's for it
pub fn paint(tab: &Tab, painter: &Painter, rect: Rect, color: Color32) {
    match tab.icon.as_deref().and_then(by_name) {
        Some(icon) => icon.paint(painter, rect, color),
        None => icons::paint(painter, rect, default_icon(tab), color),
    }
}

/// The one of a tab whose icon isn't chosen
pub fn default_icon(tab: &Tab) -> Icon {
    tab.default_tab().map_or(Icon::Panels, DefaultTab::icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_read_and_fits_its_grid() {
        let file = include_str!("../../assets/icons/icons.txt");
        assert_eq!(all().len(), file.lines().count());
        for icon in all() {
            assert!(!icon.lines.is_empty(), "{}", icon.name);
            let mut points = icon.lines.iter().flatten();
            assert!(
                points.all(|p| (0.0..=24.0).contains(&p.x) && (0.0..=24.0).contains(&p.y)),
                "{}",
                icon.name
            );
        }
    }

    #[test]
    fn an_icon_is_named_in_words() {
        assert_eq!(by_name("battery-full").unwrap().title(), "Battery full");
        assert!(by_name("unknown").is_none());
    }
}
