//! The catalog of the panels a tab can have: as the menu of a `+`, and over an empty tab

use dronerefly_flight_views::panels::{charts, Pane, NO_DATA};
use dronerefly_flight_views::theme;
use dronerefly_flight_views::ui::widgets;
use dronerefly_model::{Angle, FlightLog};
use egui::{Stroke, Ui};

/// The panels the user can add, by subject
pub const CATALOG: [(&str, &[Pane]); 6] = [
    (
        "Views",
        &[
            Pane::Map,
            Pane::Attitude,
            Pane::Sticks,
            Pane::Proximity,
            Pane::Events,
            Pane::Snapshots,
            Pane::Details,
            Pane::Frames,
        ],
    ),
    (
        "Flight",
        &[
            Pane::Chart(charts::Chart::Height),
            Pane::Chart(charts::Chart::Speed),
            Pane::Chart(charts::Chart::DistanceToHome),
            Pane::Chart(charts::Chart::PositionError),
            Pane::Chart(charts::Chart::Attitude),
            Pane::Chart(charts::Chart::Gimbal),
            Pane::Chart(charts::Chart::States),
        ],
    ),
    (
        "Battery",
        &[
            Pane::Chart(charts::Chart::Battery),
            Pane::Chart(charts::Chart::FlightTime),
            Pane::Chart(charts::Chart::Voltage),
            Pane::Chart(charts::Chart::Current),
            Pane::Chart(charts::Chart::Temperature),
            Pane::Chart(charts::Chart::Cells(1)),
            Pane::Chart(charts::Chart::CellImbalance),
            Pane::BatteryDetails,
        ],
    ),
    (
        "Controls",
        &[
            Pane::Chart(charts::Chart::AttitudeTracking(Angle::Roll)),
            Pane::Chart(charts::Chart::AttitudeTracking(Angle::Pitch)),
            Pane::Chart(charts::Chart::AttitudeTracking(Angle::Yaw)),
            Pane::Chart(charts::Chart::Sticks),
            Pane::Chart(charts::Chart::YawResponse),
        ],
    ),
    (
        "Sensors",
        &[
            Pane::Chart(charts::Chart::Signal),
            Pane::Chart(charts::Chart::Gps),
            Pane::Chart(charts::Chart::GpsAccuracy),
            Pane::Chart(charts::Chart::GpsJamming),
            Pane::Chart(charts::Chart::Rtk),
            Pane::Chart(charts::Chart::Obstacles),
            Pane::Chart(charts::Chart::VibrationLevel),
            Pane::Chart(charts::Chart::Vibration),
            Pane::Chart(charts::Chart::EkfTests),
            Pane::Chart(charts::Chart::Compass),
        ],
    ),
    (
        "PID tuning",
        &[
            Pane::Chart(charts::Chart::Tracking(Angle::Roll)),
            Pane::Chart(charts::Chart::Tracking(Angle::Pitch)),
            Pane::Chart(charts::Chart::Tracking(Angle::Yaw)),
            Pane::Chart(charts::Chart::Pid(Angle::Roll)),
            Pane::Chart(charts::Chart::Pid(Angle::Pitch)),
            Pane::Chart(charts::Chart::Pid(Angle::Yaw)),
            Pane::Chart(charts::Chart::Filtering(Angle::Roll)),
            Pane::Chart(charts::Chart::Filtering(Angle::Pitch)),
            Pane::Chart(charts::Chart::Filtering(Angle::Yaw)),
            Pane::Chart(charts::Chart::DTerm),
            Pane::Chart(charts::Chart::Motors),
            Pane::Chart(charts::Chart::MotorSpeed),
            Pane::Chart(charts::Chart::Throttle),
            Pane::Chart(charts::Chart::HeightTracking),
            Pane::Chart(charts::Chart::ClimbTracking),
            Pane::Analyser,
            Pane::StepResponse,
        ],
    ),
];

/// The width of the catalog as a menu
pub const MENU_WIDTH: f32 = 220.0;

/// The catalog as a menu, the panels already there checked, those without data in the flight
/// disabled. Returns the one chosen.
pub fn menu(ui: &mut Ui, present: &[Pane], flight: Option<&FlightLog>) -> Option<Pane> {
    let mut chosen = None;
    ui.set_width(MENU_WIDTH);
    ui.spacing_mut().item_spacing = egui::Vec2::new(0.0, 2.0);
    for (index, (group, panes)) in CATALOG.iter().enumerate() {
        if index > 0 {
            ui.add_space(4.0);
        }
        widgets::menu_heading(ui, group);
        for &pane in *panes {
            let checked = present.contains(&pane);
            let enabled = pane.has_data(flight);
            let row = ui.add_enabled_ui(enabled, |ui| {
                widgets::menu_row(ui, Some(pane.icon()), pane.title(), None, checked)
            });
            let row = row.inner.on_disabled_hover_text(NO_DATA);
            if row.clicked() {
                chosen = Some(pane);
            }
        }
    }
    if chosen.is_some() {
        ui.close();
    }
    chosen
}

/// The most columns of the catalog in an empty tab, and their width and gap
const CATALOG_COLUMNS: usize = 4;
const CATALOG_COLUMN: f32 = 200.0;
const CATALOG_GAP: f32 = 24.0;
const CATALOG_ROW_GAP: f32 = 2.0;

/// The panels of a group of the catalog, under its name
type Group = (&'static str, Vec<Pane>);

/// The catalog in an empty tab: the panels the flight has data for in columns, by subject, the
/// others folded under them. Returns the panel chosen.
pub fn empty_tab(ui: &mut Ui, flight: Option<&FlightLog>) -> Option<Pane> {
    const INSET: f32 = 6.0;
    const MARGIN: f32 = 18.0;
    const TITLE: f32 = 36.0;
    const FOLD: f32 = 24.0;
    // Within the frame's round corners, that the fades of the scroll would cover
    let inside = ui.available_rect_before_wrap().shrink(INSET);
    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(inside));
    let room = inside.size();
    let columns = ((room.x - 2.0 * MARGIN + CATALOG_GAP) / (CATALOG_COLUMN + CATALOG_GAP)) as usize;
    let columns = columns.clamp(1, CATALOG_COLUMNS);
    let with = groups(|pane| pane.has_data(flight));
    let without = groups(|pane| !pane.has_data(flight));
    let (placed, height) = in_columns(&with, columns);
    let width = columns as f32 * (CATALOG_COLUMN + CATALOG_GAP) - CATALOG_GAP;
    let unfolded_id = ui.scope_id().with("without_data");
    let mut unfolded = ui.data(|d| d.get_temp(unfolded_id)).unwrap_or(false);
    // Centered as folded, so that nothing moves when it unfolds
    let folded = TITLE + height + FOLD + widgets::COMPACT_HEIGHT;
    let top = ((room.y - folded) / 2.0).max(MARGIN);

    let content = |ui: &mut Ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let area = ui.max_rect();
        let left = area.center().x - width / 2.0;
        let mut y = area.top() + top;
        // On the headings' left edge
        ui.painter().text(
            egui::pos2(left + 8.0, y),
            egui::Align2::LEFT_TOP,
            "Add a panel",
            theme::semibold(16.0),
            theme::ink(),
        );
        y += TITLE;
        let mut chosen = catalog_columns(ui, egui::pos2(left, y), &with, &placed, true);
        y += height;
        let count: usize = without.iter().map(|(_, panes)| panes.len()).sum();
        if count > 0 {
            y += FOLD;
            let row = egui::Rect::from_min_size(
                egui::pos2(left, y),
                egui::vec2(width, widgets::COMPACT_HEIGHT),
            );
            if without_data_row(ui, row, count, unfolded).clicked() {
                unfolded = !unfolded;
                ui.data_mut(|d| d.insert_temp(unfolded_id, unfolded));
            }
            y = row.bottom();
            if unfolded {
                y += 8.0;
                let (placed, height) = in_columns(&without, columns);
                let at = egui::pos2(left, y);
                chosen = chosen.or(catalog_columns(ui, at, &without, &placed, false));
                y += height;
            }
        }
        // What was placed by hand, for the scroll to know how tall it is
        let all = egui::Rect::from_min_max(area.min, egui::pos2(area.right(), y + MARGIN));
        ui.allocate_rect(all, egui::Sense::hover());
        chosen
    };
    widgets::scrolled(ui, room.y, 0, theme::bg(), content).0
}

/// The groups of the catalog with the panels to `keep`, without those left empty
fn groups(keep: impl Fn(Pane) -> bool) -> Vec<Group> {
    (CATALOG.iter())
        .map(|(name, panes)| (*name, panes.iter().copied().filter(|&p| keep(p)).collect()))
        .filter(|(_, panes): &Group| !panes.is_empty())
        .collect()
}

/// Each group's column and distance from the top, in the shortest column so far, and the height
/// of the tallest
fn in_columns(groups: &[Group], columns: usize) -> (Vec<(usize, f32)>, f32) {
    const BETWEEN: f32 = 16.0;
    let mut bottoms = vec![0.0_f32; columns];
    let mut placed = Vec::new();
    for (_, panes) in groups {
        let shortest = (0..columns)
            .min_by(|&a, &b| bottoms[a].total_cmp(&bottoms[b]))
            .unwrap_or(0);
        let bottom = &mut bottoms[shortest];
        let top = if *bottom > 0.0 {
            *bottom + BETWEEN
        } else {
            0.0
        };
        placed.push((shortest, top));
        let rows = panes.len() as f32 * (widgets::COMPACT_HEIGHT + CATALOG_ROW_GAP);
        *bottom = top + widgets::MENU_HEADING_HEIGHT + rows;
    }
    (placed, bottoms.into_iter().fold(0.0, f32::max))
}

/// The groups where [`in_columns`] placed them, from `origin`. Returns the panel chosen.
fn catalog_columns(
    ui: &mut Ui,
    origin: egui::Pos2,
    groups: &[Group],
    placed: &[(usize, f32)],
    enabled: bool,
) -> Option<Pane> {
    let mut chosen = None;
    for ((name, panes), &(column, top)) in groups.iter().zip(placed) {
        let x = column as f32 * (CATALOG_COLUMN + CATALOG_GAP);
        let rect = egui::Rect::from_min_size(
            origin + egui::vec2(x, top),
            egui::vec2(CATALOG_COLUMN, f32::INFINITY),
        );
        let builder = egui::UiBuilder::new()
            .id_salt((*name, enabled))
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min));
        let ui = &mut ui.new_child(builder);
        widgets::menu_heading(ui, name);
        ui.spacing_mut().item_spacing.y = CATALOG_ROW_GAP;
        for &pane in panes {
            let row = ui.add_enabled_ui(enabled, |ui| {
                widgets::menu_row(ui, Some(pane.icon()), pane.title(), None, false)
            });
            let row = row.inner.on_disabled_hover_text(NO_DATA);
            if row
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                chosen = Some(pane);
            }
        }
    }
    chosen
}

/// The row that folds and unfolds the panels without data, a chevron before its text
fn without_data_row(ui: &Ui, rect: egui::Rect, count: usize, unfolded: bool) -> egui::Response {
    let text = if count == 1 {
        "1 panel without data in this flight".to_owned()
    } else {
        format!("{count} panels without data in this flight")
    };
    let response = ui
        .interact(rect, ui.scope_id().with("fold"), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, unfolded, &text));
    let ink = if response.hovered() {
        theme::ink()
    } else {
        theme::ink_3()
    };
    let painter = ui.painter();
    let center = egui::pos2(rect.left() + 15.0, rect.center().y);
    if unfolded {
        widgets::chevron(painter, center, ink);
    } else {
        let points = [(-2.0, -3.5), (2.0, 0.0), (-2.0, 3.5)];
        let points = points.map(|(x, y)| center + egui::vec2(x, y));
        painter.line(points.to_vec(), Stroke::new(1.5, ink));
    }
    painter.text(
        egui::pos2(rect.left() + 30.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        theme::body(13.0),
        ink,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::default_tabs::DefaultTab;
    use crate::workspaces::panel_tree;

    #[test]
    fn the_catalogs_groups_fill_the_shortest_column() {
        let groups = groups(|_| true);
        assert_eq!(groups.len(), CATALOG.len());
        let (alone, tall) = in_columns(&groups, 1);
        assert!(alone.windows(2).all(|pair| pair[0].1 < pair[1].1));
        let (placed, height) = in_columns(&groups, 4);
        let columns: Vec<usize> = placed.iter().map(|p| p.0).collect();
        assert_eq!(columns[..4], [0, 1, 2, 3]);
        // Under the controls, the shortest
        assert_eq!(columns[4], 3);
        assert!(height < tall);
    }

    #[test]
    fn every_panel_of_the_catalog_is_in_a_tab() {
        let placed: Vec<Pane> = (DefaultTab::ALL.iter())
            .flat_map(|tab| panel_tree::panes(&tab.tree(egui::Id::unique("tab"))))
            .collect();
        for (_, group) in CATALOG {
            for pane in group {
                assert!(placed.contains(pane), "{} is in no tab", pane.title());
            }
        }
    }
}
