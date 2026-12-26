//! The bar of the tabs of the open workspace: opened, moved, renamed, added and closed there

use egui::{Color32, CornerRadius, CursorIcon, Rect, Sense, Stroke, Ui, Vec2};

use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    shortcut_tip, theme, widgets,
};

use crate::content::NEW_TAB;
use crate::controls;
use crate::workspaces::default_tabs::DefaultTab;
use crate::workspaces::tab_icons;
use crate::workspaces::{Tab, TabId, Workspace, WorkspaceId, Workspaces};

/// What goes on in the bar
#[derive(Clone, Default)]
pub struct Bar {
    /// The workspace and its tab open when it was last drawn
    open: Option<(WorkspaceId, TabId)>,
    /// The tab being renamed, and its new name
    renaming: Option<(TabId, String)>,
    /// The tab whose icon is being chosen
    choosing: Option<TabId>,
}

impl Bar {
    /// Leaves what goes on with another workspace, and a name with another tab
    fn follow(&mut self, workspace: &Workspace) {
        let open = (workspace.id(), workspace.tab().id());
        match self.open {
            Some((id, _)) if id != open.0 => *self = Bar::default(),
            Some((_, tab)) if tab != open.1 => self.renaming = None,
            _ => {}
        }
        self.open = Some(open);
    }
}

/// A tab the user closed, and the step to undo
pub struct Closed {
    pub name: String,
    pub step: u64,
}

/// What the user asked for in the bar, applied once it is drawn
enum Action {
    Open(usize),
    /// Edits the name of a tab
    Rename(usize),
    Renamed(usize, String),
    ChooseIcon(usize),
    SetIcon(usize, Option<&'static str>),
    Duplicate(usize),
    Reset(usize),
    Close(usize),
    Reorder(usize, usize),
    Add(Option<DefaultTab>),
}

/// The height of the bar the tabs are in, under the top bar
pub const BAR_HEIGHT: f32 = 40.0;
/// The height of a tab, which floats in the bar
const TAB_HEIGHT: f32 = 28.0;
/// Over and under the tabs in their bar
#[cfg(not(target_arch = "wasm32"))]
pub const MARGIN: i8 = ((BAR_HEIGHT - TAB_HEIGHT) / 2.0) as i8;
/// Room before a tab's icon, and after its name, where the close button shows: less before, as the
/// icon has some of its own around it
const TAB_PAD: f32 = 14.0;
const TAB_END: f32 = 18.0;
/// The icon of a tab, and the space after it
const TAB_ICON: f32 = 14.0;
const TAB_ICON_GAP: f32 = 6.0;
/// How far the name is over the middle of its line: its letters are lower in it, which shows beside
/// the icon
const TAB_NAME_RISE: f32 = 1.0;
const TAB_RADIUS: CornerRadius = CornerRadius::same(8);
/// The close button of the tab under the pointer, and the space on its right
const TAB_CLOSE: f32 = 14.0;
const TAB_CLOSE_PAD: f32 = 3.0;
/// The room of the name under which a tab that isn't open has no close button: a click to open it
/// would close it
const TAB_CLOSE_FROM: f32 = 24.0;
/// Over how much of its end a name cut to fit fades out
const TAB_FADE: f32 = 16.0;
/// How long the tabs take to slide to their place, around a dragged one
const TAB_SLIDE: f32 = 0.12;
/// The height of the line between two tabs
const TAB_LINE: f32 = 14.0;

/// The space before the add button, and the room it takes with it
const ADD_GAP: f32 = 4.0;
const ADD_ROOM: f32 = ADD_GAP + widgets::COMPACT_HEIGHT;

/// The widths of tabs whose `natural` widths may not fit in `room`: the widest are narrowed to one
/// width, so that short names stay whole, and never below `min`
fn fit(natural: &[f32], room: f32, min: f32) -> Vec<f32> {
    if natural.iter().sum::<f32>() <= room {
        return natural.to_vec();
    }
    let mut sorted = natural.to_vec();
    sorted.sort_by(f32::total_cmp);
    // The cap that spends the room: the tabs under it keep their width, the others take it
    let mut left = room;
    let mut cap = min;
    for (index, width) in sorted.iter().enumerate() {
        let share = left / (sorted.len() - index) as f32;
        if *width > share {
            cap = share;
            break;
        }
        left -= width;
        cap = *width;
    }
    let cap = cap.max(min);
    natural.iter().map(|width| width.min(cap)).collect()
}

/// The drag of a tab, kept between frames
#[derive(Clone, Copy, Default)]
struct Drag {
    /// Where the pointer holds the tab, from its left edge
    grab: f32,
    /// Until when the tabs slide to their place; they are put there otherwise, as the window
    /// resizes
    slide_until: f64,
}

/// A name in `color` that fades out before `width`
fn faded(galley: &egui::Galley, width: f32, color: Color32) -> egui::Galley {
    let mut galley = galley.clone();
    let fade = TAB_FADE.min(width);
    for placed in &mut galley.rows {
        let left = placed.pos.x;
        let row = std::sync::Arc::make_mut(&mut placed.row);
        for vertex in &mut row.visuals.mesh.vertices {
            let shown = ((width - left - vertex.pos.x) / fade).clamp(0.0, 1.0);
            vertex.color = color.gamma_multiply(shown);
        }
    }
    galley
}

/// The tabs of the open workspace, which float in the bar like a browser's, and the `+` that adds
/// one, in `max_width` at most: tabs that don't fit get narrower, their names cut. Returns the tab
/// the user closed, to undo.
pub fn bar(
    ui: &mut Ui,
    workspaces: &mut Workspaces,
    state: &mut Bar,
    max_width: f32,
) -> Option<Closed> {
    state.follow(workspaces.current());
    let action = draw(ui, workspaces.current(), state, max_width);
    let mut closed = None;
    match action {
        Some(Action::Open(index)) => {
            workspaces.open_tab(index);
            state.renaming = None;
        }
        Some(Action::Rename(index)) => {
            let tab = &workspaces.current().tabs[index];
            state.renaming = Some((tab.id(), tab.name.clone()));
        }
        Some(Action::Renamed(index, name)) => workspaces.rename_tab(index, name),
        // Shown from the next frame: the click that asked for it would close it
        Some(Action::ChooseIcon(index)) => {
            state.choosing = Some(workspaces.current().tabs[index].id());
            ui.ctx().request_repaint();
        }
        Some(Action::SetIcon(index, icon)) => {
            workspaces.set_tab_icon(index, icon.map(str::to_owned));
        }
        Some(Action::Duplicate(index)) => workspaces.duplicate_tab(index),
        Some(Action::Reset(index)) => workspaces.reset_tab(index),
        Some(Action::Close(index)) => {
            let name = workspaces.current().tabs[index].name.clone();
            closed = workspaces
                .close_tab(index)
                .map(|step| Closed { name, step });
        }
        Some(Action::Reorder(from, to)) => workspaces.reorder_tab(from, to),
        Some(Action::Add(tab)) => workspaces.add_tab(tab),
        None => {}
    }
    closed
}

/// Draws the bar, and gives what the user asked for
fn draw(ui: &mut Ui, workspace: &Workspace, state: &mut Bar, max_width: f32) -> Option<Action> {
    let mut action = None;
    let font = theme::medium(13.0);
    const GAP: f32 = 3.0;
    let count = workspace.tabs.len();
    // The last tab stays
    let closable = count > 1;
    let chrome = TAB_PAD + TAB_ICON + TAB_ICON_GAP + TAB_END;
    let galleys: Vec<_> = workspace
        .tabs
        .iter()
        .map(|tab| {
            ui.painter()
                .layout_no_wrap(tab.name.clone(), font.clone(), Color32::PLACEHOLDER)
        })
        .collect();
    let natural: Vec<f32> = galleys
        .iter()
        .enumerate()
        .map(|(index, galley)| {
            let text = galley.size().x;
            match &state.renaming {
                Some((renaming, _)) if *renaming == workspace.tabs[index].id() => {
                    (chrome + text).max(160.0)
                }
                _ => chrome + text,
            }
        })
        .collect();
    // The room of the tabs: the bar's, but the add button, the space egui leaves after the tabs
    // and the gaps
    let add_room = ADD_ROOM + ui.spacing().item_spacing.x;
    let room = max_width - add_room - GAP * natural.len().saturating_sub(1) as f32;
    let widths = fit(&natural, room, TAB_PAD + TAB_ICON + TAB_END);
    let total = widths.iter().sum::<f32>() + GAP * widths.len().saturating_sub(1) as f32;
    let (row, _) = ui.allocate_exact_size(Vec2::new(total, TAB_HEIGHT), Sense::hover());

    let mut cells = Vec::with_capacity(widths.len());
    let mut x = row.left();
    for width in &widths {
        cells.push(Rect::from_min_size(
            egui::pos2(x, row.top()),
            Vec2::new(*width, TAB_HEIGHT),
        ));
        x += width + GAP;
    }

    // A dragged tab follows the pointer, and the others slide out of its way
    let scope = ui.scope_id();
    let tab_id = |tab: &Tab| scope.with(("tab", workspace.id(), tab.id()));
    let dragged = (workspace.tabs.iter()).position(|tab| ui.ctx().is_being_dragged(tab_id(tab)));
    let drag_id = scope.with("tab_drag");
    let mut drag: Drag = ui.data(|d| d.get_temp(drag_id)).unwrap_or_default();
    let now = ui.input(|i| i.time);
    if let Some(index) = dragged {
        if ui.ctx().drag_started_id() == Some(tab_id(&workspace.tabs[index])) {
            let held = ui.input(|i| i.pointer.press_origin());
            drag.grab = held.map_or(0.0, |p| p.x - cells[index].left());
            action = Some(Action::Open(index));
        }
        drag.slide_until = now + f64::from(TAB_SLIDE);
        ui.data_mut(|d| d.insert_temp(drag_id, drag));
    }
    let drawn: Vec<Rect> = (cells.iter().enumerate())
        .map(|(index, cell)| {
            let held = (dragged == Some(index))
                .then(|| ui.input(|i| i.pointer.interact_pos()))
                .flatten();
            let target = match held {
                Some(pointer) => {
                    let last = (row.right() - cell.width()).max(row.left());
                    (pointer.x - drag.grab).clamp(row.left(), last)
                }
                None => cell.left(),
            };
            let time = if held.is_none() && now < drag.slide_until {
                TAB_SLIDE
            } else {
                0.0
            };
            let id = tab_id(&workspace.tabs[index]).with("x");
            let x = (ui.ctx()).animate_value_with_time(id, target - row.left(), time);
            cell.with_min_x(row.left() + x)
                .with_max_x(row.left() + x + cell.width())
        })
        .collect();
    if let (Some(from), None) = (dragged, &action) {
        let to = drop_index(&cells, from, drawn[from]);
        if to != from {
            action = Some(Action::Reorder(from, to));
        }
    }
    // The dragged tab is over the others
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_key(|index| dragged == Some(*index));

    // The tabs with a ground, which need no line beside them
    let mut filled = vec![false; count];
    for index in order {
        let (galley, cell) = (galleys[index].clone(), drawn[index]);
        let tab = &workspace.tabs[index];
        let is_active = index == workspace.active;
        let renaming = matches!(&state.renaming, Some((id, _)) if *id == tab.id());
        let text_left = cell.left() + TAB_PAD + TAB_ICON + TAB_ICON_GAP;
        let middle = cell.center().y - TAB_NAME_RISE;
        let text_room = (cell.right() - TAB_END - text_left).max(0.0);
        let cut = galley.size().x > text_room + 0.5;
        let response = if renaming {
            None
        } else {
            let response = ui.interact(cell, tab_id(tab), Sense::click_and_drag());
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Tab, true, is_active, &tab.name)
            });
            // A name cut to fit, whole on hover
            Some(if cut {
                response.on_hover_text(&tab.name)
            } else {
                response
            })
        };
        let hovered = response
            .as_ref()
            .is_some_and(|r| r.contains_pointer() || r.dragged());
        filled[index] = is_active || hovered;
        if dragged == Some(index) {
            // Nothing shows through it
            ui.painter().rect_filled(cell, TAB_RADIUS, theme::chrome());
        }
        if is_active {
            ui.painter()
                .rect_filled(cell, TAB_RADIUS, theme::wash_hover());
        } else if hovered {
            ui.painter().rect_filled(cell, TAB_RADIUS, theme::wash());
        }
        let ink = if is_active {
            theme::ink()
        } else if hovered {
            theme::ink_2()
        } else {
            theme::ink_3()
        };
        tab_icons::paint(
            tab,
            ui.painter(),
            Rect::from_center_size(
                egui::pos2(cell.left() + TAB_PAD + TAB_ICON / 2.0, cell.center().y),
                Vec2::splat(TAB_ICON),
            ),
            if is_active { theme::ink_2() } else { ink },
        );

        if renaming {
            if let Some((_, name)) = &mut state.renaming {
                // One row of text where the name is, in a child that leaves the bar's cursor
                // alone: the tabs after it and the add button keep their places
                let height = ui.fonts_mut(|fonts| fonts.row_height(&font));
                let field = Rect::from_min_max(
                    egui::pos2(text_left - 4.0, middle - height / 2.0),
                    egui::pos2(cell.right() - TAB_END + 4.0, middle + height / 2.0),
                );
                ui.painter().rect_filled(
                    field.expand2(Vec2::new(0.0, 4.0)),
                    CornerRadius::same(theme::CONTROL_RADIUS),
                    theme::controls(),
                );
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field));
                let edit = child.add(
                    egui::TextEdit::singleline(name)
                        .font(font.clone())
                        .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(4, 0)))
                        .desired_width(field.width() - 8.0),
                );
                if !edit.has_focus() && !edit.lost_focus() {
                    edit.request_focus();
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    state.renaming = None;
                } else if edit.lost_focus() {
                    let name = name.trim().to_owned();
                    if !name.is_empty() {
                        action = Some(Action::Renamed(index, name));
                    }
                    state.renaming = None;
                }
            }
            continue;
        }
        let at = egui::pos2(text_left, middle - galley.size().y / 2.0);
        if !cut {
            ui.painter().galley(at, galley, ink);
        } else if text_room > 0.0 {
            let galley = faded(&galley, text_room, ink);
            let clip = cell.with_max_x(text_left + text_room);
            ui.painter()
                .with_clip_rect(clip.intersect(ui.clip_rect()))
                .galley(at, galley.into(), ink);
        }
        let Some(response) = response else {
            continue;
        };

        let roomy = is_active || text_room >= TAB_CLOSE_FROM;
        if closable && roomy && hovered && dragged.is_none() {
            let close = Rect::from_center_size(
                egui::pos2(
                    cell.right() - TAB_CLOSE_PAD - TAB_CLOSE / 2.0,
                    cell.center().y,
                ),
                Vec2::splat(TAB_CLOSE),
            );
            let button = ui
                .interact(close, response.id.with("close"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Close");
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close"));
            let color = if button.hovered() {
                ui.painter().rect_filled(
                    close,
                    CornerRadius::same(theme::CONTROL_RADIUS),
                    theme::wash_hover(),
                );
                theme::ink()
            } else {
                theme::ink_2()
            };
            icons::paint(ui.painter(), close.shrink(1.0), Icon::Close, color);
            if button.clicked() {
                action = Some(Action::Close(index));
            }
        }
        if response.double_clicked() {
            action = Some(Action::Rename(index));
        } else if response.clicked() {
            action = Some(Action::Open(index));
        }
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        if state.choosing == Some(tab.id()) {
            let mut open = true;
            let chosen = icon_picker(&response, tab, &mut open);
            if let Some(icon) = chosen {
                action = Some(Action::SetIcon(index, icon));
            }
            if chosen.is_some() || !open {
                state.choosing = None;
            }
        }
        controls::context_menu(&response, 180.0, |ui| {
            let row = |ui: &mut Ui, label: &str, enabled: bool| {
                ui.add_enabled_ui(enabled, |ui| {
                    widgets::menu_row(ui, None, label, None, false)
                })
                .inner
                .clicked()
            };
            if row(ui, "Rename", true) {
                action = Some(Action::Rename(index));
            }
            if row(ui, "Change icon…", true) {
                action = Some(Action::ChooseIcon(index));
            }
            if row(ui, "Duplicate", true) {
                action = Some(Action::Duplicate(index));
            }
            if row(ui, "Reset", workspace.tab_changed(index)) {
                action = Some(Action::Reset(index));
            }
            widgets::menu_separator(ui);
            if row(ui, "Close", closable) {
                action = Some(Action::Close(index));
            }
            if action.is_some() {
                ui.close();
            }
        });
    }

    // A line after each tab, but beside those with a ground; after the last, before the add button
    for (index, cell) in drawn.iter().enumerate() {
        let next = filled.get(index + 1).copied();
        if filled[index] || next.unwrap_or(false) {
            continue;
        }
        ui.painter().vline(
            cell.right() + GAP / 2.0,
            egui::Rangef::point(cell.center().y).expand(TAB_LINE / 2.0),
            Stroke::new(1.0, theme::line()),
        );
    }

    if dragged.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }

    ui.add_space(ADD_GAP);
    let add = widgets::compact_icon_button(
        ui,
        Icon::Add,
        &shortcut_tip(ui.ctx(), "Add a tab", &NEW_TAB),
    );
    widgets::fitted_menu(egui::Popup::menu(&add), &add, false, |ui| {
        ui.set_width(280.0);
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
        let empty = "Add the panels yourself";
        if widgets::menu_row(ui, Some(Icon::Panels), "Empty tab", Some(empty), false).clicked() {
            action = Some(Action::Add(None));
        }
        let ready = workspace.ready_made();
        if !ready.is_empty() {
            ui.add_space(4.0);
            widgets::menu_heading(ui, "Ready-made");
        }
        for tab in ready {
            let (icon, detail) = (Some(tab.icon()), Some(tab.detail()));
            if widgets::menu_row(ui, icon, tab.title(), detail, false).clicked() {
                action = Some(Action::Add(Some(tab)));
            }
        }
        if action.is_some() {
            ui.close();
        }
    });
    action
}

/// The icons to choose from, under a tab. Returns the one chosen,
/// `Some(None)` for the default one; `open` turns false when the user leaves.
fn icon_picker(
    response: &egui::Response,
    tab: &Tab,
    open: &mut bool,
) -> Option<Option<&'static str>> {
    const COLUMNS: usize = 6;
    const CELL: f32 = 28.0;
    const ICON: f32 = 16.0;
    let mut chosen = None;
    egui::Popup::from_response(response)
        .id(response.id.with("icons"))
        .open_bool(open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .gap(4.0)
        .align(egui::RectAlign::BOTTOM_START)
        .frame(widgets::popup_frame())
        .show(|ui| {
            let width = COLUMNS as f32 * CELL;
            ui.set_width(width);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let rows = tab_icons::all().len().div_ceil(COLUMNS);
            let size = Vec2::new(width, rows as f32 * CELL);
            let (grid, _) = ui.allocate_exact_size(size, Sense::hover());
            for (i, icon) in tab_icons::all().iter().enumerate() {
                let place = Vec2::new((i % COLUMNS) as f32, (i / COLUMNS) as f32) * CELL;
                let cell = Rect::from_min_size(grid.min + place, Vec2::splat(CELL));
                let selected = tab.icon.as_deref() == Some(icon.name);
                let title = icon.title();
                let cell_response = ui.interact(cell, response.id.with(icon.name), Sense::click());
                cell_response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, selected, &title)
                });
                let ground = if cell_response.hovered() {
                    Some(theme::wash_hover())
                } else {
                    selected.then(theme::wash_selected)
                };
                if let Some(ground) = ground {
                    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
                    ui.painter().rect_filled(cell.shrink(1.0), radius, ground);
                }
                let ink = if selected || cell_response.hovered() {
                    theme::ink()
                } else {
                    theme::ink_2()
                };
                let rect = Rect::from_center_size(cell.center(), Vec2::splat(ICON));
                icon.paint(ui.painter(), rect, ink);
                if cell_response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(title)
                    .clicked()
                {
                    chosen = Some(Some(icon.name));
                }
            }
            if tab.icon.is_some() {
                widgets::menu_separator(ui);
                if widgets::menu_row(
                    ui,
                    Some(tab_icons::default_icon(tab)),
                    "Default icon",
                    None,
                    false,
                )
                .clicked()
                {
                    chosen = Some(None);
                }
            }
        });
    chosen
}

/// The place among the tabs, at `cells`, of the one dragged from `from` to `drawn`: past those
/// whose middle it covers
fn drop_index(cells: &[Rect], from: usize, drawn: Rect) -> usize {
    let before = cells[..from]
        .iter()
        .position(|cell| drawn.left() < cell.center().x);
    let after = cells[from + 1..]
        .iter()
        .rposition(|cell| drawn.right() > cell.center().x);
    before.or(after.map(|i| from + 1 + i)).unwrap_or(from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dronerefly_flight_views::{Palettes, Theme};

    fn names(workspaces: &Workspaces) -> Vec<&str> {
        let tabs = workspaces.current().tabs.iter();
        tabs.map(|tab| tab.name.as_str()).collect()
    }

    #[test]
    fn tabs_that_dont_fit_get_narrower() {
        assert_eq!(fit(&[50.0, 80.0], 200.0, 40.0), [50.0, 80.0]);
        assert_eq!(fit(&[50.0, 100.0, 120.0], 210.0, 40.0), [50.0, 80.0, 80.0]);
        assert_eq!(fit(&[100.0, 100.0], 20.0, 40.0), [40.0, 40.0]);
    }

    #[test]
    fn the_tab_under_the_pointer_has_a_close_button_open_or_not() {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &Palettes::default(), Theme::Dark);
        let mut workspaces =
            Workspaces::of(&[Some(DefaultTab::Flight), Some(DefaultTab::Battery), None]);
        workspaces.open_tab(0);
        let mut state = Bar::default();
        // The width of the first tab, the open one, then where the button of a tab is
        let font = theme::medium(13.0);
        let width = |name: &str| {
            let mut size = 0.0;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let galley =
                    ui.painter()
                        .layout_no_wrap(name.to_owned(), font.clone(), Color32::WHITE);
                size = TAB_PAD + TAB_ICON + TAB_ICON_GAP + TAB_END + galley.size().x;
            });
            output.textures_delta.clear();
            size
        };
        let button = TAB_CLOSE_PAD + TAB_CLOSE / 2.0;
        let flight = width("Flight") - button;
        let battery = width("Flight") + 3.0 + width("Battery") - button;
        let mut click = |workspaces: &mut Workspaces, x: f32| {
            let at = egui::pos2(x, 14.0);
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let moved = vec![egui::Event::PointerMoved(at)];
            for events in [moved, vec![], vec![press(true)], vec![press(false)]] {
                let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 100.0));
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    ui.horizontal(|ui| bar(ui, workspaces, &mut state, 700.0));
                });
                output.textures_delta.clear();
            }
        };
        click(&mut workspaces, battery);
        assert_eq!(names(&workspaces), ["Flight", "Tab"]);
        assert_eq!(workspaces.current().active, 0);
        click(&mut workspaces, flight);
        assert_eq!(names(&workspaces), ["Tab"]);
    }

    #[test]
    fn a_dragged_tab_takes_the_place_of_those_it_covers() {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &Palettes::default(), Theme::Dark);
        let mut workspaces =
            Workspaces::of(&[Some(DefaultTab::Flight), Some(DefaultTab::Battery), None]);
        let mut time = 0.0;
        let mut state = Bar::default();
        let mut frame = |workspaces: &mut Workspaces, events: Vec<egui::Event>| {
            time += 0.05;
            let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 100.0));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                ui.horizontal(|ui| bar(ui, workspaces, &mut state, 700.0));
            });
            output.textures_delta.clear();
        };
        let at = |x: f32| egui::pos2(x, 12.0);
        let button = |x: f32, pressed: bool| egui::Event::PointerButton {
            pos: at(x),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut workspaces, vec![egui::Event::PointerMoved(at(30.0))]);
        frame(&mut workspaces, vec![]);
        frame(&mut workspaces, vec![button(30.0, true)]);
        for x in [45.0, 60.0] {
            frame(&mut workspaces, vec![egui::Event::PointerMoved(at(x))]);
        }
        // It opens, and stays until it covers the middle of the next one
        assert_eq!(names(&workspaces), ["Flight", "Battery", "Tab"]);
        assert_eq!(workspaces.current().active, 0);
        for x in [100.0, 130.0, 130.0] {
            frame(&mut workspaces, vec![egui::Event::PointerMoved(at(x))]);
        }
        assert_eq!(names(&workspaces), ["Battery", "Flight", "Tab"]);
        for x in [400.0, 400.0] {
            frame(&mut workspaces, vec![egui::Event::PointerMoved(at(x))]);
        }
        assert_eq!(names(&workspaces), ["Battery", "Tab", "Flight"]);
        for x in [5.0, 5.0] {
            frame(&mut workspaces, vec![egui::Event::PointerMoved(at(x))]);
        }
        assert_eq!(names(&workspaces), ["Flight", "Battery", "Tab"]);
        frame(&mut workspaces, vec![button(5.0, false)]);
        frame(&mut workspaces, vec![]);
        assert_eq!(names(&workspaces), ["Flight", "Battery", "Tab"]);
        assert_eq!(workspaces.current().active, 0);
    }

    #[test]
    fn a_name_stays_at_its_place_while_it_is_edited() {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &Palettes::default(), Theme::Dark);
        let mut workspaces = Workspaces::of(&[Some(DefaultTab::Battery), Some(DefaultTab::Flight)]);
        let place = |workspaces: &mut Workspaces, state: &mut Bar| {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 100.0));
            let mut found = None;
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    ui.horizontal(|ui| bar(ui, workspaces, state, 700.0));
                });
                output.textures_delta.clear();
                found = output
                    .shapes
                    .iter()
                    .find_map(|clipped| match &clipped.shape {
                        egui::Shape::Text(text) if text.galley.text() == "Flight" => {
                            Some(text.galley.rows[0].pos + text.pos.to_vec2())
                        }
                        _ => None,
                    });
            }
            found.unwrap()
        };
        let mut state = Bar::default();
        let read = place(&mut workspaces, &mut state);
        state.renaming = Some((workspaces.current().tabs[1].id(), "Flight".to_owned()));
        let edited = place(&mut workspaces, &mut state);
        assert!((read - edited).length() < 0.6, "{read} {edited}");
    }

    #[test]
    fn an_icon_chosen_is_kept() {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &Palettes::default(), Theme::Dark);
        let mut workspaces = Workspaces::of(&[Some(DefaultTab::Battery), Some(DefaultTab::Flight)]);
        let mut time = 0.0;
        let mut state = Bar::default();
        let mut frame = |workspaces: &mut Workspaces, state: &mut Bar, events: Vec<egui::Event>| {
            time += 0.05;
            let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 500.0));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                ui.horizontal(|ui| bar(ui, workspaces, state, 700.0));
            });
            output.textures_delta.clear();
        };
        // The first icon of the last row, clicked
        state.choosing = Some(workspaces.current().tabs[0].id());
        for _ in 0..3 {
            frame(&mut workspaces, &mut state, vec![]);
        }
        let layer = ctx.memory(|m| m.areas().visible_layer_ids());
        let area = layer.iter().find(|l| l.order == egui::Order::Foreground);
        let rect = ctx.memory(|m| m.area_rect(area.unwrap().id)).unwrap();
        let at = rect.left_bottom() + Vec2::new(3.0 + 14.0, -3.0 - 14.0);
        frame(
            &mut workspaces,
            &mut state,
            vec![egui::Event::PointerMoved(at)],
        );
        for pressed in [true, false] {
            let button = egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(&mut workspaces, &mut state, vec![button]);
        }
        assert_eq!(
            workspaces.current().tabs[0].icon.as_deref(),
            Some("gamepad-2")
        );
        assert!(state.choosing.is_none());

        // Copied with the tab, and left by a reset
        workspaces.duplicate_tab(0);
        workspaces.reset_tab(0);
        let icon = |tab: usize| workspaces.current().tabs[tab].icon.as_deref();
        assert_eq!((icon(0), icon(1)), (None, Some("gamepad-2")));
    }

    #[test]
    fn a_name_being_typed_is_left_with_its_tab_and_an_icon_with_its_workspace() {
        let mut workspaces = Workspaces::default();
        let mut state = Bar::default();
        state.follow(workspaces.current());
        let id = workspaces.current().tab().id();
        (state.renaming, state.choosing) = (Some((id, String::new())), Some(id));
        state.follow(workspaces.current());
        assert!(state.renaming.is_some());
        workspaces.open_tab(1);
        state.follow(workspaces.current());
        assert!(state.renaming.is_none() && state.choosing.is_some());
        // The copy has tabs of the same names
        workspaces.add("Mine".to_owned());
        state.follow(workspaces.current());
        assert!(state.choosing.is_none());
    }
}
