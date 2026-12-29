//! Everything the log tells about the flight: its main figures as tiles, then where it was, the
//! aircraft, its batteries and the app, in sections of rows of a name and a value, each under its
//! icon. A value the log leaves out has no row. The batteries' sections are whole in a panel of
//! their own, beside the battery's charts; among the others they are short, the charge and what
//! calls for attention.

use std::sync::Arc;

use dronerefly_flight_display::details::{details, Details, Topic};
use dronerefly_session::Channels;
use egui::{vec2, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::theme;
use crate::ui::icons::{self, Icon};
use crate::ui::widgets;
use crate::units::Units;

mod visuals;

pub use dronerefly_flight_display::details::Part;

const ROW_HEIGHT: f32 = 24.0;
/// The rows of a position, with a button to copy it: to search for it in a map app
const COPIED: [&str; 4] = ["Takeoff", "Home", "Home at the end", "Last position"];
const TILE_HEIGHT: f32 = 52.0;
/// The tiles three side by side as the panel's width holds them, then two, then one
const TILE_COLUMNS: usize = 3;
/// The narrowest a tile is before the grid takes a column less
const TILE_MIN_WIDTH: f32 = 140.0;
#[profiling::function]
pub fn ui(ui: &mut Ui, channels: Channels, units: Units, hide_serials: bool, part: Part) {
    let flight = channels.flight;
    // The same through the flight: worked out once, from its whole series, for its units
    // and the colors of the theme
    let id = egui::Id::unique((
        "details",
        part,
        std::ptr::from_ref(flight) as usize,
        flight.streams().len(),
        channels.ground.is_some(),
        std::mem::discriminant(&units),
        ui.visuals().dark_mode,
        hide_serials,
    ));
    let content = ui
        .data(|d| d.get_temp::<Arc<Details>>(id))
        .unwrap_or_else(|| {
            let content = Arc::new(details(channels, units, hide_serials, part));
            ui.data_mut(|d| d.insert_temp(id, content.clone()));
            content
        });
    let (tiles, sections) = (&content.tiles, &content.sections);
    if tiles.is_empty() && sections.is_empty() {
        let detail = "This log tells nothing about its battery";
        widgets::placeholder(ui, Icon::Battery, "Battery details", detail);
        return;
    }
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        // The bar floats over the margin, on the panel's edge
        .content_margin(egui::Margin::same(super::PANEL_MARGIN))
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            if !tiles.is_empty() {
                tile_grid(ui, tiles);
                ui.add_space(18.0);
            }
            for (index, section) in sections.iter().enumerate() {
                if index > 0 {
                    ui.add_space(18.0);
                }
                heading(ui, icon(section.topic), &section.title);
                ui.add_space(6.0);
                for visual in &section.visuals {
                    visuals::ui(ui, visual);
                    ui.add_space(8.0);
                }
                for (index, (name, value, shade)) in section.rows.iter().enumerate() {
                    let last = index + 1 == section.rows.len();
                    let color = shade.map_or(theme::ink(), theme::shade);
                    let rect = row(ui, name, value, color, !last);
                    if COPIED.contains(name) {
                        copy_button(ui, rect, name, value);
                    }
                }
            }
        });
}

/// The tiles in a grid of thin lines, in a rounded frame
fn tile_grid(ui: &mut Ui, tiles: &[(&'static str, String)]) {
    let width = ui.available_width();
    let columns = ((width / TILE_MIN_WIDTH) as usize).clamp(1, TILE_COLUMNS);
    let rows = tiles.len().div_ceil(columns);
    let (rect, _) = ui.allocate_exact_size(vec2(width, TILE_HEIGHT * rows as f32), Sense::hover());
    let painter = ui.painter();
    let stroke = Stroke::new(1.0, theme::line());
    painter.rect(
        rect.shrink(0.5),
        CornerRadius::same(6),
        crate::panels::bar_color(),
        stroke,
        StrokeKind::Inside,
    );
    let cell = vec2(width / columns as f32, TILE_HEIGHT);
    for row in 1..rows {
        let y = rect.top() + cell.y * row as f32;
        painter.hline(rect.x_range(), y, stroke);
    }
    for column in 1..columns {
        let x = rect.left() + cell.x * column as f32;
        painter.vline(x, rect.y_range(), stroke);
    }
    for (index, (name, value)) in tiles.iter().enumerate() {
        let at = Pos2::new(
            rect.left() + cell.x * (index % columns) as f32,
            rect.top() + cell.y * (index / columns) as f32,
        );
        let tile = Rect::from_min_size(at, cell);
        let label = painter.layout_job(widgets::caps(name, theme::mono(9.5), theme::ink_3()));
        painter.galley(
            Pos2::new(tile.center().x - label.size().x / 2.0, tile.top() + 10.0),
            label,
            theme::ink_3(),
        );
        painter.text(
            Pos2::new(tile.center().x, tile.bottom() - 10.0),
            Align2::CENTER_BOTTOM,
            value,
            theme::mono(15.0),
            theme::ink(),
        );
        let spoken = format!("{name}: {value}");
        let response = ui.interact(tile, ui.scope_id().with(("tile", index)), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &spoken));
    }
}

fn icon(topic: Topic) -> Icon {
    match topic {
        Topic::Flight => Icon::Info,
        Topic::Position => Icon::Navigation,
        Topic::Aircraft => Icon::Aircraft,
        Topic::Battery => Icon::Battery,
        Topic::Log => Icon::List,
    }
}

/// A section's icon and its name in capitals
fn heading(ui: &mut Ui, icon: Icon, title: &str) {
    const ICON: f32 = 14.0;
    let job = widgets::caps(title, theme::mono(11.0), theme::ink_3());
    let galley = ui.painter().layout_job(job);
    let size = vec2(ICON + 8.0 + galley.size().x, ICON.max(galley.size().y));
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, title));
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + ICON / 2.0, rect.center().y),
        Vec2::splat(ICON),
    );
    icons::paint(ui.painter(), icon_rect, icon, theme::ink_3());
    ui.painter().galley(
        Pos2::new(
            icon_rect.right() + 8.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        theme::ink_3(),
    );
}

/// A name on the left, its value on the right, a line below when `ruled`, between it and the
/// next row of its section; the value under the name, on the right, when the two don't fit side
/// by side. Where the value is.
fn row(ui: &mut Ui, name: &str, value: &str, color: Color32, ruled: bool) -> Rect {
    const GAP: f32 = 12.0;
    let width = ui.available_width();
    let name = ui
        .painter()
        .layout_no_wrap(name.to_owned(), theme::body(12.5), theme::ink_3());
    let line = ui
        .painter()
        .layout_no_wrap(value.to_owned(), theme::mono(12.0), color);
    let fits = name.size().x + GAP + line.size().x <= width;
    // A value wider than the panel goes on as many lines as it asks, each to the right
    let (line_height, wraps) = (line.size().y, line.size().x > width);
    let value = if wraps {
        let mut job =
            egui::text::LayoutJob::simple(value.to_owned(), theme::mono(12.0), color, width);
        job.halign = egui::Align::RIGHT;
        ui.painter().layout_job(job)
    } else {
        line
    };
    let more = (value.size().y - line_height).max(0.0);
    let height = if fits {
        ROW_HEIGHT
    } else {
        ROW_HEIGHT * 1.7 + more
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let spoken = format!("{}: {}", name.text(), value.text());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &spoken));
    let painter = ui.painter();
    let (name_y, value_y) = if fits {
        (rect.center().y, rect.center().y)
    } else {
        (
            rect.top() + ROW_HEIGHT * 0.5,
            rect.top() + ROW_HEIGHT * 1.25,
        )
    };
    let (name_size, value_size) = (name.size(), value.size());
    painter.galley(
        Pos2::new(rect.left(), name_y - name_size.y / 2.0),
        name,
        theme::ink_3(),
    );
    // A galley set to the right is placed by its right edge
    let value_x = if wraps {
        rect.right()
    } else {
        rect.right() - value_size.x
    };
    painter.galley(
        Pos2::new(value_x, value_y - line_height / 2.0),
        value,
        color,
    );
    if ruled {
        painter.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, theme::line()),
        );
    }
    Rect::from_min_size(
        Pos2::new(rect.right() - value_size.x, value_y - line_height / 2.0),
        value_size,
    )
}

/// Copies a row's value, by a button left of it; a tick in its place for a moment once done
fn copy_button(ui: &mut Ui, value_rect: Rect, name: &str, value: &str) {
    const SIDE: f32 = 20.0;
    const ICON: f32 = 13.0;
    /// Seconds the tick stays
    const DONE: f64 = 1.5;
    let center = Pos2::new(value_rect.left() - 4.0 - SIDE / 2.0, value_rect.center().y);
    let rect = Rect::from_center_size(center, Vec2::splat(SIDE));
    let id = ui.scope_id().with(("copy", name));
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let label = format!("Copy {}", name.to_lowercase());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let now = ui.input(|i| i.time);
    if response.clicked() {
        ui.copy_text(value.to_owned());
        ui.data_mut(|d| d.insert_temp(id, now));
    }
    let left = ui
        .data(|d| d.get_temp::<f64>(id))
        .map_or(0.0, |copied| copied + DONE - now);
    let done = left > 0.0;
    if done {
        ui.request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    if response.hovered() || response.has_focus() {
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        ui.painter().rect_filled(rect, radius, theme::wash_hover());
    }
    let (icon, color) = match (done, response.hovered()) {
        (true, _) => (Icon::Check, theme::success()),
        (false, true) => (Icon::Copy, theme::ink()),
        (false, false) => (Icon::Copy, theme::ink_2()),
    };
    let icon_rect = Rect::from_center_size(center, Vec2::splat(ICON));
    icons::paint(ui.painter(), icon_rect, icon, color);
    response.on_hover_text(if done { "Copied" } else { &label });
}
