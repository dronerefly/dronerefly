//! The panels of the open tab side by side, as tiles the user splits, moves, tabs and adds to, in
//! a window wide enough. What is in a panel is the viewer's: see [`Viewer::show`]; the tree they
//! are kept in is [`crate::workspaces::panel_tree`]'s.

use dronerefly_flight_views::panels::{bar_color, Pane, View};
use dronerefly_flight_views::theme;
use dronerefly_flight_views::ui::icons::{self, Icon};
use dronerefly_flight_views::ui::widgets;
use dronerefly_flight_views::Viewer;
use egui::{Rect, Stroke, Ui, WidgetText};
use egui_tiles::{Behavior, SimplificationOptions, TabState, TileId, Tiles, UiResponse};

use super::catalog;
use crate::content::Content;
use crate::workspaces::panel_tree::{self, panes, Place};

/// The panels of the open tab, or the catalog when it has none, and what the user does to them.
/// `resizing` while an edge between them is dragged: one change to undo, however long.
pub fn ui(ui: &mut Ui, content: &mut Content, resizing: &mut bool) {
    // The menus raised to hold in the window stop under the bars
    content
        .viewer
        .set_menus_below(ui.ctx(), ui.max_rect().top());
    let flight = content.viewer.session.flight().cloned();
    let mut with_data = panes(&content.workspaces.current().tab().tree);
    with_data.retain(|pane| content.has_data(*pane));
    let workspace = content.workspaces.current_mut();
    let active = workspace.active;
    let others = (workspace.tabs.iter().enumerate())
        .filter(|(index, _)| *index != active)
        .map(|(index, tab)| (index, tab.name.clone()))
        .collect();
    let tab = workspace.tab_mut();
    let map = tab.map;
    content.viewer.set_views(tab.views_mut(), map);
    // The group shown alone was closed or moved: everything shows again
    if (tab.maximized).is_some_and(|group| tab.tree.tiles.get(group).is_none()) {
        tab.maximized = None;
    }
    let present = panes(&tab.tree);
    if present.is_empty() {
        if let Some(pane) = catalog::empty_tab(ui, flight.as_deref()) {
            let before = tab.tree.clone();
            panel_tree::add_pane(&mut tab.tree, None, View::new(pane));
            content.workspaces.remember_panels(before, None);
        }
        return;
    }
    panel_tree::simplify(&mut tab.tree);
    let shows = panel_tree::show(&mut tab.tree, tab.maximized, |pane| {
        with_data.contains(&pane)
    });
    if !shows {
        let detail = "This flight has no data for the panels of this tab.";
        widgets::placeholder(ui, Icon::Panels, "Nothing to show", detail);
        return;
    }
    let arranged = |tree: &_| panel_tree::arrangement(tree, &|view: &View| view.pane.id());
    let before = (arranged(&tab.tree), tab.tree.clone(), tab.maximized);
    let mut edits = Vec::new();
    let mut docking = Docking {
        viewer: &mut content.viewer,
        present,
        others,
        edits: &mut edits,
        maximized: tab.maximized,
        mark: None,
        group: None,
    };
    let area = ui.max_rect();
    tab.tree.ui(&mut docking, ui);
    docking.paint_mark(ui);
    // The frame's edge is around its line (1 point): the tiles touch it, with no margin
    round_corners(ui, area.expand(1.0));
    // A map added to this tab shows what the last one changed in it does
    let changed = content.viewer.end_views();
    let changed = tab
        .views()
        .find(|view| changed.contains(&view.id()) && view.map.is_some());
    if let Some(map) = changed.and_then(|view| view.map) {
        tab.map = map;
    }
    let mut moved = None;
    for edit in edits {
        match edit {
            Edit::Add { to, place, pane } => {
                panel_tree::add_at(&mut tab.tree, to, place, View::new(pane));
                // Beside a group shown alone, the panel shows with it
                if place != panel_tree::Place::Tab {
                    tab.maximized = None;
                }
            }
            Edit::Show(pane) => {
                panel_tree::show_pane(&mut tab.tree, pane);
                let group = panel_tree::find(&tab.tree, pane)
                    .and_then(|tile| tab.tree.tiles.parent_of(tile));
                if group != tab.maximized {
                    tab.maximized = None;
                }
            }
            Edit::Move { tile, to } => moved = Some((tile, to)),
            Edit::Maximize(group) => tab.maximized = Some(group),
            Edit::Restore => tab.maximized = None,
        }
    }
    panel_tree::simplify(&mut tab.tree);
    let (arrangement, tree, maximized) = before;
    if arranged(&tab.tree) == arrangement {
        // The drag of an edge ends with the button
        if !ui.input(|i| i.pointer.any_down()) {
            *resizing = false;
        }
    } else if !std::mem::replace(resizing, ui.input(|i| i.pointer.any_down())) {
        content.workspaces.remember_panels(tree, maximized);
    }
    if let Some((tile, to)) = moved {
        content.workspaces.move_pane(tile, to);
    }
}

/// The tiles are square: what they draw in the corners of the rounded frame is covered with the
/// color around it, and the frame's line drawn again there
fn round_corners(ui: &Ui, frame: Rect) {
    const STEPS: usize = 16;
    let r = f32::from(theme::PANEL_RADIUS);
    let painter = ui.painter();
    let corners = [
        (frame.left_top(), egui::vec2(r, r), 180.0_f32),
        (frame.right_top(), egui::vec2(-r, r), 270.0),
        (frame.right_bottom(), egui::vec2(-r, -r), 0.0),
        (frame.left_bottom(), egui::vec2(r, -r), 90.0),
    ];
    for (corner, offset, from) in corners {
        let center = corner + offset;
        let arc = |radius: f32| -> Vec<egui::Pos2> {
            (0..=STEPS)
                .map(|i| {
                    let angle = (from + 90.0 * i as f32 / STEPS as f32).to_radians();
                    center + radius * egui::vec2(angle.cos(), angle.sin())
                })
                .collect()
        };
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(corner, theme::chrome());
        for point in arc(r) {
            mesh.colored_vertex(point, theme::chrome());
        }
        for i in 1..=STEPS as u32 {
            mesh.add_triangle(0, i, i + 1);
        }
        painter.add(mesh);
        // Opaque: drawn over the frame's own line where nothing covered it, a translucent one
        // would show twice as strong
        let line = theme::over(theme::line(), theme::bg());
        // A little along the straight edges at both ends, so that no pixel is left between
        // them and the arc
        let mut points = arc(r - 0.5);
        let tangent = |degrees: f32| {
            let angle = degrees.to_radians();
            egui::vec2(-angle.sin(), angle.cos())
        };
        let (first, last) = (points[0], points[STEPS]);
        points.insert(0, first - 1.5 * tangent(from));
        points.push(last + 1.5 * tangent(from + 90.0));
        painter.line(points, Stroke::new(1.0, line));
    }
}

/// The columns of a grid: two, or one when a single tile shows (the others hidden by full
/// screen)
const GRID_COLUMNS: usize = 2;

/// Where the panel being added goes, shown as where a dragged one does
struct Mark {
    group: TileId,
    place: Place,
    /// The group's
    rect: egui::Rect,
    /// Its last tab's, once drawn
    last_tab: Option<egui::Rect>,
}

impl Mark {
    /// The place a panel dragged there would take: half of the group, or after its last tab, as
    /// wide as it
    fn target(&self, spacing: f32) -> egui::Rect {
        match (self.place, self.last_tab) {
            (Place::Right, _) => self.rect.split_left_right_at_fraction(0.5).1,
            (Place::Below, _) => self.rect.split_top_bottom_at_fraction(0.5).1,
            (Place::Tab, Some(tab)) => {
                egui::Rect::from_min_size(tab.right_top() + egui::vec2(spacing, 0.0), tab.size())
            }
            (Place::Tab, None) => self.rect,
        }
    }
}

/// A button of a tab bar: an icon with a rounded wash on hover, or while its menu is `open`
fn bar_button(ui: &mut Ui, icon: Icon, tooltip: &str, open: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(BAR_BUTTON, ui.available_height()),
        egui::Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    let painter = ui.painter();
    let lit = open || response.hovered();
    if lit {
        painter.rect_filled(
            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(BAR_BUTTON - 2.0)),
            egui::CornerRadius::same(theme::CONTROL_RADIUS),
            theme::wash_hover(),
        );
    }
    icons::paint(
        painter,
        egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(14.0)),
        icon,
        if lit { theme::ink() } else { theme::ink_3() },
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

/// What the user did to the tiles of a tab, applied once it is drawn
enum Edit {
    /// Shows a group of panels alone
    Maximize(TileId),
    /// Shows every group again
    Restore,
    /// Adds a panel at a place from a group
    Add {
        to: TileId,
        place: Place,
        pane: Pane,
    },
    /// Shows a panel already in the tab
    Show(Pane),
    /// Moves a panel to another tab, by its index
    Move { tile: TileId, to: usize },
}

/// What draws the tiles of a tab
struct Docking<'a> {
    viewer: &'a mut Viewer,
    /// The panels in this tab, checked in the catalog
    present: Vec<Pane>,
    /// The names of the other tabs, with their index, for Move to
    others: Vec<(usize, String)>,
    edits: &'a mut Vec<Edit>,
    /// The group shown alone
    maximized: Option<TileId>,
    /// Where the panel being added goes, while a list of them is open
    mark: Option<Mark>,
    /// The group being drawn, out of the tiles meanwhile
    group: Option<TileId>,
}

impl Docking<'_> {
    /// Shows where the panel being added goes as the tiles show where a dragged one does, sliding
    /// from place to place
    fn paint_mark(&self, ui: &Ui) {
        let id = egui::Id::unique("mark of the panel added");
        let Some(mark) = &self.mark else {
            ui.data_mut(|d| d.remove::<egui::Rect>(id));
            return;
        };
        let target = mark.target(ui.spacing().item_spacing.x);
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        let from = ui.data(|d| d.get_temp(id)).unwrap_or(target);
        let t = egui::emath::exponential_smooth_factor(0.9, 0.05, dt);
        let mut rect = from.lerp_towards(&target, t);
        if rect.min.distance(target.min) + rect.max.distance(target.max) < 0.5 {
            rect = target;
        } else {
            ui.ctx().request_repaint();
        }
        ui.data_mut(|d| d.insert_temp(id, rect));
        self.paint_drag_preview(ui.visuals(), ui.painter(), Some(mark.rect), rect);
    }
}

/// The height of the tab bars of the panels
const TAB_BAR_HEIGHT: f32 = 32.0;
/// The side of a tab's close button
const CLOSE_SIZE: f32 = 14.0;
/// Between the close button and the title, or the tab's right edge
const CLOSE_MARGIN: f32 = 4.0;
/// Room on each side of a tab's centered title: the close button fits in it on the right,
/// shown on hover without moving the title
const TAB_PAD: f32 = CLOSE_SIZE + 2.0 * CLOSE_MARGIN;
/// The buttons at the right of a tab bar, side by side
const BAR_BUTTON: f32 = 22.0;
/// Room between the buttons and the bar's right edge
const BAR_BUTTONS_PAD: f32 = 5.0;

impl Behavior<View> for Docking<'_> {
    fn pane_ui(&mut self, ui: &mut Ui, _tile_id: TileId, view: &mut View) -> UiResponse {
        self.viewer.show(ui, view);
        UiResponse::None
    }

    fn tab_title_for_pane(&mut self, view: &View) -> WidgetText {
        view.title().into()
    }

    fn retain_pane(&mut self, view: &View) -> bool {
        view.pane != Pane::Unknown
    }

    fn is_tab_closable(&self, _tiles: &Tiles<View>, _tile_id: TileId) -> bool {
        true
    }

    fn tab_ui(
        &mut self,
        tiles: &mut Tiles<View>,
        ui: &mut Ui,
        id: egui::Id,
        tile_id: TileId,
        state: &TabState,
    ) -> egui::Response {
        let title = match tiles.get(tile_id) {
            Some(egui_tiles::Tile::Pane(view)) => view.title(),
            _ => String::new(),
        };
        let font = theme::body(13.0);
        let galley =
            ui.painter()
                .layout_no_wrap(title.to_owned(), font, egui::Color32::PLACEHOLDER);
        let width = TAB_PAD + galley.size().x + TAB_PAD;
        let (_, rect) = ui.allocate_space(egui::vec2(width, ui.available_height()));
        let response = ui.interact(rect, id, egui::Sense::click_and_drag());
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Tab, ui.is_enabled(), state.active, &title)
        });
        if let Some(mark) = &mut self.mark {
            if self.group == Some(mark.group) {
                mark.last_tab = Some(rect);
            }
        }
        let hovered = ui.rect_contains_pointer(rect);
        if ui.is_rect_visible(rect) && !state.is_being_dragged {
            let painter = ui.painter();
            let line = Stroke::new(1.0, theme::line());
            // The lines are translucent: none is drawn over another. A tab draws the line on
            // its right only, the one on its left is the previous tab's.
            if state.active {
                // Cut out of the strip: the color of the content, over the line below
                painter.rect_filled(rect, 0.0, theme::bg());
                painter.vline(rect.right() - 0.5, rect.y_range(), line);
            } else {
                // Above the line below
                let above = rect.top()..=rect.bottom() - 1.0;
                if hovered {
                    let wash = egui::Rect::from_x_y_ranges(
                        rect.left()..=rect.right() - 1.0,
                        above.clone(),
                    );
                    painter.rect_filled(wash, 0.0, theme::wash());
                }
                painter.vline(rect.right() - 0.5, above, line);
            }
            let ink = if state.active {
                theme::ink()
            } else if hovered {
                theme::ink_2()
            } else {
                theme::ink_3()
            };
            let at = egui::pos2(
                rect.left() + TAB_PAD,
                rect.center().y - galley.size().y / 2.0,
            );
            painter.galley(at, galley, ink);
        }
        // The close button shows while the pointer is over the tab
        let mut over_close = false;
        if state.closable && hovered && !state.is_being_dragged {
            let close = egui::Rect::from_center_size(
                egui::pos2(
                    // Midway from the title's last letter, half a point before its end, to the
                    // line on the tab's right, a point wide
                    rect.right() - (TAB_PAD + 0.5 + 1.0) / 2.0,
                    // A little lower than the bar's middle, where the small letters are
                    rect.center().y + 1.0,
                ),
                egui::Vec2::splat(CLOSE_SIZE),
            );
            let button = ui
                .interact(close, id.with("close"), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Close");
            over_close = button.hovered();
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close"));
            let painter = ui.painter();
            let color = if button.hovered() {
                painter.rect_filled(
                    close,
                    egui::CornerRadius::same(theme::CONTROL_RADIUS),
                    theme::wash_hover(),
                );
                theme::ink()
            } else {
                theme::ink_3()
            };
            // The icon's cross is half its square: 6 points
            icons::paint(painter, close.shrink(1.0), Icon::Close, color);
            if button.clicked() && self.on_tab_close(tiles, tile_id) {
                tiles.remove(tile_id);
            }
        }
        if response.clicked_by(egui::PointerButton::Middle) && state.closable {
            tiles.remove(tile_id);
        }
        // The hand of a button over the close button, not the grab of the tab
        let response = if over_close {
            response
        } else {
            response.on_hover_cursor(egui::CursorIcon::Grab)
        };
        self.on_tab_button(tiles, tile_id, response)
    }

    fn on_tab_button(
        &mut self,
        tiles: &mut Tiles<View>,
        tile_id: TileId,
        response: egui::Response,
    ) -> egui::Response {
        if !matches!(tiles.get(tile_id), Some(egui_tiles::Tile::Pane(_))) {
            return response;
        }
        widgets::context_menu(&response, 180.0, |ui| {
            if widgets::menu_row(ui, None, "Close", None, false).clicked() {
                tiles.remove(tile_id);
                ui.close();
            }
            if !self.others.is_empty() {
                widgets::menu_separator(ui);
                widgets::menu_heading(ui, "Move to");
                for (index, name) in &self.others {
                    if widgets::menu_row(ui, None, name, None, false).clicked() {
                        self.edits.push(Edit::Move {
                            tile: tile_id,
                            to: *index,
                        });
                        ui.close();
                    }
                }
            }
        });
        response
    }

    fn top_bar_right_ui(
        &mut self,
        tiles: &Tiles<View>,
        ui: &mut Ui,
        tile_id: TileId,
        _tabs: &egui_tiles::Tabs,
        _scroll_offset: &mut f32,
    ) {
        // Called before the tabs: the line below the strip, that the open tab cuts through
        self.group = Some(tile_id);
        let bar = ui.max_rect();
        let painter = ui.painter();
        painter.hline(
            bar.x_range(),
            bar.bottom() - 0.5,
            Stroke::new(1.0, theme::line()),
        );
        // The buttons, right to left, side by side: full screen, then add
        let add_id = ui.make_persistent_id(("add_panel", tile_id));
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(BAR_BUTTONS_PAD);
        let maximized = self.maximized == Some(tile_id);
        let (icon, tip) = if maximized {
            (Icon::Restore, "Show every panel")
        } else {
            (Icon::Maximize, "Show this alone")
        };
        if bar_button(ui, icon, tip, false).clicked() {
            self.edits.push(if maximized {
                Edit::Restore
            } else {
                Edit::Maximize(tile_id)
            });
        }
        let open = egui::Popup::is_id_open(ui.ctx(), add_id);
        let response = bar_button(ui, Icon::Add, "Add a panel", open);
        ui.add_space(BAR_BUTTONS_PAD);
        // The place is chosen for one panel: the next list starts on the right again
        let place_id = add_id.with("place");
        let mut place: Place = ui.data(|d| d.get_temp(place_id)).unwrap_or_default();
        // Open for a choice of place, closed by that of a panel
        let popup = egui::Popup::menu(&response)
            .id(add_id)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        // Toward the right where it fits, for the mark to show beside it
        let end =
            response.rect.left() + catalog::MENU_WIDTH + 24.0 > ui.ctx().content_rect().right();
        let list = widgets::fitted_menu(popup, &response, end, |ui| {
            let labels = Place::ALL.map(Place::title);
            let selected = Place::ALL.iter().position(|&p| p == place).unwrap_or(0);
            ui.set_width(catalog::MENU_WIDTH);
            ui.vertical_centered(|ui| {
                if let Some(index) = widgets::segmented(ui, &labels, selected) {
                    place = Place::ALL[index];
                }
            });
            ui.add_space(4.0);
            let flight = self.viewer.session.flight().map(|f| &**f);
            if let Some(pane) = catalog::menu(ui, &self.present, flight) {
                self.edits.push(if self.present.contains(&pane) {
                    Edit::Show(pane)
                } else {
                    let to = tile_id;
                    Edit::Add { to, place, pane }
                });
            }
        });
        if list.is_some() {
            self.mark = tiles.rect(tile_id).map(|rect| Mark {
                group: tile_id,
                place,
                rect,
                last_tab: None,
            });
            ui.data_mut(|d| d.insert_temp(place_id, place));
        } else {
            ui.data_mut(|d| d.remove_temp::<Place>(place_id));
        }
    }

    fn simplification_options(&self) -> SimplificationOptions {
        panel_tree::simplification()
    }

    fn grid_auto_column_count(&self, visible: usize, _rect: egui::Rect, _gap: f32) -> usize {
        visible.clamp(1, GRID_COLUMNS)
    }

    fn gap_width(&self, _style: &egui::Style) -> f32 {
        1.0
    }

    fn tab_bar_height(&self, _style: &egui::Style) -> f32 {
        TAB_BAR_HEIGHT
    }

    fn tab_bar_color(&self, _visuals: &egui::Visuals) -> egui::Color32 {
        bar_color()
    }

    fn resize_stroke(&self, ui: &Ui, resize_id: egui::Id, state: egui::HighlightState) -> Stroke {
        ui.resize_line_stroke(resize_id, state, Stroke::new(1.0, theme::line()))
    }

    fn drag_preview_color(&self, _visuals: &egui::Visuals) -> egui::Color32 {
        theme::accent().gamma_multiply(0.15)
    }
}
