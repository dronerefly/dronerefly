//! The panels of a tab as tiles the user splits, moves and tabs, and the catalog they are added
//! from. What is in a panel is the viewer's: see [`Viewer::show`].

use dronerefly_model::{Angle, FlightLog};
use dronerefly_viewer::panels::{bar_color, charts, Pane, View, NO_DATA};
use dronerefly_viewer::theme;
use dronerefly_viewer::ui::icons::{self, Icon};
use dronerefly_viewer::ui::widgets;
use dronerefly_viewer::Viewer;
use egui::{Stroke, Ui, WidgetText};
use egui_tiles::{Behavior, LinearDir, SimplificationOptions, TabState, TileId, Tiles, UiResponse};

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
            Pane::Chart(charts::Chart::Sticks),
            Pane::Chart(charts::Chart::YawResponse),
        ],
    ),
    (
        "Sensors",
        &[
            Pane::Chart(charts::Chart::Signal),
            Pane::Chart(charts::Chart::Gps),
            Pane::Chart(charts::Chart::Rtk),
            Pane::Chart(charts::Chart::Obstacles),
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

/// The columns of a grid: two, or one when a single tile shows (the others hidden by full
/// screen)
const GRID_COLUMNS: usize = 2;

/// The panels of a tree
pub fn panes(tree: &egui_tiles::Tree<View>) -> Vec<Pane> {
    tree.tiles
        .tiles()
        .filter_map(|tile| match tile {
            egui_tiles::Tile::Pane(view) if view.pane != Pane::Unknown => Some(view.pane),
            _ => None,
        })
        .collect()
}

/// What panels a tree has, each told by `panel`, how they are put together and the shares they
/// have, but not the one open in each group: a group of one panel is its panel
pub fn arrangement(tree: &egui_tiles::Tree<View>, panel: &dyn Fn(&View) -> String) -> String {
    fn of(tiles: &Tiles<View>, tile: TileId, panel: &dyn Fn(&View) -> String) -> String {
        let children = |ids: &[TileId]| {
            let parts: Vec<String> = ids.iter().map(|&id| of(tiles, id, panel)).collect();
            parts.join(",")
        };
        match tiles.get(tile) {
            Some(egui_tiles::Tile::Pane(view)) => panel(view),
            Some(egui_tiles::Tile::Container(container)) => match container {
                egui_tiles::Container::Tabs(tabs) if tabs.children.len() == 1 => {
                    of(tiles, tabs.children[0], panel)
                }
                egui_tiles::Container::Tabs(tabs) => format!("tabs({})", children(&tabs.children)),
                egui_tiles::Container::Linear(linear) => {
                    let dir = match linear.dir {
                        egui_tiles::LinearDir::Horizontal => "row",
                        egui_tiles::LinearDir::Vertical => "column",
                    };
                    let total: f32 = linear.children.iter().map(|&id| linear.shares[id]).sum();
                    let shares: Vec<String> = (linear.children.iter())
                        .map(|&id| format!("{:.3}", linear.shares[id] / total))
                        .collect();
                    format!(
                        "{dir}[{}]({})",
                        shares.join(","),
                        children(&linear.children)
                    )
                }
                egui_tiles::Container::Grid(grid) => {
                    let ids: Vec<TileId> = grid.children().copied().collect();
                    format!("grid({})", children(&ids))
                }
            },
            None => String::new(),
        }
    }
    tree.root
        .map_or(String::new(), |root| of(&tree.tiles, root, panel))
}

/// How the tiles are kept tidy: each panel in a group, whose bar has its title and its buttons
fn simplification() -> SimplificationOptions {
    SimplificationOptions {
        all_panes_must_have_tabs: true,
        ..SimplificationOptions::default()
    }
}

/// Tidies the tiles, as before they are drawn
pub fn simplify(tree: &mut egui_tiles::Tree<View>) {
    tree.simplify(&simplification());
}

/// Drops the panels this version doesn't know
pub fn drop_unknown(tree: &mut egui_tiles::Tree<View>) {
    let unknown: Vec<TileId> = (tree.tiles.iter())
        .filter(|(_, tile)| matches!(tile, egui_tiles::Tile::Pane(v) if v.pane == Pane::Unknown))
        .map(|(id, _)| *id)
        .collect();
    for id in unknown {
        tree.remove_recursively(id);
    }
}

/// Hides the panels the flight has nothing for, as `has_data` tells, and those out of the group
/// `maximized`: the others share their room, and each keeps its place. False when none shows.
pub fn show(
    tree: &mut egui_tiles::Tree<View>,
    maximized: Option<TileId>,
    mut has_data: impl FnMut(Pane) -> bool,
) -> bool {
    let ids: Vec<TileId> = tree.tiles.tile_ids().collect();
    for id in ids {
        let shown = match tree.tiles.get(id) {
            Some(egui_tiles::Tile::Pane(view)) => has_data(view.pane),
            _ => true,
        };
        tree.tiles.set_visible(id, shown);
    }
    // A group with nothing to show for this flight is not shown alone
    if let Some(group) = maximized.filter(|&group| tree.tiles.is_visible_in_layout(group)) {
        let mut child = group;
        while let Some(parent) = tree.tiles.parent_of(child) {
            let siblings: Vec<TileId> = match tree.tiles.get(parent) {
                Some(egui_tiles::Tile::Container(container)) => container
                    .children()
                    .copied()
                    .filter(|&c| c != child)
                    .collect(),
                _ => Vec::new(),
            };
            for sibling in siblings {
                tree.tiles.set_visible(sibling, false);
            }
            child = parent;
        }
    }
    tree.root
        .is_some_and(|root| tree.tiles.is_visible_in_layout(root))
}

/// The tile of a panel: of one of them when the tree has several
pub fn find(tree: &egui_tiles::Tree<View>, pane: Pane) -> Option<TileId> {
    tree.tiles.iter().find_map(|(id, tile)| {
        matches!(tile, egui_tiles::Tile::Pane(view) if view.pane == pane).then_some(*id)
    })
}

/// Where a panel is added, from the group whose `+` adds it
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    Right,
    Below,
    /// Over the group's panels, as one more tab
    Tab,
}

impl Place {
    const ALL: [Place; 3] = [Place::Right, Place::Below, Place::Tab];

    fn title(self) -> &'static str {
        match self {
            Place::Right => "Right",
            Place::Below => "Below",
            Place::Tab => "Tab",
        }
    }
}

/// Adds `view` at `place` from the group `to`
pub fn add_at(tree: &mut egui_tiles::Tree<View>, to: TileId, place: Place, view: View) {
    let dir = match place {
        Place::Right => LinearDir::Horizontal,
        Place::Below => LinearDir::Vertical,
        Place::Tab => return add_pane(tree, Some(to), view),
    };
    let Some(group) = tree.tiles.remove(to) else {
        return add_pane(tree, None, view);
    };
    let group = tree.tiles.insert_new(group);
    let pane = tree.tiles.insert_pane(view);
    let added = tree.tiles.insert_tab_tile(vec![pane]);
    // Under the group's id, for its parent to keep it at its place with its share
    let split = egui_tiles::Linear::new(dir, vec![group, added]);
    let split = egui_tiles::Container::Linear(split);
    (tree.tiles).insert(to, egui_tiles::Tile::Container(split));
}

/// Where the panel being added goes, shown as where a dragged one does
pub struct Mark {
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

/// Adds `view` as a tab of the group `to`, else beside everything on the right
pub fn add_pane(tree: &mut egui_tiles::Tree<View>, to: Option<TileId>, view: View) {
    if panes(tree).is_empty() {
        *tree = egui_tiles::Tree::new_tabs(tree.id(), vec![view]);
        return;
    }
    let id = tree.tiles.insert_pane(view);
    if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs))) =
        to.and_then(|to| tree.tiles.get_mut(to))
    {
        tabs.add_child(id);
        tabs.set_active(id);
        return;
    }
    let tabs = tree.tiles.insert_tab_tile(vec![id]);
    match tree.root {
        Some(root)
            if matches!(
                tree.tiles.get(root),
                Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(linear)))
                    if linear.dir == egui_tiles::LinearDir::Horizontal
            ) =>
        {
            if let Some(egui_tiles::Tile::Container(container)) = tree.tiles.get_mut(root) {
                container.add_child(tabs);
            }
        }
        Some(root) => tree.root = Some(tree.tiles.insert_horizontal_tile(vec![root, tabs])),
        None => tree.root = Some(tabs),
    }
}

/// Shows the tab of `pane`
pub fn show_pane(tree: &mut egui_tiles::Tree<View>, pane: Pane) {
    tree.make_active(|_, tile| matches!(tile, egui_tiles::Tile::Pane(view) if view.pane == pane));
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
pub enum Edit {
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
pub struct Docking<'a> {
    pub viewer: &'a mut Viewer,
    /// The panels in this tab, checked in the catalog
    pub present: Vec<Pane>,
    /// The names of the other tabs, with their index, for Move to
    pub others: Vec<(usize, String)>,
    pub edits: &'a mut Vec<Edit>,
    /// The group shown alone
    pub maximized: Option<TileId>,
    /// Where the panel being added goes, while a list of them is open
    pub mark: Option<Mark>,
    /// The group being drawn, out of the tiles meanwhile
    pub group: Option<TileId>,
}

impl Docking<'_> {
    /// Shows where the panel being added goes as the tiles show where a dragged one does, sliding
    /// from place to place
    pub fn paint_mark(&self, ui: &Ui) {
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
        let end = response.rect.left() + MENU_WIDTH + 24.0 > ui.ctx().content_rect().right();
        let list = widgets::fitted_menu(popup, &response, end, |ui| {
            let labels = Place::ALL.map(Place::title);
            let selected = Place::ALL.iter().position(|&p| p == place).unwrap_or(0);
            ui.set_width(MENU_WIDTH);
            ui.vertical_centered(|ui| {
                if let Some(index) = widgets::segmented(ui, &labels, selected) {
                    place = Place::ALL[index];
                }
            });
            ui.add_space(4.0);
            let flight = self.viewer.session.flight().map(|f| &**f);
            if let Some(pane) = catalog_menu(ui, &self.present, flight) {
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
        simplification()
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

/// The width of the catalog as a menu
const MENU_WIDTH: f32 = 220.0;

/// The catalog as a menu, the panels already there checked, those without data in the flight
/// disabled. Returns the one chosen.
pub fn catalog_menu(ui: &mut Ui, present: &[Pane], flight: Option<&FlightLog>) -> Option<Pane> {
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
    use crate::default_tabs::DefaultTab;

    fn tree(tab: DefaultTab) -> egui_tiles::Tree<View> {
        let mut tree = tab.tree(egui::Id::unique("tab"));
        simplify(&mut tree);
        tree
    }

    /// The panels shown, or one click away in their group
    fn shown(tree: &egui_tiles::Tree<View>) -> Vec<Pane> {
        let hidden = |tile| {
            std::iter::successors(Some(tile), |&t| tree.tiles.parent_of(t))
                .any(|t| !tree.tiles.is_visible(t))
        };
        (tree.tiles.iter())
            .filter_map(|(&id, tile)| match tile {
                egui_tiles::Tile::Pane(view) if !hidden(id) => Some(view.pane),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_panels_without_data_hide_and_keep_their_place() {
        let mut tree = tree(DefaultTab::Sensors);
        let arranged = |tree: &egui_tiles::Tree<View>| arrangement(tree, &|v| v.pane.id());
        let before = arranged(&tree);
        assert!(show(&mut tree, None, |pane| pane == Pane::Map));
        assert_eq!(shown(&tree), [Pane::Map]);
        // Kept once tidied, as each frame does
        simplify(&mut tree);
        assert_eq!(arranged(&tree), before);
        assert!(!show(&mut tree, None, |_| false));
        assert!(show(&mut tree, None, |_| true));
        assert_eq!(shown(&tree).len(), panes(&tree).len());
    }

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
    fn a_panel_is_added_at_its_place_and_the_others_keep_theirs() {
        let height = Pane::Chart(charts::Chart::Height);
        let arranged = |tree: &egui_tiles::Tree<View>| arrangement(tree, &|v| v.pane.id());
        for (place, expected) in [
            (Place::Right, "(row[0.500,0.500](map,chart_height),"),
            // In the column the map is already in
            (Place::Below, "(map,chart_height,"),
            (Place::Tab, "(tabs(map,chart_height),"),
        ] {
            let mut tree = tree(DefaultTab::Flight);
            let before = arranged(&tree);
            let map = find(&tree, Pane::Map).unwrap();
            let group = tree.tiles.parent_of(map).unwrap();
            add_at(&mut tree, group, place, View::new(height));
            simplify(&mut tree);
            let after = arranged(&tree);
            assert!(after.contains(expected), "{place:?}: {after}");
            tree.remove_recursively(find(&tree, height).unwrap());
            simplify(&mut tree);
            if place != Place::Below {
                assert_eq!(arranged(&tree), before);
            }
        }
    }

    #[test]
    fn a_group_shows_alone_then_among_the_others() {
        let mut tree = tree(DefaultTab::Flight);
        let map = find(&tree, Pane::Map).unwrap();
        let group = tree.tiles.parent_of(map).unwrap();
        show(&mut tree, Some(group), |_| true);
        assert_eq!(shown(&tree), [Pane::Map]);
        // Without data for it, the others show
        show(&mut tree, Some(group), |pane| pane != Pane::Map);
        assert!(shown(&tree).contains(&Pane::Details));
        show(&mut tree, None, |_| true);
        assert_eq!(shown(&tree).len(), 4);
    }

    #[test]
    fn a_flight_without_positions_shows_the_attitude_in_place_of_the_map() {
        let mut tree = tree(DefaultTab::FlightByAttitude);
        show(&mut tree, None, |pane| pane != Pane::Map);
        let shown = shown(&tree);
        assert!(shown.contains(&Pane::Attitude) && !shown.contains(&Pane::Map));
    }
}
