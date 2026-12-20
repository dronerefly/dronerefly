//! The viewer's own widgets: plain functions over `allocate_exact_size` and the painter, styled by
//! the theme only. Each reports its role and label to AccessKit.

use egui::text::LayoutJob;
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Response, Role, Sense, Stroke, StrokeKind,
    TextFormat, Ui, Vec2, WidgetInfo,
};

use super::icons::{self, Icon};
use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The strongest action of a view: an inverted block
    Primary,
    /// A plain control
    Secondary,
    /// No fill until hovered
    Quiet,
}

/// A button with an optional icon
pub fn button(ui: &mut Ui, kind: Kind, icon: Option<Icon>, label: &str) -> Response {
    let font = theme::medium(14.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let icon_width = icon.map_or(0.0, |_| theme::ICON_SIZE + 6.0);
    let size = Vec2::new(galley.size().x + icon_width + 24.0, theme::CONTROL_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));

    if ui.is_rect_visible(rect) {
        // Disabled, a button is drawn as a secondary one: egui already fades a disabled Ui, and
        // the dark label of a primary button would vanish on its faded fill
        let (fill, ink) = match (kind, enabled) {
            (Kind::Primary, true) => (theme::ink(), theme::chrome()),
            (Kind::Primary | Kind::Secondary, _) => (theme::controls(), theme::ink()),
            (Kind::Quiet, _) => (Color32::TRANSPARENT, theme::ink_2()),
        };
        let painter = ui.painter();
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        painter.rect_filled(rect, radius, fill);
        if response.hovered() || response.has_focus() {
            let wash = if kind == Kind::Primary {
                Color32::from_black_alpha(30)
            } else {
                theme::wash_hover()
            };
            painter.rect_filled(rect, radius, wash);
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, theme::accent()),
                StrokeKind::Outside,
            );
        }
        let mut x = rect.left() + 12.0;
        if let Some(icon) = icon {
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(x + theme::ICON_SIZE / 2.0, rect.center().y),
                Vec2::splat(theme::ICON_SIZE),
            );
            icons::paint(painter, icon_rect, icon, ink);
            x += icon_width;
        }
        painter.galley(
            egui::pos2(x, rect.center().y - galley.size().y / 2.0),
            galley,
            ink,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// The height of the compact controls that sit side by side in a bar: dropdowns and small icon
/// buttons
pub const COMPACT_HEIGHT: f32 = theme::CONTROL_HEIGHT - 6.0;

/// An icon with a wash on hover, and its tooltip
pub fn icon_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> Response {
    icon_button_sized(ui, icon, tooltip, theme::CONTROL_HEIGHT)
}

/// An icon button as high as the dropdowns beside it
pub fn compact_icon_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> Response {
    icon_button_sized(ui, icon, tooltip, COMPACT_HEIGHT)
}

fn icon_button_sized(ui: &mut Ui, icon: Icon, tooltip: &str, side: f32) -> Response {
    let size = Vec2::splat(side);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, tooltip));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        if response.hovered() || response.has_focus() {
            painter.rect_filled(rect, radius, theme::wash_hover());
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, theme::accent()),
                StrokeKind::Outside,
            );
        }
        let ink = if response.hovered() {
            theme::ink()
        } else {
            theme::ink_2()
        };
        let icon_rect = egui::Rect::from_center_size(rect.center(), Vec2::splat(theme::ICON_SIZE));
        icons::paint(painter, icon_rect, icon, faded(ink, enabled));
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

/// One choice in a list that opens on a click, for choices too many to show side by side.
/// Returns the newly chosen index.
pub fn dropdown(ui: &mut Ui, id: &str, options: &[&str], selected: usize) -> Option<usize> {
    const HEIGHT: f32 = COMPACT_HEIGHT;
    const PAD: f32 = 8.0;
    const CHEVRON: f32 = 7.0;
    let font = theme::mono(12.0);
    let layout = |ui: &Ui, label: &str| {
        ui.painter()
            .layout_no_wrap(label.to_owned(), font.clone(), Color32::PLACEHOLDER)
    };
    let current = options.get(selected).copied().unwrap_or("");
    // The button fits the current choice; the list, the longest one
    let width = PAD + layout(ui, current).size().x + 6.0 + CHEVRON + PAD;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), Sense::click());
    let response = response.with_new_rect(rect);
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, enabled, current));
    let popup_id = ui.make_persistent_id(id);
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        if open {
            painter.rect_filled(rect, radius, theme::wash_hover());
        } else if response.hovered() || response.has_focus() {
            painter.rect_filled(rect, radius, theme::wash());
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, theme::accent()),
                StrokeKind::Outside,
            );
        }
        let lit = open || response.hovered();
        let ink = faded(if lit { theme::ink() } else { theme::ink_2() }, enabled);
        let galley = layout(ui, current);
        let painter = ui.painter();
        painter.galley(
            egui::pos2(rect.left() + PAD, rect.center().y - galley.size().y / 2.0),
            galley,
            ink,
        );
        chevron(
            painter,
            egui::pos2(rect.right() - PAD - CHEVRON / 2.0, rect.center().y),
            faded(if lit { theme::ink_2() } else { theme::ink_3() }, enabled),
        );
    }

    let chosen = dropdown_list(ui, &response, popup_id, options, selected, width);
    response.on_hover_cursor(CursorIcon::PointingHand);
    chosen
}

/// The list of a [`dropdown`], opened by a click on `response`, whatever it looks like: the
/// choices in rows, a check by the current one, at least `width` wide. Returns the newly chosen
/// index.
pub fn dropdown_list(
    ui: &Ui,
    response: &Response,
    popup_id: egui::Id,
    options: &[&str],
    selected: usize,
    width: f32,
) -> Option<usize> {
    const HEIGHT: f32 = COMPACT_HEIGHT;
    const PAD: f32 = 8.0;
    const CHECK: f32 = 9.0;
    let font = theme::mono(12.0);
    let layout = |ui: &Ui, label: &str| {
        ui.painter()
            .layout_no_wrap(label.to_owned(), font.clone(), Color32::PLACEHOLDER)
    };
    let widest = options
        .iter()
        .map(|label| layout(ui, label).size().x)
        .fold(0.0, f32::max);
    let list_width = (PAD + widest + 10.0 + CHECK + PAD).max(width);
    let rect = response.rect;
    let mut chosen = None;
    egui::Popup::menu(response)
        .id(popup_id)
        .gap(2.0)
        .width(list_width)
        // Opens toward the middle of the window, so that a list wider than its button stays in
        .align(if rect.center().x > ui.ctx().content_rect().center().x {
            egui::RectAlign::BOTTOM_END
        } else {
            egui::RectAlign::BOTTOM_START
        })
        .frame(popup_frame())
        .show(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 3.0);
            let row_width = ui.available_width().max(list_width - 6.0);
            for (index, label) in options.iter().enumerate() {
                let is_selected = index == selected;
                let (row, response) =
                    ui.allocate_exact_size(Vec2::new(row_width, HEIGHT), Sense::click());
                response.widget_info(|| {
                    WidgetInfo::selected(Role::ListBoxOption, true, is_selected, *label)
                });
                let painter = ui.painter();
                let radius = CornerRadius::same(theme::CONTROL_RADIUS);
                if response.hovered() {
                    painter.rect_filled(row, radius, theme::wash_hover());
                }
                if is_selected {
                    // A check on the right marks the current choice
                    check(
                        painter,
                        egui::pos2(row.right() - PAD - CHECK / 2.0, row.center().y),
                        theme::ink_2(),
                    );
                }
                let ink = if is_selected || response.hovered() {
                    theme::ink()
                } else {
                    theme::ink_2()
                };
                let galley = layout(ui, label);
                ui.painter().galley(
                    egui::pos2(row.left() + PAD, row.center().y - galley.size().y / 2.0),
                    galley,
                    ink,
                );
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() && !is_selected {
                    chosen = Some(index);
                }
            }
        });
    chosen
}

/// The frame of the lists that open over the content: dropdowns and menus
pub fn popup_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::line()))
        // The same margin as between the rows, and corners that follow theirs
        .corner_radius(CornerRadius::same(theme::CONTROL_RADIUS + 3))
        .inner_margin(egui::Margin::same(3))
        .shadow(theme::shadow())
}

/// A menu on a secondary click on `response`, in the frame and spacing of the app's other menus
pub fn context_menu(response: &Response, width: f32, add_contents: impl FnOnce(&mut Ui)) {
    egui::Popup::context_menu(response)
        .frame(popup_frame())
        .show(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
            add_contents(ui);
        });
}

/// A menu a click on `response` opens under it, which stays open while its rows are clicked,
/// for options turned on and off
pub fn click_menu(response: &Response, width: f32, add_contents: impl FnOnce(&mut Ui)) {
    egui::Popup::menu(response)
        .gap(2.0)
        .align(egui::RectAlign::BOTTOM_END)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .frame(popup_frame())
        .show(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
            add_contents(ui);
        });
}

/// A line between two groups of rows of a menu
pub fn menu_separator(ui: &mut Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 7.0), Sense::hover());
    ui.painter().hline(
        rect.x_range().shrink(4.0),
        rect.center().y,
        Stroke::new(1.0, theme::line()),
    );
}

/// A heading over a group of rows of a menu
pub fn menu_heading(ui: &mut Ui, text: &str) {
    let job = caps(text, theme::mono(10.0), theme::ink_3());
    let galley = ui.painter().layout_job(job);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    ui.painter().galley(
        egui::pos2(rect.left() + 8.0, rect.bottom() - galley.size().y - 4.0),
        galley,
        theme::ink_3(),
    );
}

/// A row of a menu with its shortcut's keys on the right
pub fn menu_shortcut_row(ui: &mut Ui, icon: Option<Icon>, label: &str, keys: &str) -> Response {
    let response = menu_row(ui, icon, label, None, false);
    ui.painter().text(
        response.rect.right_center() - Vec2::new(8.0, 0.0),
        egui::Align2::RIGHT_CENTER,
        keys,
        theme::body(12.0),
        theme::ink_3(),
    );
    response
}

/// The frame of the app's windows over the content: the settings, the about window
pub fn dialog_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(theme::PANEL_RADIUS))
        .shadow(theme::shadow())
        .inner_margin(egui::Margin::same(20))
}

/// A row of a menu that opens a submenu on its right, when hovered or clicked, in the frame of the
/// app's menus. Returns what the submenu's contents return, while it is open.
pub fn submenu_row<R>(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    // Room under the row, to keep it lit while its submenu is open and the pointer in it
    let wash = ui.painter().add(egui::Shape::Noop);
    let response = menu_row(ui, icon, label, None, false);
    let open = egui::containers::menu::MenuState::from_ui(ui, |state, _| {
        state.open_item
            == Some(egui::containers::menu::SubMenu::id_from_widget_id(
                response.id,
            ))
    });
    if open && !response.hovered() {
        ui.painter().set(
            wash,
            egui::epaint::RectShape::filled(
                response.rect,
                CornerRadius::same(theme::CONTROL_RADIUS),
                theme::wash_hover(),
            ),
        );
    }
    // An arrow to the right, where the submenu opens
    let tip = response.rect.right_center() - Vec2::new(10.0, 0.0);
    ui.painter().line(
        vec![tip + Vec2::new(-2.0, -3.5), tip, tip + Vec2::new(-2.0, 3.5)],
        Stroke::new(1.5, theme::ink_3()),
    );
    let config = egui::containers::menu::MenuConfig::new()
        .submenu_gap(2.0)
        .style(|style: &mut egui::Style| {
            style.spacing.menu_margin = egui::Margin::same(3);
            style.spacing.item_spacing = Vec2::new(0.0, 2.0);
            style.visuals.menu_corner_radius = CornerRadius::same(theme::CONTROL_RADIUS + 3);
            style.visuals.popup_shadow = theme::shadow();
            style.visuals.window_fill = theme::panel();
            style.visuals.window_stroke = Stroke::new(1.0, theme::line());
        });
    // egui places the submenu from the margins of the menu it opens from, as its style gives
    // them: the same as the frame of the app's menus, the two frames edge to edge, then the gap
    ui.style_mut().spacing.menu_margin = egui::Margin::same(3);
    ui.style_mut().visuals.window_stroke = Stroke::new(1.0, theme::line());
    egui::containers::menu::SubMenu::new()
        .config(config)
        .show(ui, &response, add_contents)
        .map(|inner| inner.inner)
}

/// The height of a menu row with a detail, and the room between its label and its detail
const DETAIL_ROW_HEIGHT: f32 = 44.0;
const DETAIL_GAP: f32 = 3.0;

/// A row of a menu: an icon, a label, a detail below it, and a check when `checked`
pub fn menu_row(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    detail: Option<&str>,
    checked: bool,
) -> Response {
    const PAD: f32 = 8.0;
    let height = if detail.is_some() {
        DETAIL_ROW_HEIGHT
    } else {
        COMPACT_HEIGHT
    };
    let width = ui.available_width();
    let (row, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::MenuItem, enabled, checked, label));
    if ui.is_rect_visible(row) {
        let painter = ui.painter();
        if response.hovered() && enabled {
            painter.rect_filled(
                row,
                CornerRadius::same(theme::CONTROL_RADIUS),
                theme::wash_hover(),
            );
        }
        let lit = response.hovered() || checked;
        let ink = faded(if lit { theme::ink() } else { theme::ink_2() }, enabled);
        let mut x = row.left() + PAD;
        if let Some(icon) = icon {
            let size = if detail.is_some() { 18.0 } else { 14.0 };
            let rect = egui::Rect::from_center_size(
                egui::pos2(x + size / 2.0, row.center().y),
                Vec2::splat(size),
            );
            icons::paint(painter, rect, icon, faded(theme::ink_2(), enabled));
            x += size + 8.0;
        }
        // Cut to the row, rather than over the menu's edge
        let room = row.right() - PAD - x - if checked { 14.0 } else { 0.0 };
        let line = |text: &str, font: egui::FontId, color: Color32| {
            let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(0.0));
            painter.layout_job(job)
        };
        let galley = line(label, theme::body(13.0), ink);
        match detail {
            Some(detail) => {
                let small = line(detail, theme::body(11.5), theme::ink_3());
                let gap = DETAIL_GAP;
                let top = row.center().y - (galley.size().y + gap + small.size().y) / 2.0;
                let below = top + galley.size().y + gap;
                painter.galley(egui::pos2(x, top), galley, ink);
                painter.galley(egui::pos2(x, below), small, theme::ink_3());
            }
            None => {
                painter.galley(
                    egui::pos2(x, row.center().y - galley.size().y / 2.0),
                    galley,
                    ink,
                );
            }
        }
        if checked {
            check(
                painter,
                egui::pos2(row.right() - PAD - 4.5, row.center().y),
                theme::ink_2(),
            );
        }
    }
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// A card with a large icon above its label, at `rect`, faded when not `enabled`
pub fn card(ui: &mut Ui, rect: egui::Rect, icon: Icon, label: &str, enabled: bool) -> Response {
    let id = ui.scope_id().with(("card", label));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    let lit = response.hovered() && enabled;
    let painter = ui.painter();
    let radius = CornerRadius::same(theme::CONTROL_RADIUS + 2);
    painter.rect_filled(rect, radius, theme::panel());
    if lit {
        painter.rect_filled(rect, radius, theme::wash_hover());
    }
    let stroke = if lit { theme::ink_4() } else { theme::line() };
    painter.rect_stroke(rect, radius, Stroke::new(1.0, stroke), StrokeKind::Inside);
    let ink = faded(if lit { theme::ink() } else { theme::ink_2() }, enabled);
    icons::paint(
        painter,
        egui::Rect::from_center_size(rect.center() - Vec2::new(0.0, 12.0), Vec2::splat(26.0)),
        icon,
        ink,
    );
    painter.text(
        rect.center() + Vec2::new(0.0, 22.0),
        Align2::CENTER_CENTER,
        label,
        theme::body(13.0),
        ink,
    );
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// A small check mark centered on a point, drawn like the chevron
pub fn check(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    painter.line(
        vec![
            center + Vec2::new(-4.5, 0.0),
            center + Vec2::new(-1.5, 3.0),
            center + Vec2::new(4.5, -3.0),
        ],
        Stroke::new(1.5, color),
    );
}

/// A small downward chevron centered on a point
pub fn chevron(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let half = Vec2::new(3.5, 2.0);
    painter.line(
        vec![
            center + Vec2::new(-half.x, -half.y),
            center + Vec2::new(0.0, half.y),
            center + Vec2::new(half.x, -half.y),
        ],
        Stroke::new(1.5, color),
    );
}

/// One choice among a few, side by side. Returns the newly chosen index.
pub fn segmented(ui: &mut Ui, options: &[&str], selected: usize) -> Option<usize> {
    segmented_sized(ui, options, selected, 12.0, theme::CONTROL_HEIGHT - 4.0)
}

/// A segmented choice in a smaller font and height, in a row of text
pub fn segmented_sized(
    ui: &mut Ui,
    options: &[&str],
    selected: usize,
    font_size: f32,
    height: f32,
) -> Option<usize> {
    let font = theme::mono(font_size);
    let galleys: Vec<_> = options
        .iter()
        .map(|text| {
            ui.painter()
                .layout_no_wrap((*text).to_owned(), font.clone(), Color32::PLACEHOLDER)
        })
        .collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 16.0).collect();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(widths.iter().sum(), height), Sense::hover());
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    ui.painter().rect_filled(rect, radius, theme::sunken());

    let mut chosen = None;
    let mut x = rect.left();
    for (index, (galley, width)) in galleys.into_iter().zip(widths).enumerate() {
        let cell = egui::Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new(width, height));
        x += width;
        let id = ui.scope_id().with(("segment", options[index]));
        let response = ui.interact(cell, id, Sense::click());
        let is_selected = index == selected;
        response.widget_info(|| {
            WidgetInfo::selected(Role::RadioButton, true, is_selected, options[index])
        });
        let painter = ui.painter();
        if is_selected {
            painter.rect_filled(cell.shrink(2.0), radius, theme::controls());
        } else if response.hovered() {
            painter.rect_filled(cell.shrink(2.0), radius, theme::wash());
        }
        let ink = if is_selected {
            theme::ink()
        } else {
            theme::ink_3()
        };
        painter.galley(cell.center() - galley.size() / 2.0, galley, ink);
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() && !is_selected {
            chosen = Some(index);
        }
    }
    chosen
}

/// A switch, on or off, `height` points high and nearly twice as wide: its knob slides to the
/// right and its track takes the accent when on. Returns whether it was flipped.
pub fn switch(ui: &mut Ui, on: bool, label: &str, height: f32) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(height * 1.8, height), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, label));
    let shown = ui.ctx().animate_bool_with_time(response.id, on, 0.12);
    let track = theme::sunken().lerp_to_gamma(theme::accent(), shown);
    let track = faded(track, enabled);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same((height / 2.0) as u8), track);
    if response.hovered() {
        painter.rect_filled(
            rect,
            CornerRadius::same((height / 2.0) as u8),
            theme::wash(),
        );
    }
    let radius = height / 2.0 - 2.0;
    let x = egui::lerp(
        (rect.left() + 2.0 + radius)..=(rect.right() - 2.0 - radius),
        shown,
    );
    let knob = if on { Color32::WHITE } else { theme::ink_2() };
    let knob = faded(knob, enabled);
    painter.circle_filled(egui::pos2(x, rect.center().y), radius, knob);
    if !enabled {
        return false;
    }
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Warning,
    Error,
}

/// A small label in a pill
pub fn badge(ui: &mut Ui, text: &str, tone: Tone) -> Response {
    let color = match tone {
        Tone::Neutral => theme::ink_2(),
        Tone::Accent => theme::accent(),
        Tone::Warning => theme::warning(),
        Tone::Error => theme::error(),
    };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme::mono(11.0), color);
    let size = galley.size() + Vec2::new(12.0, 6.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(255), color.gamma_multiply(0.14));
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    response
}

/// A heading for a group of controls or values: mono, upper case, spaced letters
pub fn section_label(ui: &mut Ui, text: &str) -> Response {
    let job = caps(text, theme::mono(11.0), theme::ink_3());
    let galley = ui.painter().layout_job(job);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    ui.painter().galley(rect.min, galley, theme::ink_3());
    response
}

/// Upper case text with letters 0.15 em apart
pub fn caps(text: &str, font: FontId, color: Color32) -> LayoutJob {
    let spacing = font.size * 0.15;
    let mut job = LayoutJob::default();
    job.append(
        &text.to_uppercase(),
        0.0,
        TextFormat {
            font_id: font,
            color,
            extra_letter_spacing: spacing,
            ..Default::default()
        },
    );
    job
}

/// A name over a chart keyed to its line by a swatch of the line's color, as dashboards' legends
/// do, with a value after it if any: the text stays in the ink, so the colors can be as light as
/// the lines want. No swatch for text of no line, a unit say. A hidden line's swatch and text
/// are faded.
pub fn keyed(ui: &mut Ui, dot: Option<Color32>, hidden: bool, name: &str, value: &str) -> Response {
    let font = theme::mono(11.0);
    // A line's name as on every legend, its figures after it quieter, as a dashboard's
    let name_ink = match dot {
        None => theme::ink_3(),
        Some(_) => theme::ink_2(),
    };
    let mut job = LayoutJob::default();
    let format = |color: Color32| TextFormat {
        font_id: font.clone(),
        color: if hidden { theme::ink_4() } else { color },
        ..Default::default()
    };
    if !name.is_empty() {
        job.append(name, 0.0, format(name_ink));
    }
    if !value.is_empty() {
        let gap = if name.is_empty() { 0.0 } else { 5.0 };
        job.append(value, gap, format(theme::ink_3()));
    }
    // One piece, measured first, so a wrapping row moves it whole to the next line
    let galley = ui.painter().layout_job(job);
    let lead = if dot.is_some() { SWATCH.x + 6.0 } else { 0.0 };
    let size = Vec2::new(lead + galley.size().x, galley.size().y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if let Some(color) = dot {
        let bar = egui::Rect::from_center_size(
            egui::pos2(rect.left() + SWATCH.x / 2.0, rect.center().y),
            SWATCH,
        );
        // A hidden line's swatch faded, as its name
        let color = if hidden {
            color.gamma_multiply(0.35)
        } else {
            color
        };
        ui.painter().rect_filled(bar, SWATCH.y / 2.0, color);
    }
    let at = egui::pos2(rect.left() + lead, rect.top());
    ui.painter().galley(at, galley, theme::ink());
    response
}

/// The size of [`keyed`]'s swatch: a short thick line, as the lines it stands for
const SWATCH: Vec2 = Vec2::new(14.0, 4.0);

/// The values of several lines at one place under the pointer, as dashboards show them: `header`
/// over each line's swatch, name and value, the values on the right. As wide as its text, not as
/// wide as a tooltip may be.
pub fn values_tooltip(response: &Response, header: &str, rows: &[(Color32, String, String)]) {
    if rows.is_empty() {
        return;
    }
    // At once and while the pointer moves, not after it rests as egui's tooltips do
    egui::Tooltip::for_widget(response).at_pointer().show(|ui| {
        // Rows as high as their text, close together
        ui.spacing_mut().interact_size.y = 14.0;
        ui.spacing_mut().item_spacing.y = 1.0;
        let font = theme::mono(11.0);
        ui.label(
            egui::RichText::new(header)
                .font(font.clone())
                .color(theme::ink_2()),
        );
        ui.add_space(2.0);
        let laid: Vec<_> = (rows.iter())
            .map(|(color, name, value)| {
                let painter = ui.painter();
                let name = painter.layout_no_wrap(name.clone(), font.clone(), theme::ink_2());
                let value = painter.layout_no_wrap(value.clone(), font.clone(), theme::ink());
                (*color, name, value)
            })
            .collect();
        let names = (laid.iter()).fold(0.0f32, |w, (_, name, _)| w.max(name.size().x));
        let values = (laid.iter()).fold(0.0f32, |w, (_, _, value)| w.max(value.size().x));
        let width = SWATCH.x + 6.0 + names + 16.0 + values;
        for (color, name, value) in laid {
            let height = name.size().y.max(SWATCH.y) + 3.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
            let painter = ui.painter();
            let y = rect.center().y;
            let bar =
                egui::Rect::from_center_size(egui::pos2(rect.left() + SWATCH.x / 2.0, y), SWATCH);
            painter.rect_filled(bar, SWATCH.y / 2.0, color);
            let name_at = egui::pos2(rect.left() + SWATCH.x + 6.0, y - name.size().y / 2.0);
            painter.galley(name_at, name, theme::ink_2());
            let value_at = egui::pos2(rect.right() - value.size().x, y - value.size().y / 2.0);
            painter.galley(value_at, value, theme::ink());
        }
    });
}

/// The head of a playhead: a triangle pointing down from `top`, where its line starts
pub fn playhead_head(top: egui::Pos2, color: Color32) -> egui::Shape {
    let (half, height) = (5.0, 7.0);
    egui::Shape::convex_polygon(
        vec![
            egui::pos2(top.x - half, top.y),
            egui::pos2(top.x + half, top.y),
            egui::pos2(top.x, top.y + height),
        ],
        color,
        Stroke::NONE,
    )
}

/// A centered message with an icon, for empty panels
pub fn placeholder(ui: &mut Ui, icon: Icon, title: &str, detail: &str) {
    let rect = ui.available_rect_before_wrap();
    let painter = ui.painter();
    let center = rect.center();
    let icon_rect = egui::Rect::from_center_size(center - Vec2::new(0.0, 28.0), Vec2::splat(28.0));
    icons::paint(painter, icon_rect, icon, theme::ink_4());
    painter.text(
        center + Vec2::new(0.0, 2.0),
        Align2::CENTER_CENTER,
        title,
        theme::body(14.0),
        theme::ink_2(),
    );
    painter.text(
        center + Vec2::new(0.0, 22.0),
        Align2::CENTER_CENTER,
        detail,
        theme::body(12.0),
        theme::ink_3(),
    );
    ui.allocate_rect(rect, Sense::hover());
}

/// `v` with `precision` decimals, never "-0.0"
pub fn number(v: f64, precision: usize) -> String {
    let text = format!("{v:.precision$}");
    match text.strip_prefix('-') {
        Some(rest) if rest.chars().all(|c| c == '0' || c == '.') => rest.to_owned(),
        _ => text,
    }
}

fn faded(color: Color32, enabled: bool) -> Color32 {
    if enabled {
        color
    } else {
        color.gamma_multiply(0.4)
    }
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn a_click_menu_opens_on_a_click_and_stays_open_through_its_rows() {
        use egui::{Pos2, Rect, Vec2};
        let ctx = egui::Context::default();
        let (mut button, mut row) = (Rect::NOTHING, Rect::NOTHING);
        let mut rows = 0;
        let frame = |click: Option<Pos2>, button: &mut Rect, row: &mut Rect, rows: &mut usize| {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                ..Default::default()
            };
            if let Some(at) = click {
                input.events.push(egui::Event::PointerMoved(at));
                for pressed in [true, false] {
                    input.events.push(egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    });
                }
            }
            let mut output = ctx.run_ui(input, |ui| {
                ui.add_space(20.0);
                let response = super::compact_icon_button(ui, super::Icon::Settings, "Options");
                *button = response.rect;
                super::click_menu(&response, 200.0, |ui| {
                    let clicked = super::menu_row(ui, None, "Row", None, false);
                    *row = clicked.rect;
                    *rows += usize::from(clicked.clicked());
                });
            });
            output.textures_delta.clear();
        };
        frame(None, &mut button, &mut row, &mut rows);
        frame(Some(button.center()), &mut button, &mut row, &mut rows);
        row = Rect::NOTHING;
        frame(None, &mut button, &mut row, &mut rows);
        assert!(row.is_positive(), "the menu opened");
        frame(Some(row.center()), &mut button, &mut row, &mut rows);
        assert_eq!(rows, 1);
        row = Rect::NOTHING;
        frame(None, &mut button, &mut row, &mut rows);
        assert!(row.is_positive(), "the menu is still open");
    }

    #[test]
    fn numbers_have_no_negative_zero() {
        assert_eq!(number(-0.04, 1), "0.0");
        assert_eq!(number(-0.0, 0), "0");
        assert_eq!(number(-0.06, 1), "-0.1");
        assert_eq!(number(12.345, 2), "12.35");
    }
}
