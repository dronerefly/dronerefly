//! Everything the log tells about the flight: its main figures as tiles, then where it was, the
//! aircraft, its batteries and the app, in sections of rows of a name and a value, each under its
//! icon. A value the log leaves out has no row. The batteries' sections are whole in a panel of
//! their own, beside the battery's charts; among the others they are short, the charge and what
//! calls for attention.

use std::sync::Arc;

use dronerefly_model::cells::cell_health;
use dronerefly_model::performance::{efficiency, yaw_response, Turns};
use dronerefly_model::{
    alerts, analysis, BatteryChannel, BatteryId, BatteryInfo, Channel, Device, Flight, Quantity,
    Values,
};
use dronerefly_session::Channels;
use egui::{vec2, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::theme;
use crate::ui::icons::{self, Icon};
use crate::ui::widgets;
use crate::units::Units;
use dronerefly_flight_display::format::clock;

mod visuals;

use visuals::{Charge, Visual};

const ROW_HEIGHT: f32 = 24.0;
/// The rows of a position, with a button to copy it: to search for it in a map app
const COPIED: [&str; 4] = ["Takeoff", "Home", "Home at the end", "Last position"];
const TILE_HEIGHT: f32 = 52.0;
/// The tiles three side by side as the panel's width holds them, then two, then one
const TILE_COLUMNS: usize = 3;
/// The narrowest a tile is before the grid takes a column less
const TILE_MIN_WIDTH: f32 = 140.0;
/// What a panel shows of the details
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// The tiles and every section, those of the batteries short
    All,
    /// The sections of the batteries only, whole
    Batteries,
}

/// What the panel shows of a flight
struct Content {
    tiles: Vec<(&'static str, String)>,
    sections: Vec<Section>,
}

/// A group of rows under a heading
struct Section {
    icon: Icon,
    title: String,
    /// Drawings above the rows
    visuals: Vec<Visual>,
    /// A name, a value, and the value's color when not the ink's
    rows: Vec<(&'static str, String, Option<Color32>)>,
}

/// A serial number as shown: when hidden, its first four and last two characters only, enough
/// to tell two apart without giving it away
fn shown_serial(serial: Option<&str>, hidden: bool) -> Option<String> {
    let serial = serial?;
    if !hidden {
        return Some(serial.to_owned());
    }
    let chars: Vec<char> = serial.chars().collect();
    let kept = if chars.len() > 8 { (4, 2) } else { (0, 0) };
    let hidden = chars.len() - kept.0 - kept.1;
    Some(
        chars[..kept.0]
            .iter()
            .chain(std::iter::repeat_n(&'•', hidden))
            .chain(&chars[chars.len() - kept.1..])
            .collect(),
    )
}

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
        .data(|d| d.get_temp::<Arc<Content>>(id))
        .unwrap_or_else(|| {
            let content = Arc::new(Content {
                tiles: match part {
                    Part::All => tiles(channels, units),
                    Part::Batteries => Vec::new(),
                },
                sections: sections(flight, units, hide_serials)
                    .into_iter()
                    .filter(|s| part == Part::All || s.icon == Icon::Battery)
                    .map(|s| match part {
                        Part::All if s.icon == Icon::Battery => short(s),
                        _ => s,
                    })
                    .filter(|s| !s.rows.is_empty() || !s.visuals.is_empty())
                    .collect(),
            });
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
                heading(ui, section.icon, &section.title);
                ui.add_space(6.0);
                for visual in &section.visuals {
                    visual.ui(ui);
                    ui.add_space(8.0);
                }
                for (index, (name, value, color)) in section.rows.iter().enumerate() {
                    let last = index + 1 == section.rows.len();
                    let rect = row(ui, name, value, color.unwrap_or(theme::ink()), !last);
                    if COPIED.contains(name) {
                        copy_button(ui, rect, name, value);
                    }
                }
            }
        });
}

/// The main figures of the flight, a name above a value
fn tiles(channels: Channels, units: Units) -> Vec<(&'static str, String)> {
    let summary = &channels.flight.summary;
    let measure = |quantity: Quantity, precision: usize| {
        move |v: f64| {
            format!(
                "{} {}",
                widgets::number(units.convert(quantity, v), precision),
                units.unit(quantity)
            )
        }
    };
    let distance = |m: f64| {
        let (value, unit) = units.distance(m);
        format!("{} {unit}", widgets::number(value, 2))
    };
    let max_altitude = channels
        .values(Channel::AltitudeMsl)
        .and_then(|s| fold(s, f64::max));
    [
        ("Duration", Some(clock(summary.duration))),
        ("Distance flown", summary.distance_traveled.map(distance)),
        (
            "Max speed",
            summary
                .max_horizontal_speed
                .map(measure(Quantity::Speed, 1)),
        ),
        (
            "Max height",
            summary.max_height.map(measure(Quantity::Length, 0)),
        ),
        (
            "Max altitude",
            max_altitude.map(measure(Quantity::Length, 0)),
        ),
        (
            "Max from home",
            summary
                .max_distance_to_home
                .map(measure(Quantity::Length, 0)),
        ),
        // In its place, as the log doesn't tell its home point
        (
            "Max from takeoff",
            summary
                .max_distance_to_takeoff
                .map(measure(Quantity::Length, 0)),
        ),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name, value?)))
    .collect()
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

fn sections(flight: &Flight, units: Units, hide_serials: bool) -> Vec<Section> {
    let serial = |serial: &Option<String>| shown_serial(serial.as_deref(), hide_serials);
    let summary = &flight.summary;
    let meta = &flight.meta;
    let length = |m: f64| {
        format!(
            "{} {}",
            widgets::number(units.convert(Quantity::Length, m), 0),
            units.unit(Quantity::Length)
        )
    };
    let speed = |v: f64| {
        format!(
            "{} {}",
            widgets::number(units.convert(Quantity::Speed, v), 1),
            units.unit(Quantity::Speed)
        )
    };
    let position = |[lat, lon]: [f64; 2]| format!("{lat:.5}, {lon:.5}");
    let count = |n: u32| n.to_string();
    // A setting or a count over the flight: one value, or from the lowest to the highest
    let span = |[low, high]: [f64; 2], show: &dyn Fn(f64) -> String| {
        if (high - low).abs() < 0.5 {
            show(low)
        } else {
            format!("{} to {}", show(low), show(high))
        }
    };

    // The delay of the heading after the yaw stick, to each side it turned
    let yaw = yaw_response(flight).map(|yaw| {
        let side = |turns: &Turns, name: &str| turns.mean.map(|mean| format!("{mean:.2} s {name}"));
        [side(&yaw.left, "left"), side(&yaw.right, "right")]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ")
    });

    // The figures of the tiles are not repeated here
    let flight_rows = [
        (
            "Start",
            summary.start.map(|t| {
                format!(
                    "{} {}",
                    meta.local_time(t).strftime("%Y-%m-%d %H:%M:%S"),
                    meta.zone()
                )
            }),
        ),
        ("Air time", summary.air_time.map(clock)),
        ("Takeoffs", summary.takeoffs.map(count)),
        ("Yaw response", yaw),
        ("Location", meta.address.clone()),
        ("Max ascent speed", summary.max_ascent_speed.map(speed)),
        ("Max descent speed", summary.max_descent_speed.map(speed)),
        (
            "Photos",
            (summary.photos > 0).then(|| count(summary.photos)),
        ),
        (
            "Videos",
            (summary.videos > 0).then(|| count(summary.videos)),
        ),
        ("Warnings", Some(count(summary.warnings))),
    ];
    let position_rows = [
        ("Takeoff", summary.takeoff_position.map(position)),
        ("Home", summary.home_position.map(position)),
        ("Home at the end", summary.last_home_position.map(position)),
        ("Last position", last_position(flight).map(position)),
        (
            "Return home height",
            summary.return_home_height.map(|h| span(h, &length)),
        ),
        (
            "Height limit",
            summary.height_limit.map(|h| span(h, &length)),
        ),
        (
            "Satellites",
            summary.satellites.map(|n| span(n, &|n| format!("{n:.0}"))),
        ),
        ("Max from pilot", summary.max_distance_to_pilot.map(length)),
        (
            "Signal lost action",
            last_state(flight, Channel::SignalLostAction),
        ),
    ];
    // Two cameras or gimbals, side by side
    let all = |values: Vec<String>| (!values.is_empty()).then(|| values.join(", "));
    let versions =
        |devices: &[Device]| all(devices.iter().filter_map(|d| d.firmware.clone()).collect());
    let serials =
        |devices: &[Device]| all(devices.iter().filter_map(|d| serial(&d.serial)).collect());
    let remote = meta.remote.as_ref();
    let aircraft_rows = [
        ("Name", meta.aircraft.name.clone()),
        ("Model", meta.aircraft.model.clone()),
        ("Shape", meta.aircraft.airframe.map(|a| a.name().to_owned())),
        ("Serial", serial(&meta.aircraft.serial)),
        ("Firmware", meta.aircraft.firmware.clone()),
        ("Camera serial", serials(&meta.cameras)),
        ("Camera firmware", versions(&meta.cameras)),
        ("Gimbal firmware", versions(&meta.gimbals)),
        ("Remote serial", remote.and_then(|r| serial(&r.serial))),
        ("Remote firmware", remote.and_then(|r| r.firmware.clone())),
    ];
    let mut flight_section = section(Icon::Info, "Flight", flight_rows);
    flight_section
        .visuals
        .extend(visuals::modes(flight).map(Visual::Modes));
    let mut sections = vec![
        flight_section,
        section(Icon::Navigation, "Position", position_rows),
        section(Icon::Aircraft, "Aircraft", aircraft_rows),
    ];

    // One section per battery, the first with the totals of the flight where its pack has none
    let several = meta.batteries.len() > 1;
    for (index, battery) in meta.batteries.iter().enumerate() {
        let title = match (several, battery.id) {
            (true, BatteryId::Pack(pack)) => format!("Battery {pack}"),
            _ => "Battery".to_owned(),
        };
        sections.push(battery_section(
            flight,
            &title,
            Some(battery),
            index == 0,
            units,
            hide_serials,
        ));
    }
    if meta.batteries.is_empty() {
        sections.push(battery_section(
            flight,
            "Battery",
            None,
            true,
            units,
            hide_serials,
        ));
    }

    let app = meta.app.as_ref();
    sections.push(section(
        Icon::List,
        "Log",
        [
            (
                "App",
                app.and_then(|a| a.name.clone().or(a.platform.clone())),
            ),
            ("App version", app.and_then(|a| a.version.clone())),
            ("Format", Some(meta.source.format_label().to_owned())),
            ("Format version", meta.source.format_version.clone()),
        ],
    ));
    sections
}

/// A battery's charge as a bar, then what it went through during the flight and what it is
fn battery_section(
    flight: &Flight,
    title: &str,
    battery: Option<&BatteryInfo>,
    first: bool,
    units: Units,
    hide_serials: bool,
) -> Section {
    let id = battery.map_or(BatteryId::Total, |b| b.id);
    // A channel of the battery, or the total's for the first when the pack has none
    let series = |channel: BatteryChannel| {
        let own = flight.values(Channel::Battery(id, channel));
        own.or_else(|| {
            first
                .then(|| flight.values(Channel::Battery(BatteryId::Total, channel)))
                .flatten()
        })
    };
    let ends = |channel| series(channel).and_then(ends);
    let figures = analysis::battery(flight, battery, first);

    let charge = figures.charge.map(|[start, end]| {
        let warning = |channel, default| {
            ends(channel)
                .map(|[_, last]| last)
                .filter(|w| *w > 0.0)
                .unwrap_or(default)
        };
        // The warnings the pilot set, or those the map and the table color by
        let alerts::Zones {
            caution: low,
            danger: critical,
            ..
        } = alerts::CHARGE;
        let color = if end <= warning(BatteryChannel::CriticalThreshold, critical) {
            theme::error()
        } else if end <= warning(BatteryChannel::LowThreshold, low) {
            theme::warning()
        } else {
            theme::success()
        };
        Charge { start, end, color }
    });
    let consumed = figures.consumed;
    let lowest_cell = figures.lowest_cell;
    let temperature = |c: f64| {
        format!(
            "{}{}",
            widgets::number(units.convert(Quantity::Temperature, c), 0),
            units.unit(Quantity::Temperature)
        )
    };
    let between = |[low, high]: [f64; 2], show: &dyn Fn(f64) -> String| {
        format!("{} – {}", show(low), show(high))
    };
    let volts = |v: f64| format!("{v:.2} V");
    let deviation = figures.cell_imbalance;
    // How the cells held in the air: the pack's own, or the whole battery's for the first
    let cells = cell_health(flight, id).or_else(|| {
        first
            .then(|| cell_health(flight, BatteryId::Total))
            .flatten()
    });
    let balance = cells.as_ref().filter(|c| c.time > 0.0).map(|c| {
        let unbalanced = c.unbalanced[0];
        if unbalanced < 0.5 {
            "Balanced".to_owned()
        } else {
            let caution = alerts::CELL_IMBALANCE.caution;
            format!("{} past {caution:.2} V", duration(unbalanced))
        }
    });
    let low_cells = cells.as_ref().and_then(|c| {
        let [low, very_low] = c.low;
        let zones = alerts::CELL_VOLTAGE;
        if very_low >= 0.5 {
            Some(format!(
                "{} under {:.1} V",
                duration(very_low),
                zones.danger
            ))
        } else {
            (low >= 0.5).then(|| format!("{} under {:.1} V", duration(low), zones.caution))
        }
    });

    // How long and how far a full charge would carry the aircraft at the flight's pace: with
    // the totals of the flight, in the first battery's section
    let full_charge = first.then(|| efficiency(flight)).flatten().map(|e| {
        let time = format!("{:.0} min", e.full_charge_time / 60.0);
        match e.full_charge_distance {
            Some(m) => {
                let (value, unit) = units.distance(m);
                format!("{time}, {} {unit}", widgets::number(value, 1))
            }
            None => time,
        }
    });

    let mut section = section(
        Icon::Battery,
        title,
        [
            ("Consumed", consumed.map(|mah| format!("{mah:.0} mAh"))),
            ("Per full charge", full_charge),
            (
                "Voltage",
                figures
                    .voltage
                    .map(|[low, high]| format!("{low:.2} – {high:.2} V")),
            ),
            ("Lowest cell", lowest_cell.map(volts)),
            ("Cell imbalance", deviation.map(|v| format!("{v:.3} V"))),
            ("Cell balance", balance),
            (
                "Weak cell",
                cells
                    .as_ref()
                    .and_then(|c| c.weak_cell())
                    .map(|cell| format!("Cell {cell}")),
            ),
            ("Low cells", low_cells),
            (
                "Temperature",
                figures.temperature.map(|t| between(t, &temperature)),
            ),
            (
                "Peak draw",
                figures.peak_current.map(|a| format!("{a:.1} A")),
            ),
            (
                "Health",
                battery.and_then(|b| b.health).map(|n| format!("{n}%")),
            ),
            (
                "Charge cycles",
                battery.and_then(|b| b.cycle_count).map(|n| n.to_string()),
            ),
            (
                "Full capacity",
                battery
                    .and_then(|b| b.full_capacity)
                    .map(|c| format!("{c} mAh")),
            ),
            (
                "Cells",
                battery.and_then(|b| b.cell_count).map(|n| n.to_string()),
            ),
            (
                "Serial",
                battery.and_then(|b| shown_serial(b.serial.as_deref(), hide_serials)),
            ),
            ("Firmware", battery.and_then(|b| b.firmware.clone())),
        ],
    );
    // The charge first, in the color of what is left
    if let Some(charge) = charge {
        let value = format!("{:.0}% → {:.0}%", charge.start, charge.end);
        section
            .rows
            .insert(0, ("Charge", value, Some(charge.color)));
    }
    // The deviation in the color of its zone on the chart, amber or red; the verdicts on the
    // cells in the color of theirs
    let mut color_rows = |names: &[&str], alert: Option<alerts::Alert>| {
        if let Some(color) = alert.map(theme::alert) {
            for row in section.rows.iter_mut().filter(|row| names.contains(&row.0)) {
                row.2 = Some(color);
            }
        }
    };
    color_rows(
        &["Cell imbalance"],
        deviation.and_then(|v| alerts::CELL_IMBALANCE.of(v)),
    );
    color_rows(
        &["Cell balance", "Weak cell"],
        cells.as_ref().and_then(|c| c.balance_alert()),
    );
    color_rows(
        &["Low cells"],
        cells.as_ref().and_then(|c| c.voltage_alert()),
    );
    section.visuals.extend(charge.map(Visual::Charge));
    section
}

/// A battery's section among the others: its charge, as a bar and a row, and the rows in the
/// color of an alert, which call for attention. A sound battery is its charge alone; the rest is
/// in the batteries' own panel.
fn short(mut section: Section) -> Section {
    section.rows.retain(|(_, _, color)| color.is_some());
    section
}

/// A time over a flight, in seconds then minutes: `45 s`, `2 min 5 s`
fn duration(seconds: f64) -> String {
    let total = seconds.round() as u64;
    match (total / 60, total % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s} s"),
    }
}

/// The value a state channel ends the log with, none when it isn't known
fn last_state(flight: &Flight, channel: Channel) -> Option<String> {
    let value = flight.states(channel)?.at(flight.end())?;
    (value.label != "Unknown").then(|| value.label.clone())
}

/// The latitude and the longitude the log ends with: where to search for an aircraft that didn't
/// come back
fn last_position(flight: &Flight) -> Option<[f64; 2]> {
    let latitude = flight.values(Channel::Latitude)?;
    let longitude = flight.values_on(Channel::Longitude, Channel::Latitude)?;
    (0..latitude.len())
        .rev()
        .map(|i| [latitude.get(i), longitude.get(i)])
        .find(|position| position.iter().all(|v| !v.is_nan()))
}

/// The first and the last values that aren't missing
fn ends(series: &Values) -> Option<[f64; 2]> {
    let mut values = series.iter().filter(|v| !v.is_nan());
    let first = values.next()?;
    Some([first, values.last().unwrap_or(first)])
}

/// Folds the values that aren't missing
fn fold(series: &Values, f: fn(f64, f64) -> f64) -> Option<f64> {
    series.iter().filter(|v| !v.is_nan()).reduce(f)
}

/// A section of the rows that have a value
fn section<const N: usize>(
    icon: Icon,
    title: &str,
    rows: [(&'static str, Option<String>); N],
) -> Section {
    Section {
        icon,
        title: title.to_owned(),
        visuals: Vec::new(),
        rows: rows
            .into_iter()
            // Nothing but separators, as a location without its parts, is no value
            .filter_map(|(name, value)| {
                let value = value.filter(|v| v.chars().any(char::is_alphanumeric))?;
                Some((name, value, None))
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_serial_keeps_only_its_ends() {
        assert_eq!(
            shown_serial(Some("08QUE5D00A1B7B"), true).as_deref(),
            Some("08QU••••••••7B")
        );
        // Too short to keep any of it
        assert_eq!(
            shown_serial(Some("ABC123"), true).as_deref(),
            Some("••••••")
        );
        assert_eq!(
            shown_serial(Some("08QUE5D00A1B7B"), false).as_deref(),
            Some("08QUE5D00A1B7B")
        );
        assert_eq!(shown_serial(None, true), None);
    }

    #[test]
    fn the_last_position_is_the_last_one_known() {
        use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

        let flight = |latitude, longitude| {
            Flight::new(FlightData::from_frames(
                LogMeta::default(),
                FrameData {
                    t: vec![0.0, 1.0, 2.0],
                    series: [
                        (Channel::Latitude, Values::F64(latitude)),
                        (Channel::Longitude, Values::F64(longitude)),
                    ]
                    .into(),
                    ..FrameData::default()
                },
            ))
        };
        let (none, lost) = (f64::NAN, vec![f64::NAN; 3]);
        let found = flight(vec![45.0, 45.1, none], vec![5.0, 5.1, none]);
        assert_eq!(last_position(&found), Some([45.1, 5.1]));
        let row = sections(&found, Units::default(), false)
            .into_iter()
            .flat_map(|section| section.rows)
            .find(|row| row.0 == "Last position");
        assert_eq!(row.expect("a last position row").1, "45.10000, 5.10000");
        assert_eq!(last_position(&flight(lost.clone(), lost)), None);
    }

    #[test]
    fn a_cell_deviation_in_the_charts_zones_takes_their_color() {
        use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

        let color = |most: f32| {
            let channel = Channel::Battery(BatteryId::Total, BatteryChannel::CellImbalance);
            let flight = Flight::new(FlightData::from_frames(
                LogMeta::default(),
                FrameData {
                    t: vec![0.0, 1.0],
                    series: [(channel, Values::F32(vec![0.02, most]))].into(),
                    ..FrameData::default()
                },
            ));
            let section = battery_section(&flight, "Battery", None, true, Units::default(), false);
            let row = section.rows.iter().find(|row| row.0 == "Cell imbalance");
            row.expect("a cell imbalance row").2
        };
        assert_eq!(color(0.05), None);
        assert_eq!(color(0.12), Some(theme::warning()));
        assert_eq!(color(0.16), Some(theme::error()));
    }

    #[test]
    fn a_battery_among_the_others_is_its_charge_and_what_calls_for_attention() {
        use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

        let rows = |most: f32| {
            let battery = |channel| Channel::Battery(BatteryId::Total, channel);
            let flight = Flight::new(FlightData::from_frames(
                LogMeta::default(),
                FrameData {
                    t: vec![0.0, 1.0],
                    series: [
                        (
                            battery(BatteryChannel::ChargeLevel),
                            Values::F32(vec![90.0, 60.0]),
                        ),
                        (
                            battery(BatteryChannel::Voltage),
                            Values::F32(vec![15.2, 14.8]),
                        ),
                        (
                            battery(BatteryChannel::CellImbalance),
                            Values::F32(vec![0.02, most]),
                        ),
                    ]
                    .into(),
                    ..FrameData::default()
                },
            ));
            let whole = battery_section(&flight, "Battery", None, true, Units::default(), false);
            assert!(whole.rows.iter().any(|row| row.0 == "Voltage"));
            let short = short(whole);
            // Its charge as a bar too
            assert_eq!(short.visuals.len(), 1);
            short.rows.iter().map(|row| row.0).collect::<Vec<_>>()
        };
        assert_eq!(rows(0.05), ["Charge"]);
        assert_eq!(rows(0.12), ["Charge", "Cell imbalance"]);
    }
}
