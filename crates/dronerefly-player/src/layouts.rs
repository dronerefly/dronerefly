//! The layouts: tabs of the top bar, each with its own tree of panels, made empty or from a
//! template, and saved between launches. View state of the shell, not commands of the session.

use egui::{Color32, CornerRadius, CursorIcon, Rect, Sense, Stroke, Ui, Vec2};
use egui_tiles::{Tile, TileId, Tree};
use serde::{Deserialize, Serialize};

use crate::panels::map::MapOverlays;
use crate::panels::{self, Node, Pane, Template, View, ViewId};
use crate::theme;
use crate::ui::icons::{self, Icon};
use crate::ui::library;
use crate::ui::widgets;

/// The version of what is saved: another one starts again from the default layouts
const VERSION: u32 = 2;

/// A tab of the top bar and its panels
#[derive(Clone, Serialize, Deserialize)]
pub struct Layout {
    id: u64,
    pub name: String,
    /// The template it was made from, for Reset
    pub template: Option<Template>,
    /// The icon the user chose in the library, in the place of its template's
    #[serde(default)]
    icon: Option<String>,
    pub tree: Tree<View>,
    /// The group of tabs shown alone
    #[serde(default)]
    pub maximized: Option<TileId>,
    /// What a map added to it shows: as the last one changed in it
    #[serde(default)]
    pub map: MapOverlays,
}

impl Layout {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn views(&self) -> impl Iterator<Item = &View> {
        self.tree.tiles.tiles().filter_map(|tile| match tile {
            Tile::Pane(view) => Some(view),
            Tile::Container(_) => None,
        })
    }

    pub fn views_mut(&mut self) -> impl Iterator<Item = &mut View> {
        self.tree.tiles.tiles_mut().filter_map(|tile| match tile {
            Tile::Pane(view) => Some(view),
            Tile::Container(_) => None,
        })
    }

    /// Its maps and what they show, always in the same order
    pub fn maps(&self) -> Vec<(ViewId, MapOverlays)> {
        let mut maps: Vec<_> = self
            .views()
            .filter(|view| view.pane == Pane::Map)
            .map(|view| (view.id(), view.map.unwrap_or(self.map)))
            .collect();
        maps.sort_by_key(|(id, _)| *id);
        maps
    }

    /// Changes what its maps show, and those added later
    pub fn change_maps(&mut self, change: impl Fn(&mut MapOverlays)) {
        change(&mut self.map);
        self.views_mut()
            .filter_map(|view| view.map.as_mut())
            .for_each(change);
    }

    /// Paints its icon: the one chosen, else its template's
    fn paint_icon(&self, painter: &egui::Painter, rect: Rect, color: Color32) {
        match self.icon.as_deref().and_then(library::by_name) {
            Some(icon) => icon.paint(painter, rect, color),
            None => {
                let icon = self.template.map_or(Icon::Layout, Template::icon);
                icons::paint(painter, rect, icon, color);
            }
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Layouts {
    version: u32,
    pub tabs: Vec<Layout>,
    pub active: usize,
    next_id: u64,
    /// The layout being renamed, and its new name
    #[serde(skip)]
    renaming: Option<(usize, String)>,
    /// The layout whose icon is being chosen, by its id
    #[serde(skip)]
    choosing: Option<u64>,
}

impl Default for Layouts {
    /// Every template, the first one open
    fn default() -> Self {
        let mut layouts = Layouts::of(&Template::ALL.map(Some));
        layouts.active = 0;
        layouts
    }
}

/// A layout as a host gives it: a template, its own panels, or its panels with the template to
/// reset them to. Named after its template, or `Layout`, without a name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutSpec {
    pub name: Option<String>,
    pub template: Option<Template>,
    pub panels: Option<Node>,
    /// What its map shows: its template's, or everything in 2D, without
    pub map: Option<MapOverlays>,
}

impl LayoutSpec {
    pub fn template(template: Template) -> Self {
        LayoutSpec {
            template: Some(template),
            ..LayoutSpec::default()
        }
    }
}

impl Layouts {
    fn none() -> Self {
        Layouts {
            version: VERSION,
            tabs: Vec::new(),
            active: 0,
            next_id: 0,
            renaming: None,
            choosing: None,
        }
    }

    /// Layouts from templates, `None` for an empty one; the last one open
    pub fn of(templates: &[Option<Template>]) -> Self {
        let mut layouts = Layouts::none();
        for &template in templates {
            layouts.add(template);
        }
        layouts
    }

    /// The layouts a host gives, the first one open; the default ones without any
    pub fn from_specs(specs: &[LayoutSpec]) -> Self {
        if specs.is_empty() {
            return Layouts::default();
        }
        let mut layouts = Layouts::none();
        for spec in specs {
            layouts.add_spec(spec);
        }
        layouts.active = 0;
        layouts
    }

    /// What was saved, unless it is of another version or holds nothing
    pub fn loaded(self) -> Option<Self> {
        if self.version != VERSION || self.tabs.is_empty() {
            return None;
        }
        let active = self.active.min(self.tabs.len() - 1);
        Some(Layouts { active, ..self })
    }

    pub fn active_mut(&mut self) -> &mut Layout {
        &mut self.tabs[self.active]
    }

    pub fn active(&self) -> &Layout {
        &self.tabs[self.active]
    }

    /// The names of the layouts other than the open one, with their index
    pub fn others(&self) -> Vec<(usize, String)> {
        self.tabs
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != self.active)
            .map(|(index, layout)| (index, layout.name.clone()))
            .collect()
    }

    fn tree_id(id: u64) -> egui::Id {
        egui::Id::unique(("layout", id))
    }

    fn take_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Adds a layout after the others and opens it
    pub fn add(&mut self, template: Option<Template>) {
        self.add_spec(&LayoutSpec {
            template,
            ..LayoutSpec::default()
        });
    }

    /// Adds a layout after the others and opens it
    pub fn add_spec(&mut self, spec: &LayoutSpec) {
        let id = self.take_id();
        let tree_id = Layouts::tree_id(id);
        let base = match (&spec.name, spec.template) {
            (Some(name), _) => name.as_str(),
            (None, Some(template)) => template.title(),
            (None, None) => "Layout",
        };
        let tree = match (&spec.panels, spec.template) {
            (Some(panels), _) => panels.tree(tree_id),
            (None, Some(template)) => template.tree(tree_id),
            (None, None) => Tree::empty(tree_id),
        };
        let layout = Layout {
            id,
            name: self.unique_name(base),
            template: spec.template,
            icon: None,
            tree,
            maximized: None,
            map: spec
                .map
                .or(spec.template.map(Template::map))
                .unwrap_or_default(),
        };
        self.tabs.push(layout);
        self.active = self.tabs.len() - 1;
    }

    /// A copy right after it, opened
    fn duplicate(&mut self, index: usize) {
        let id = self.take_id();
        let source = &self.tabs[index];
        let tree = match source.tree.root {
            Some(root) => Tree::new(Layouts::tree_id(id), root, source.tree.tiles.clone()),
            None => Tree::empty(Layouts::tree_id(id)),
        };
        let mut layout = Layout {
            id,
            name: self.unique_name(&source.name),
            template: source.template,
            icon: source.icon.clone(),
            tree,
            maximized: source.maximized,
            map: source.map,
        };
        // Copies, not the same views
        layout.views_mut().for_each(View::renew);
        self.tabs.insert(index + 1, layout);
        self.active = index + 1;
    }

    /// Back to its template, but for its name
    fn reset(&mut self, index: usize) {
        let layout = &mut self.tabs[index];
        if let Some(template) = layout.template {
            layout.tree = template.tree(Layouts::tree_id(layout.id));
            layout.maximized = None;
            layout.map = template.map();
            layout.icon = None;
        }
    }

    /// Removes a layout, unless it is the last one. Returns it, to undo.
    fn remove(&mut self, index: usize) -> Option<Removed> {
        if self.tabs.len() < 2 {
            return None;
        }
        let layout = self.tabs.remove(index);
        if self.active > index || self.active == self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        Some(Removed {
            index,
            layout: Box::new(layout),
        })
    }

    /// Puts back a removed layout, and opens it
    pub fn restore(&mut self, removed: Removed) {
        let index = removed.index.min(self.tabs.len());
        self.tabs.insert(index, *removed.layout);
        self.active = index;
    }

    /// Moves a layout to another place, keeping the open one open
    fn reorder(&mut self, from: usize, to: usize) {
        if from == to {
            return;
        }
        let active = self.tabs[self.active].id;
        let layout = self.tabs.remove(from);
        self.tabs.insert(to.min(self.tabs.len()), layout);
        self.active = self.tabs.iter().position(|l| l.id == active).unwrap_or(0);
    }

    /// Moves a panel of the open layout to another one
    pub fn move_pane(&mut self, tile: TileId, to: usize) {
        if to == self.active || to >= self.tabs.len() {
            return;
        }
        let tree = &mut self.tabs[self.active].tree;
        let Some(view) = tree.tiles.get_pane(&tile).cloned() else {
            return;
        };
        tree.remove_recursively(tile);
        // A panel added beside a group shown alone would show beside it only
        let target = &mut self.tabs[to];
        if target.maximized.take().is_some() {
            panels::restore(&mut target.tree);
        }
        let target = &mut target.tree;
        if panels::panes(target).contains(&view.pane) {
            panels::show_pane(target, view.pane);
        } else {
            panels::add_pane(target, None, view);
        }
    }

    /// `base`, or `base 2`, `base 3`… if a layout has that name
    fn unique_name(&self, base: &str) -> String {
        let taken = |name: &str| self.tabs.iter().any(|l| l.name == name);
        if !taken(base) {
            return base.to_owned();
        }
        (2..)
            .map(|n| format!("{base} {n}"))
            .find(|name| !taken(name))
            .unwrap_or_else(|| base.to_owned())
    }

    /// Opens the layout at `index`, if there is one
    pub fn open(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = index;
            self.renaming = None;
        }
    }
}

/// A layout removed, kept to undo
pub struct Removed {
    index: usize,
    layout: Box<Layout>,
}

impl Removed {
    pub fn name(&self) -> &str {
        &self.layout.name
    }
}

/// What the user asked for in the bar, applied once it is drawn
enum Action {
    Open(usize),
    Rename(usize),
    ChooseIcon(usize),
    SetIcon(usize, Option<&'static str>),
    Duplicate(usize),
    Reset(usize),
    Remove(usize),
    Reorder(usize, usize),
    Add(Option<Template>),
}

/// The height of the bar the tabs are in: a browser's
pub const BAR_HEIGHT: f32 = 40.0;
/// The height of a tab, which floats in the bar
const TAB_HEIGHT: f32 = 32.0;
/// Room on each side of a tab's icon and name
const TAB_PAD: f32 = 12.0;
/// The icon of a tab, and the space after it
const TAB_ICON: f32 = 14.0;
const TAB_ICON_GAP: f32 = 6.0;
const TAB_RADIUS: CornerRadius = CornerRadius::same(8);
/// The close button of the open tab, and the space on its right. Every tab keeps its room: none
/// moves when another one opens.
const TAB_CLOSE: f32 = 16.0;
const TAB_CLOSE_PAD: f32 = 8.0;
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

/// The widths of the tabs as `fit` gives them, with the `open` one wide enough for its close button
fn fit_open(natural: &[f32], room: f32, min: f32, open: usize, open_min: f32) -> Vec<f32> {
    let widths = fit(natural, room, min);
    if widths.get(open).is_none_or(|width| *width >= open_min) {
        return widths;
    }
    let mut others = natural.to_vec();
    others.remove(open);
    let mut widths = fit(&others, room - open_min, min);
    widths.insert(open, open_min);
    widths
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

/// The tabs of the layouts, which float in the bar like a browser's, and the `+` that adds one,
/// in `max_width` at most: tabs that don't fit get narrower, their names cut. Not `editable`, the
/// tabs only open their layout. The `+` offers an empty layout and the `templates`. Returns the
/// layout the user removed, to undo.
pub fn bar(
    ui: &mut Ui,
    layouts: &mut Layouts,
    max_width: f32,
    editable: bool,
    templates: &[Template],
) -> Option<Removed> {
    let mut action = None;
    let mut removed = None;
    let font = theme::medium(13.0);
    const GAP: f32 = 3.0;
    let count = layouts.tabs.len();
    // The last layout stays
    let closable = editable && count > 1;
    let end = if closable {
        TAB_ICON_GAP + TAB_CLOSE + TAB_CLOSE_PAD
    } else {
        TAB_PAD
    };
    let chrome = TAB_PAD + TAB_ICON + TAB_ICON_GAP + end;
    let galleys: Vec<_> = layouts
        .tabs
        .iter()
        .map(|layout| {
            ui.painter()
                .layout_no_wrap(layout.name.clone(), font.clone(), Color32::PLACEHOLDER)
        })
        .collect();
    let natural: Vec<f32> = galleys
        .iter()
        .enumerate()
        .map(|(index, galley)| {
            let text = galley.size().x;
            match &layouts.renaming {
                Some((renaming, _)) if *renaming == index => (chrome + text).max(160.0),
                _ => chrome + text,
            }
        })
        .collect();
    // The room of the tabs: the bar's, but the add button and the gaps
    let add_room = if editable { ADD_ROOM } else { 0.0 };
    let room = max_width - add_room - GAP * natural.len().saturating_sub(1) as f32;
    let widths = fit_open(
        &natural,
        room,
        2.0 * TAB_PAD + TAB_ICON,
        layouts.active,
        TAB_PAD + TAB_ICON + end,
    );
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
    let tab_id = |layout: &Layout| scope.with(("layout", layout.id));
    let dragged = (layouts.tabs.iter()).position(|l| ui.ctx().is_being_dragged(tab_id(l)));
    let drag_id = scope.with("layout_drag");
    let mut drag: Drag = ui.data(|d| d.get_temp(drag_id)).unwrap_or_default();
    let now = ui.input(|i| i.time);
    if let Some(index) = dragged {
        if ui.ctx().drag_started_id() == Some(tab_id(&layouts.tabs[index])) {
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
            let id = tab_id(&layouts.tabs[index]).with("x");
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
        let layout = &layouts.tabs[index];
        let is_active = index == layouts.active;
        let renaming = matches!(&layouts.renaming, Some((i, _)) if *i == index);
        // The name up to the close button, or over its room in the tabs without one
        let text_left = cell.left() + TAB_PAD + TAB_ICON + TAB_ICON_GAP;
        let text_end = if is_active { end } else { TAB_PAD };
        let text_room = (cell.right() - text_end - text_left).max(0.0);
        let cut = galley.size().x > text_room + 0.5;
        let response = if renaming {
            None
        } else {
            let sense = if editable {
                Sense::click_and_drag()
            } else {
                Sense::click()
            };
            let response = ui.interact(cell, tab_id(layout), sense);
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Tab, true, is_active, &layout.name)
            });
            // A name cut to fit, whole on hover
            Some(if cut {
                response.on_hover_text(&layout.name)
            } else {
                response
            })
        };
        let hovered = response
            .as_ref()
            .is_some_and(|r| r.hovered() || r.dragged());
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
        layout.paint_icon(
            ui.painter(),
            Rect::from_center_size(
                egui::pos2(cell.left() + TAB_PAD + TAB_ICON / 2.0, cell.center().y),
                Vec2::splat(TAB_ICON),
            ),
            if is_active { theme::ink_2() } else { ink },
        );

        if renaming {
            if let Some((_, name)) = &mut layouts.renaming {
                // One row of text where the name is, in a child that leaves the bar's cursor
                // alone: the tabs after it and the add button keep their places
                let height = ui.fonts_mut(|fonts| fonts.row_height(&font));
                let field = Rect::from_min_max(
                    egui::pos2(text_left - 4.0, cell.center().y - height / 2.0),
                    egui::pos2(cell.right() - TAB_PAD + 4.0, cell.center().y + height / 2.0),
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
                    layouts.renaming = None;
                } else if edit.lost_focus() {
                    let name = name.trim().to_owned();
                    if !name.is_empty() {
                        layouts.tabs[index].name = name;
                    }
                    layouts.renaming = None;
                }
            }
            continue;
        }
        let at = egui::pos2(text_left, cell.center().y - galley.size().y / 2.0);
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

        if is_active && closable {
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
                .on_hover_text("Delete");
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Delete"));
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
                action = Some(Action::Remove(index));
            }
        }
        if editable && response.double_clicked() {
            action = Some(Action::Rename(index));
        } else if response.clicked() {
            action = Some(Action::Open(index));
        }
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        if !editable {
            continue;
        }
        if layouts.choosing == Some(layout.id) {
            let mut open = true;
            let chosen = icon_picker(&response, layout, &mut open);
            if let Some(icon) = chosen {
                action = Some(Action::SetIcon(index, icon));
            }
            if chosen.is_some() || !open {
                layouts.choosing = None;
            }
        }
        widgets::context_menu(&response, 180.0, |ui| {
            let row = |ui: &mut Ui, label: &str| widgets::menu_row(ui, None, label, None, false);
            if row(ui, "Rename").clicked() {
                action = Some(Action::Rename(index));
            }
            if row(ui, "Change icon…").clicked() {
                action = Some(Action::ChooseIcon(index));
            }
            if row(ui, "Duplicate").clicked() {
                action = Some(Action::Duplicate(index));
            }
            if let Some(template) = layout.template {
                if row(ui, &format!("Reset to {}", template.title())).clicked() {
                    action = Some(Action::Reset(index));
                }
            }
            widgets::menu_separator(ui);
            if ui
                .add_enabled_ui(count > 1, |ui| row(ui, "Delete"))
                .inner
                .clicked()
            {
                action = Some(Action::Remove(index));
            }
            if action.is_some() {
                ui.close();
            }
        });
    }

    // A line after each tab, but beside those with a ground; after the last, before the add button
    for (index, cell) in drawn.iter().enumerate() {
        let next = filled.get(index + 1).copied();
        if filled[index] || next.unwrap_or(!editable) {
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

    if editable {
        ui.add_space(ADD_GAP);
        let add = widgets::compact_icon_button(
            ui,
            Icon::Add,
            &crate::shortcuts::shortcut_tip(
                ui.ctx(),
                "Add a layout",
                &crate::shortcuts::NEW_LAYOUT,
            ),
        );
        egui::Popup::menu(&add)
            .gap(2.0)
            .width(260.0)
            .align(egui::RectAlign::BOTTOM_START)
            .frame(widgets::popup_frame())
            .show(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                if widgets::menu_row(
                    ui,
                    Some(Icon::Layout),
                    "Empty layout",
                    Some("Add the panels yourself"),
                    false,
                )
                .clicked()
                {
                    action = Some(Action::Add(None));
                }
                if !templates.is_empty() {
                    ui.add_space(4.0);
                    widgets::menu_heading(ui, "Templates");
                }
                for &template in templates {
                    if widgets::menu_row(
                        ui,
                        Some(template.icon()),
                        template.title(),
                        Some(template.detail()),
                        false,
                    )
                    .clicked()
                    {
                        action = Some(Action::Add(Some(template)));
                    }
                }
                if action.is_some() {
                    ui.close();
                }
            });
    }

    match action {
        Some(Action::Open(index)) => layouts.open(index),
        Some(Action::Rename(index)) => {
            layouts.renaming = Some((index, layouts.tabs[index].name.clone()));
        }
        // Shown from the next frame: the click that asked for it would close it
        Some(Action::ChooseIcon(index)) => {
            layouts.choosing = Some(layouts.tabs[index].id);
            ui.ctx().request_repaint();
        }
        Some(Action::SetIcon(index, icon)) => {
            layouts.tabs[index].icon = icon.map(str::to_owned);
        }
        Some(Action::Duplicate(index)) => layouts.duplicate(index),
        Some(Action::Reset(index)) => layouts.reset(index),
        Some(Action::Remove(index)) => removed = layouts.remove(index),
        Some(Action::Reorder(from, to)) => layouts.reorder(from, to),
        Some(Action::Add(template)) => layouts.add(template),
        None => {}
    }
    removed
}

/// The icons of the library under a tab. Returns the one chosen,
/// `Some(None)` for the template's; `open` turns false when the user leaves.
fn icon_picker(
    tab: &egui::Response,
    layout: &Layout,
    open: &mut bool,
) -> Option<Option<&'static str>> {
    const COLUMNS: usize = 6;
    const CELL: f32 = 28.0;
    const ICON: f32 = 16.0;
    let mut chosen = None;
    egui::Popup::from_response(tab)
        .id(tab.id.with("icons"))
        .open_bool(open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .gap(4.0)
        .align(egui::RectAlign::BOTTOM_START)
        .frame(widgets::popup_frame())
        .show(|ui| {
            let width = COLUMNS as f32 * CELL;
            ui.set_width(width);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let rows = library::all().len().div_ceil(COLUMNS);
            let size = Vec2::new(width, rows as f32 * CELL);
            let (grid, _) = ui.allocate_exact_size(size, Sense::hover());
            for (i, icon) in library::all().iter().enumerate() {
                let place = Vec2::new((i % COLUMNS) as f32, (i / COLUMNS) as f32) * CELL;
                let cell = Rect::from_min_size(grid.min + place, Vec2::splat(CELL));
                let selected = layout.icon.as_deref() == Some(icon.name);
                let title = icon.title();
                let response = ui.interact(cell, tab.id.with(icon.name), Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, selected, &title)
                });
                let ground = if response.hovered() {
                    Some(theme::wash_hover())
                } else {
                    selected.then(theme::wash_selected)
                };
                if let Some(ground) = ground {
                    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
                    ui.painter().rect_filled(cell.shrink(1.0), radius, ground);
                }
                let ink = if selected || response.hovered() {
                    theme::ink()
                } else {
                    theme::ink_2()
                };
                let rect = Rect::from_center_size(cell.center(), Vec2::splat(ICON));
                icon.paint(ui.painter(), rect, ink);
                if response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(title)
                    .clicked()
                {
                    chosen = Some(Some(icon.name));
                }
            }
            if layout.icon.is_some() {
                widgets::menu_separator(ui);
                let default = layout.template.map_or(Icon::Layout, Template::icon);
                if widgets::menu_row(ui, Some(default), "Default icon", None, false).clicked() {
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

    fn names(layouts: &Layouts) -> Vec<&str> {
        layouts.tabs.iter().map(|l| l.name.as_str()).collect()
    }

    #[test]
    fn names_are_unique() {
        let layouts = Layouts::of(&[Some(Template::Flight), Some(Template::Flight), None, None]);
        assert_eq!(
            names(&layouts),
            ["Flight", "Flight 2", "Layout", "Layout 2"]
        );
        assert_eq!(layouts.active, 3);
    }

    #[test]
    fn tabs_that_dont_fit_get_narrower() {
        assert_eq!(fit(&[50.0, 80.0], 200.0, 40.0), [50.0, 80.0]);
        assert_eq!(fit(&[50.0, 100.0, 120.0], 210.0, 40.0), [50.0, 80.0, 80.0]);
        assert_eq!(fit(&[100.0, 100.0], 20.0, 40.0), [40.0, 40.0]);
    }

    #[test]
    fn the_open_tab_keeps_its_close_button() {
        let natural = [100.0, 100.0, 100.0];
        assert_eq!(fit_open(&natural, 300.0, 34.0, 1, 51.0), natural);
        assert_eq!(fit_open(&natural, 131.0, 34.0, 1, 51.0), [40.0, 51.0, 40.0]);
    }

    #[test]
    fn the_last_layout_stays() {
        let mut layouts = Layouts::of(&[Some(Template::Flight)]);
        assert!(layouts.remove(0).is_none());
        assert_eq!(layouts.tabs.len(), 1);
    }

    #[test]
    fn removing_then_undoing_puts_it_back() {
        let mut layouts = Layouts::of(&[Some(Template::Flight), Some(Template::Battery), None]);
        layouts.open(1);
        let removed = layouts.remove(1).unwrap();
        assert_eq!(names(&layouts), ["Flight", "Layout"]);
        // The next one opens
        assert_eq!(layouts.active, 1);
        layouts.restore(removed);
        assert_eq!(names(&layouts), ["Flight", "Battery", "Layout"]);
        assert_eq!(layouts.active, 1);
    }

    #[test]
    fn reordering_keeps_the_open_layout() {
        let mut layouts = Layouts::of(&[Some(Template::Flight), Some(Template::Battery), None]);
        layouts.open(0);
        layouts.reorder(0, 2);
        assert_eq!(names(&layouts), ["Battery", "Layout", "Flight"]);
        assert_eq!(layouts.active, 2);
    }

    #[test]
    fn a_dragged_tab_takes_the_place_of_those_it_covers() {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &theme::Palettes::default(), theme::Choice::Dark);
        let mut layouts = Layouts::of(&[Some(Template::Flight), Some(Template::Battery), None]);
        let mut time = 0.0;
        let mut frame = |layouts: &mut Layouts, events: Vec<egui::Event>| {
            time += 0.05;
            let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 100.0));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                ui.horizontal(|ui| bar(ui, layouts, 700.0, true, &[]));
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
        frame(&mut layouts, vec![egui::Event::PointerMoved(at(30.0))]);
        frame(&mut layouts, vec![]);
        frame(&mut layouts, vec![button(30.0, true)]);
        for x in [45.0, 60.0] {
            frame(&mut layouts, vec![egui::Event::PointerMoved(at(x))]);
        }
        // It opens, and stays until it covers the middle of the next one
        assert_eq!(names(&layouts), ["Flight", "Battery", "Layout"]);
        assert_eq!(layouts.active, 0);
        for x in [100.0, 130.0, 130.0] {
            frame(&mut layouts, vec![egui::Event::PointerMoved(at(x))]);
        }
        assert_eq!(names(&layouts), ["Battery", "Flight", "Layout"]);
        for x in [400.0, 400.0] {
            frame(&mut layouts, vec![egui::Event::PointerMoved(at(x))]);
        }
        assert_eq!(names(&layouts), ["Battery", "Layout", "Flight"]);
        for x in [5.0, 5.0] {
            frame(&mut layouts, vec![egui::Event::PointerMoved(at(x))]);
        }
        assert_eq!(names(&layouts), ["Flight", "Battery", "Layout"]);
        frame(&mut layouts, vec![button(5.0, false)]);
        frame(&mut layouts, vec![]);
        assert_eq!(names(&layouts), ["Flight", "Battery", "Layout"]);
        assert_eq!(layouts.active, 0);
    }

    #[test]
    fn a_name_stays_at_its_place_while_it_is_edited() {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &theme::Palettes::default(), theme::Choice::Dark);
        let mut layouts = Layouts::of(&[Some(Template::Battery), Some(Template::Flight)]);
        let place = |layouts: &mut Layouts| {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 100.0));
            let mut found = None;
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    ui.horizontal(|ui| bar(ui, layouts, 700.0, true, &[]));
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
        let read = place(&mut layouts);
        layouts.renaming = Some((1, "Flight".to_owned()));
        let edited = place(&mut layouts);
        assert!((read - edited).length() < 0.6, "{read} {edited}");
    }

    #[test]
    fn an_icon_chosen_in_the_library_is_kept() {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &theme::Palettes::default(), theme::Choice::Dark);
        let mut layouts = Layouts::of(&[Some(Template::Battery), Some(Template::Flight)]);
        let mut time = 0.0;
        let mut frame = |layouts: &mut Layouts, events: Vec<egui::Event>| {
            time += 0.05;
            let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 500.0));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                ui.horizontal(|ui| bar(ui, layouts, 700.0, true, &[]));
            });
            output.textures_delta.clear();
        };
        // The first icon of the last row, clicked
        layouts.choosing = Some(layouts.tabs[0].id);
        for _ in 0..3 {
            frame(&mut layouts, vec![]);
        }
        let layer = ctx.memory(|m| m.areas().visible_layer_ids());
        let area = layer.iter().find(|l| l.order == egui::Order::Foreground);
        let rect = ctx.memory(|m| m.area_rect(area.unwrap().id)).unwrap();
        let at = rect.left_bottom() + Vec2::new(3.0 + 14.0, -3.0 - 14.0);
        frame(&mut layouts, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let button = egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(&mut layouts, vec![button]);
        }
        assert_eq!(layouts.tabs[0].icon.as_deref(), Some("camera"));
        assert!(layouts.choosing.is_none());

        // Saved, copied with the layout, and left by a reset
        let saved = serde_json::to_string(&layouts).unwrap();
        let mut layouts: Layouts = serde_json::from_str(&saved).unwrap();
        layouts.duplicate(0);
        layouts.reset(0);
        assert_eq!(layouts.tabs[0].icon, None);
        assert_eq!(layouts.tabs[1].icon.as_deref(), Some("camera"));
    }

    #[test]
    fn a_panel_moves_to_another_layout() {
        let mut layouts = Layouts::of(&[Some(Template::Flight), None]);
        layouts.open(0);
        let tile = panels::find(&layouts.tabs[0].tree, Pane::Map).unwrap();
        layouts.move_pane(tile, 1);
        assert!(!panels::panes(&layouts.tabs[0].tree).contains(&Pane::Map));
        assert_eq!(panels::panes(&layouts.tabs[1].tree), [Pane::Map]);
    }

    #[test]
    fn a_copy_of_a_layout_has_views_of_its_own_with_the_same_options() {
        let mut layouts = Layouts::of(&[Some(Template::Flight)]);
        let map = MapOverlays {
            legend: false,
            ..MapOverlays::default()
        };
        for view in layouts.tabs[0].views_mut() {
            view.settle(map, &Default::default(), &Default::default());
        }
        layouts.duplicate(0);
        let [of, copy] = [0, 1].map(|tab| layouts.tabs[tab].maps()[0]);
        assert_ne!(of.0, copy.0);
        assert_eq!((of.1, copy.1), (map, map));
    }

    #[test]
    fn layouts_survive_a_round_trip_and_unknown_panels_are_dropped() {
        let layouts = Layouts::of(&[Some(Template::Flight), Some(Template::Battery)]);
        let json = serde_json::to_string(&layouts).unwrap();
        assert!(json.contains("\"chart_states\""));
        let back: Layouts = serde_json::from_str(&json).unwrap();
        let back = back.loaded().unwrap();
        assert_eq!(names(&back), ["Flight", "Battery"]);
        assert_eq!(back.active, 1);

        let json = json.replace("\"events\"", "\"from_the_future\"");
        let back: Layouts = serde_json::from_str(&json).unwrap();
        assert!(panels::panes(&back.tabs[0].tree)
            .iter()
            .all(|p| *p != Pane::Events));
    }

    #[test]
    fn a_group_shows_alone_then_among_the_others() {
        let mut layouts = Layouts::of(&[Some(Template::Flight)]);
        let tree = &mut layouts.tabs[0].tree;
        // Each panel in its group of tabs, as once drawn
        tree.simplify(&egui_tiles::SimplificationOptions {
            all_panes_must_have_tabs: true,
            ..Default::default()
        });
        let map = panels::find(tree, Pane::Map).unwrap();
        let group = tree.tiles.parent_of(map).unwrap();
        let details = panels::find(tree, Pane::Details).unwrap();
        panels::maximize(tree, group);
        assert!(tree.tiles.is_visible(group) && tree.tiles.is_visible(map));
        let hidden = |tree: &Tree<View>, tile| {
            std::iter::successors(Some(tile), |&t| tree.tiles.parent_of(t))
                .any(|t| !tree.tiles.is_visible(t))
        };
        assert!(hidden(tree, details));
        assert!(!hidden(tree, map));
        panels::restore(tree);
        assert!(!hidden(tree, details));
    }

    #[test]
    fn a_layouts_map_is_its_templates_or_the_hosts_and_reset_brings_back_the_template() {
        let specs: Vec<LayoutSpec> = serde_json::from_str(
            r#"[{"template": "trajectory"}, {"template": "data", "map": {"three_d": true}}, {}]"#,
        )
        .unwrap();
        let mut layouts = Layouts::from_specs(&specs);
        assert!(!layouts.tabs[0].map.sticks && layouts.tabs[0].map.telemetry);
        // What the host leaves out is on
        assert!(layouts.tabs[1].map.three_d && layouts.tabs[1].map.telemetry);
        assert_eq!(layouts.tabs[2].map, MapOverlays::default());
        layouts.reset(1);
        assert_eq!(layouts.tabs[1].map, Template::Data.map());
    }

    #[test]
    fn another_version_starts_again() {
        let mut layouts = Layouts::of(&[None, None]);
        layouts.version = VERSION + 1;
        assert!(layouts.loaded().is_none());
    }

    #[test]
    fn a_host_gives_templates_and_its_own_panels() {
        let specs: Vec<LayoutSpec> = serde_json::from_str(
            r#"[
                {"template": "battery"},
                {"name": "Mine", "panels": {"row": ["map", {"tabs": ["chart_height", "nope"]}], "shares": [2, 1]}},
                {"panels": "attitude"}
            ]"#,
        )
        .unwrap();
        let layouts = Layouts::from_specs(&specs);
        assert_eq!(names(&layouts), ["Battery", "Mine", "Layout"]);
        assert_eq!(layouts.active, 0);
        // The unknown panel left out, in no order
        let mine = panels::panes(&layouts.tabs[1].tree);
        assert_eq!(mine.len(), 2);
        assert!(mine.contains(&Pane::Map));
        assert!(mine.contains(&Pane::Chart(panels::charts::Chart::Height)));
        assert_eq!(panels::panes(&layouts.tabs[2].tree), [Pane::Attitude]);
    }

    #[test]
    fn every_panel_of_the_catalog_is_in_a_default_layout() {
        let placed: Vec<Pane> = Template::ALL
            .iter()
            .flat_map(|template| panels::panes(&template.tree(egui::Id::unique("layout"))))
            .collect();
        for (_, group) in panels::CATALOG {
            for pane in group {
                assert!(placed.contains(pane), "{} is in no layout", pane.title());
            }
        }
    }

    #[test]
    fn a_layout_colors_its_track_by_its_subject() {
        let layouts = Layouts::default();
        let colors = |template| {
            let layout = layouts.tabs.iter().find(|l| l.template == Some(template));
            layout.unwrap().map.colors
        };
        assert_eq!(colors(Template::Flight), panels::map::ColorBy::Speed);
        assert_eq!(colors(Template::Trajectory), panels::map::ColorBy::Height);
        assert_eq!(colors(Template::Sensors), panels::map::ColorBy::Signal);
        // A host's own choice, by its name
        let specs: Vec<LayoutSpec> =
            serde_json::from_str(r#"[{"template": "flight", "map": {"colors": "battery"}}]"#)
                .unwrap();
        let layouts = Layouts::from_specs(&specs);
        assert_eq!(layouts.tabs[0].map.colors, panels::map::ColorBy::Battery);
    }

    #[test]
    fn a_template_is_data_that_survives_a_round_trip() {
        for template in Template::ALL {
            let json = serde_json::to_string(&template.panels()).unwrap();
            let back: Node = serde_json::from_str(&json).unwrap();
            assert_eq!(back, template.panels());
        }
    }
}
