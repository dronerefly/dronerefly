//! The layouts: tabs of the top bar, each with its own tree of panels, made empty or from a
//! template, and saved between launches. View state of the shell, not commands of the session.

use egui::{Color32, CornerRadius, CursorIcon, Rect, Sense, Stroke, Ui, Vec2};
use egui_tiles::{Tile, TileId, Tree};
use serde::{Deserialize, Serialize};

use dronerefly_model::{FlightLog, Profile};
use dronerefly_viewer::panels::map::MapOverlays;
#[cfg(any(test, target_os = "macos"))]
use dronerefly_viewer::panels::Pane;
use dronerefly_viewer::panels::View;
#[cfg(any(test, target_os = "macos"))]
use dronerefly_viewer::panels::ViewId;
use dronerefly_viewer::ui::icons::{self, Icon};
use dronerefly_viewer::ui::widgets;
use dronerefly_viewer::{shortcut_tip, theme};

use crate::docking;
use crate::library;
use crate::templates::Template;

/// Adds an empty layout
pub const NEW_LAYOUT: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::T);

/// The version of what is saved: another one starts again from the default layouts
const VERSION: u32 = 1;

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
    /// A template of a profile, or the user's
    #[serde(default)]
    pub owner: Owner,
    /// A template the user hid, brought back from the `+`
    #[serde(default)]
    pub hidden: bool,
}

/// Whose a layout is
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    /// One of the templates of a profile: its panels are the app's, the state of its view the
    /// user's
    Template(Profile),
    /// The user's, for the flights of a profile, or for every flight
    User(Option<Profile>),
}

impl Default for Owner {
    fn default() -> Self {
        Owner::User(None)
    }
}

impl Layout {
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
    #[cfg(any(test, target_os = "macos"))]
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
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub fn change_maps(&mut self, change: impl Fn(&mut MapOverlays)) {
        change(&mut self.map);
        self.views_mut()
            .filter_map(|view| view.map.as_mut())
            .for_each(change);
    }

    /// One of a profile's templates: its panels stay as they are
    pub fn is_template(&self) -> bool {
        matches!(self.owner, Owner::Template(_))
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
    /// The profile of the open flight: its templates and the user's layouts show
    #[serde(default = "camera_drone")]
    profile: Profile,
    /// The layout last open in each profile, by its id
    #[serde(default)]
    opened: Vec<(Profile, u64)>,
    /// The layouts of the other profiles and the templates hidden, by their ids
    #[serde(skip)]
    hidden: Vec<u64>,
    /// The templates of the profile the user hid, offered by the `+`
    #[serde(skip)]
    hidden_templates: Vec<Template>,
    /// A hidden template the `+` brings back, from the bar
    #[serde(skip)]
    unhiding: Option<Template>,
    /// The tab to open once a flight is open, by its name: for captures
    #[serde(skip)]
    pub opening: Option<String>,
    /// The flight and the profile the templates were last made for
    #[serde(skip)]
    fitted: Option<(usize, Profile)>,
}

fn camera_drone() -> Profile {
    Profile::CameraDrone
}

impl Default for Layouts {
    /// The templates of every profile, the first one of a camera drone's open
    fn default() -> Self {
        let mut layouts = Layouts::none();
        for profile in Profile::ALL {
            for &template in Template::of(profile) {
                let id = layouts.take_id();
                layouts
                    .tabs
                    .push(Layout::of_template(id, profile, template));
            }
        }
        layouts.set_profile(Profile::CameraDrone);
        layouts.active = 0;
        layouts
    }
}

impl Layout {
    /// A profile's template, as the app makes it
    fn of_template(id: u64, profile: Profile, template: Template) -> Layout {
        Layout {
            id,
            name: template.title().to_owned(),
            template: Some(template),
            icon: None,
            tree: template.tree(Layouts::tree_id(id)),
            maximized: None,
            map: template.map(),
            owner: Owner::Template(profile),
            hidden: false,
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
            profile: Profile::CameraDrone,
            opened: Vec::new(),
            hidden: Vec::new(),
            hidden_templates: Vec::new(),
            unhiding: None,
            opening: None,
            fitted: None,
        }
    }

    /// Layouts from templates, `None` for an empty one; the last one open
    #[cfg(not(target_arch = "wasm32"))]
    pub fn of(templates: &[Option<Template>]) -> Self {
        let mut layouts = Layouts::none();
        for &template in templates {
            layouts.add(template);
        }
        layouts
    }

    /// Shows the layouts of `profile`: its templates the user didn't hide and the user's layouts
    /// for it or for every flight; the one last open in it opens, else the first. A hidden
    /// template comes back where nothing else would show.
    pub fn set_profile(&mut self, profile: Profile) {
        if profile != self.profile {
            if let Some(open) = self.tabs.get(self.active).map(|l| l.id) {
                self.opened.retain(|(p, _)| *p != self.profile);
                self.opened.push((self.profile, open));
            }
            self.profile = profile;
        }
        let shows = |layout: &Layout| match layout.owner {
            Owner::Template(of) => of == profile && !layout.hidden,
            Owner::User(None) => true,
            Owner::User(Some(of)) => of == profile,
        };
        if !self.tabs.iter().any(shows) {
            for layout in &mut self.tabs {
                if layout.owner == Owner::Template(profile) {
                    layout.hidden = false;
                }
            }
        }
        self.hidden = (self.tabs.iter())
            .filter(|layout| !shows(layout))
            .map(|layout| layout.id)
            .collect();
        if self.hidden.len() == self.tabs.len() {
            self.hidden.clear();
        }
        self.hidden_templates = (self.tabs.iter())
            .filter(|l| l.owner == Owner::Template(profile) && l.hidden)
            .filter_map(|l| l.template)
            .collect();
        let open = self.tabs.get(self.active).map(|l| l.id);
        if open.is_none_or(|id| self.hidden.contains(&id)) {
            let last = (self.opened.iter())
                .find(|(p, _)| *p == profile)
                .map(|(_, id)| *id)
                .filter(|id| !self.hidden.contains(id));
            self.active = last
                .and_then(|id| self.tabs.iter().position(|l| l.id == id))
                .unwrap_or_else(|| self.shown()[0]);
        }
    }

    /// The profile shown
    pub fn profile(&self) -> Profile {
        self.profile
    }

    /// Makes the templates of the profile for `flight`, once for each flight: the panels it has
    /// nothing for leave (see [`Template::panels_for`]), the views that stay keep their options,
    /// and a template already so keeps the shares the user gave it
    pub fn fit_to(&mut self, flight: Option<&std::sync::Arc<FlightLog>>) {
        let key = (
            flight.map_or(0, |f| std::sync::Arc::as_ptr(f) as usize),
            self.profile,
        );
        if self.fitted == Some(key) {
            return;
        }
        self.fitted = Some(key);
        let owner = Owner::Template(self.profile);
        for layout in self.tabs.iter_mut().filter(|l| l.owner == owner) {
            let Some(template) = layout.template else {
                continue;
            };
            let node = template.panels_for(flight.map(|f| &**f));
            if docking::structure(&layout.tree) == node.structure() {
                continue;
            }
            // Each panel keeps what the one of its kind showed, in the order of the tree: of two
            // of a kind, the first the first's and the second the second's
            let mut was: Vec<View> = (docking::panes_in_order(&layout.tree).into_iter())
                .filter_map(|id| match layout.tree.tiles.get(id) {
                    Some(Tile::Pane(view)) => Some(view.clone()),
                    _ => None,
                })
                .collect();
            let mut tree = node.tree(Layouts::tree_id(layout.id));
            for id in docking::panes_in_order(&tree) {
                if let Some(Tile::Pane(view)) = tree.tiles.get_mut(id) {
                    if let Some(k) = was.iter().position(|old| old.pane == view.pane) {
                        *view = was.remove(k);
                    }
                }
            }
            layout.tree = tree;
            layout.maximized = None;
        }
    }

    /// The indices of the layouts shown, in order
    pub fn shown(&self) -> Vec<usize> {
        (0..self.tabs.len())
            .filter(|&index| !self.hidden.contains(&self.tabs[index].id))
            .collect()
    }

    /// Runs `f` on the layouts shown alone, then puts the hidden ones back where they were:
    /// after the layout before them
    pub fn with_shown<R>(&mut self, f: impl FnOnce(&mut Layouts) -> R) -> R {
        if self.hidden.is_empty() {
            return f(self);
        }
        let active = self.tabs[self.active].id;
        let mut put_aside = Vec::new();
        let mut before = None;
        let mut kept = Vec::new();
        for (index, layout) in std::mem::take(&mut self.tabs).into_iter().enumerate() {
            let id = layout.id;
            if self.hidden.contains(&id) {
                put_aside.push((before, index, layout));
            } else {
                kept.push(layout);
            }
            before = Some(id);
        }
        self.tabs = kept;
        self.active = self.tabs.iter().position(|l| l.id == active).unwrap_or(0);
        let result = f(self);
        let active = self.tabs.get(self.active).map(|l| l.id);
        for (before, index, layout) in put_aside {
            let at = match before {
                Some(before) => self.tabs.iter().position(|l| l.id == before).map(|i| i + 1),
                None => Some(0),
            };
            let at = at.unwrap_or(index).min(self.tabs.len());
            self.tabs.insert(at, layout);
        }
        self.active = (self.tabs.iter())
            .position(|l| Some(l.id) == active)
            .unwrap_or(0);
        if let Some(template) = self.unhiding.take() {
            let owner = Owner::Template(self.profile);
            let found =
                (self.tabs.iter()).position(|l| l.owner == owner && l.template == Some(template));
            if let Some(index) = found {
                self.tabs[index].hidden = false;
                self.set_profile(self.profile);
                self.open(index);
            }
        }
        result
    }

    /// What was saved, unless it is of another version or holds nothing; with the templates
    /// a profile has gained since, each after the one before it. A template is hidden, never
    /// removed: one that isn't there is new. Layouts made without the templates stay so.
    pub fn loaded(self) -> Option<Self> {
        if self.version != VERSION || self.tabs.is_empty() {
            return None;
        }
        let active = self.active.min(self.tabs.len() - 1);
        let mut layouts = Layouts { active, ..self };
        let open = layouts.tabs[active].id;
        for profile in Profile::ALL {
            if !(layouts.tabs.iter()).any(|l| l.owner == Owner::Template(profile)) {
                continue;
            }
            let mut after: Option<usize> = None;
            for &template in Template::of(profile) {
                let owner = Owner::Template(profile);
                let found = (layouts.tabs.iter())
                    .position(|l| l.owner == owner && l.template == Some(template));
                after = Some(match found {
                    Some(index) => index,
                    None => {
                        let id = layouts.take_id();
                        let at = after.map_or_else(
                            || {
                                let last = layouts.tabs.iter().rposition(|l| l.owner == owner);
                                last.map_or(layouts.tabs.len(), |i| i + 1)
                            },
                            |i| i + 1,
                        );
                        layouts
                            .tabs
                            .insert(at, Layout::of_template(id, profile, template));
                        at
                    }
                });
            }
        }
        layouts.active = (layouts.tabs.iter())
            .position(|l| l.id == open)
            .unwrap_or(0);
        Some(layouts)
    }

    pub fn active_mut(&mut self) -> &mut Layout {
        &mut self.tabs[self.active]
    }

    pub fn active(&self) -> &Layout {
        &self.tabs[self.active]
    }

    /// The names of the layouts other than the open one, with their index
    pub fn others(&self) -> Vec<(usize, String)> {
        // A template's panels stay as they are: none comes from it, none goes in it
        if self.active().is_template() {
            return Vec::new();
        }
        (self.shown().into_iter())
            .filter(|&index| index != self.active && !self.tabs[index].is_template())
            .map(|index| (index, self.tabs[index].name.clone()))
            .collect()
    }

    fn tree_id(id: u64) -> egui::Id {
        egui::Id::unique(("layout", id))
    }

    fn take_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Adds a layout after the others, empty without a template, and opens it
    pub fn add(&mut self, template: Option<Template>) {
        let id = self.take_id();
        let tree_id = Layouts::tree_id(id);
        let layout = Layout {
            id,
            name: self.unique_name(template.map_or("Layout", Template::title)),
            template,
            icon: None,
            tree: template.map_or_else(|| Tree::empty(tree_id), |t| t.tree(tree_id)),
            maximized: None,
            map: template.map(Template::map).unwrap_or_default(),
            owner: Owner::User(None),
            hidden: false,
        };
        self.tabs.push(layout);
        self.active = self.tabs.len() - 1;
    }

    /// A copy right after it, opened
    pub fn duplicate(&mut self, index: usize) {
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
            // A copy of a template is for the flights of its profile
            owner: match source.owner {
                Owner::Template(profile) => Owner::User(Some(profile)),
                owner => owner,
            },
            hidden: false,
        };
        // Copies, not the same views
        layout.views_mut().for_each(View::renew);
        self.tabs.insert(index + 1, layout);
        self.active = index + 1;
    }

    /// Back to its template, but for its name
    pub fn reset(&mut self, index: usize) {
        // A template is made for the flight again
        self.fitted = None;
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
            docking::restore(&mut target.tree);
        }
        let target = &mut target.tree;
        if docking::panes(target).contains(&view.pane) {
            docking::show_pane(target, view.pane);
        } else {
            docking::add_pane(target, None, view);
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

/// A change tried on a template, kept for a copy of it: its panels then
pub struct Customize {
    /// The template, by its id
    template: u64,
    tree: Tree<View>,
}

impl Customize {
    pub fn new(template: &Layout, tree: Tree<View>) -> Self {
        Customize {
            template: template.id,
            tree,
        }
    }
}

impl Layouts {
    /// A copy of the template with the change tried on it, opened
    pub fn customize(&mut self, change: Customize) {
        let Some(index) = self.tabs.iter().position(|l| l.id == change.template) else {
            return;
        };
        self.duplicate(index);
        let copy = &mut self.tabs[self.active];
        let mut tiles = change.tree.tiles;
        // Views of its own, all shown
        for (_, tile) in tiles.iter_mut() {
            if let Tile::Pane(view) = tile {
                view.renew();
            }
        }
        copy.tree = match change.tree.root {
            Some(root) => Tree::new(Layouts::tree_id(copy.id), root, tiles),
            None => Tree::empty(Layouts::tree_id(copy.id)),
        };
        docking::restore(&mut copy.tree);
        copy.maximized = None;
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
    /// A template hidden, or one brought back
    Hide(usize),
    Unhide(Template),
    /// For one profile's flights, or every flight
    Scope(usize, Option<Profile>),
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
/// in `max_width` at most: tabs that don't fit get narrower, their names cut. The `+`
/// offers an empty layout and the templates. Returns the layout the user removed, to undo.
pub fn bar(ui: &mut Ui, layouts: &mut Layouts, max_width: f32) -> Option<Removed> {
    let mut action = None;
    let mut removed = None;
    let font = theme::medium(13.0);
    const GAP: f32 = 3.0;
    let count = layouts.tabs.len();
    // The last layout stays
    let closable = count > 1;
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
    let room = max_width - ADD_ROOM - GAP * natural.len().saturating_sub(1) as f32;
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
            let response = ui.interact(cell, tab_id(layout), Sense::click_and_drag());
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
            // A template is hidden, the user's layouts deleted
            let what = if layout.is_template() {
                "Hide"
            } else {
                "Delete"
            };
            let button = ui
                .interact(close, response.id.with("close"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(what);
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, what));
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
                action = Some(if layout.is_template() {
                    Action::Hide(index)
                } else {
                    Action::Remove(index)
                });
            }
        }
        if response.double_clicked() && !layout.is_template() {
            action = Some(Action::Rename(index));
        } else if response.clicked() {
            action = Some(Action::Open(index));
        }
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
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
        let profile = layouts.profile;
        widgets::context_menu(&response, 200.0, |ui| {
            let row = |ui: &mut Ui, label: &str| widgets::menu_row(ui, None, label, None, false);
            if layout.is_template() {
                // Its panels are the app's: a copy of it is the user's to change
                if row(ui, "Duplicate to customize").clicked() {
                    action = Some(Action::Duplicate(index));
                }
                if row(ui, "Reset the view").clicked() {
                    action = Some(Action::Reset(index));
                }
                widgets::menu_separator(ui);
                if ui
                    .add_enabled_ui(count > 1, |ui| row(ui, "Hide"))
                    .inner
                    .clicked()
                {
                    action = Some(Action::Hide(index));
                }
            } else {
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
                match layout.owner {
                    Owner::User(None) => {
                        let only = format!("Only for {} flights", profile.title());
                        if row(ui, &only).clicked() {
                            action = Some(Action::Scope(index, Some(profile)));
                        }
                    }
                    _ => {
                        if row(ui, "Show for every log").clicked() {
                            action = Some(Action::Scope(index, None));
                        }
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
        &shortcut_tip(ui.ctx(), "Add a layout", &NEW_LAYOUT),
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
            // The templates of the profile the user hid
            if !layouts.hidden_templates.is_empty() {
                ui.add_space(4.0);
                widgets::menu_heading(ui, "Hidden");
                for &template in &layouts.hidden_templates {
                    if widgets::menu_row(
                        ui,
                        Some(template.icon()),
                        template.title(),
                        Some(template.detail()),
                        false,
                    )
                    .clicked()
                    {
                        action = Some(Action::Unhide(template));
                    }
                }
            }
            if action.is_some() {
                ui.close();
            }
        });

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
        Some(Action::Hide(index)) => {
            layouts.tabs[index].hidden = true;
            // Out of the bar from the next frame; another opens now
            if layouts.active == index {
                layouts.active = if index > 0 { index - 1 } else { 1 };
            }
        }
        Some(Action::Unhide(template)) => layouts.unhiding = Some(template),
        Some(Action::Scope(index, profile)) => layouts.tabs[index].owner = Owner::User(profile),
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
    use dronerefly_viewer::panels::map::ColorBy;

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
                ui.horizontal(|ui| bar(ui, layouts, 700.0));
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
                    ui.horizontal(|ui| bar(ui, layouts, 700.0));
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
                ui.horizontal(|ui| bar(ui, layouts, 700.0));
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
        assert_eq!(layouts.tabs[0].icon.as_deref(), Some("gamepad-2"));
        assert!(layouts.choosing.is_none());

        // Saved, copied with the layout, and left by a reset
        let saved = serde_json::to_string(&layouts).unwrap();
        let mut layouts: Layouts = serde_json::from_str(&saved).unwrap();
        layouts.duplicate(0);
        layouts.reset(0);
        assert_eq!(layouts.tabs[0].icon, None);
        assert_eq!(layouts.tabs[1].icon.as_deref(), Some("gamepad-2"));
    }

    #[test]
    fn a_panel_moves_to_another_layout() {
        let mut layouts = Layouts::of(&[Some(Template::Flight), None]);
        layouts.open(0);
        let tile = docking::find(&layouts.tabs[0].tree, Pane::Map).unwrap();
        layouts.move_pane(tile, 1);
        assert!(!docking::panes(&layouts.tabs[0].tree).contains(&Pane::Map));
        assert_eq!(docking::panes(&layouts.tabs[1].tree), [Pane::Map]);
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
        assert!(docking::panes(&back.tabs[0].tree)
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
        let map = docking::find(tree, Pane::Map).unwrap();
        let group = tree.tiles.parent_of(map).unwrap();
        let details = docking::find(tree, Pane::Details).unwrap();
        docking::maximize(tree, group);
        assert!(tree.tiles.is_visible(group) && tree.tiles.is_visible(map));
        let hidden = |tree: &Tree<View>, tile| {
            std::iter::successors(Some(tile), |&t| tree.tiles.parent_of(t))
                .any(|t| !tree.tiles.is_visible(t))
        };
        assert!(hidden(tree, details));
        assert!(!hidden(tree, map));
        docking::restore(tree);
        assert!(!hidden(tree, details));
    }

    #[test]
    fn a_layouts_map_is_its_templates_and_reset_brings_it_back() {
        let mut layouts = Layouts::of(&[Some(Template::Data), None]);
        assert_eq!(layouts.tabs[0].map, Template::Data.map());
        assert_eq!(layouts.tabs[1].map, MapOverlays::default());
        let three_d = |map: &mut MapOverlays| map.three_d = true;
        for view in layouts.tabs[0].views_mut() {
            view.settle(
                Template::Data.map(),
                &Default::default(),
                &Default::default(),
            );
        }
        layouts.tabs[0].change_maps(three_d);
        assert!(layouts.tabs[0].map.three_d && layouts.tabs[0].maps()[0].1.three_d);
        layouts.reset(0);
        assert_eq!(layouts.tabs[0].map, Template::Data.map());
        assert_eq!(layouts.tabs[0].maps()[0].1, Template::Data.map());
    }

    #[test]
    fn another_version_starts_again() {
        let mut layouts = Layouts::of(&[None, None]);
        layouts.version = VERSION + 1;
        assert!(layouts.loaded().is_none());
    }

    #[test]
    fn every_panel_of_the_catalog_is_in_a_default_layout() {
        let placed: Vec<Pane> = Template::ALL
            .iter()
            .flat_map(|template| docking::panes(&template.tree(egui::Id::unique("layout"))))
            .collect();
        for (_, group) in docking::CATALOG {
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
        assert_eq!(colors(Template::Flight), ColorBy::Speed);
        assert_eq!(colors(Template::Trajectory), ColorBy::Height);
        assert_eq!(colors(Template::Sensors), ColorBy::Signal);
    }

    /// The names of the tabs shown
    fn shown(layouts: &Layouts) -> Vec<String> {
        (layouts.shown().into_iter())
            .map(|index| layouts.tabs[index].name.clone())
            .collect()
    }

    #[test]
    fn each_profile_shows_its_templates_and_opens_the_last_one_open_in_it() {
        let mut layouts = Layouts::default();
        assert_eq!(
            shown(&layouts),
            [
                "Flight",
                "Trajectory",
                "Battery",
                "Sensors",
                "Controls",
                "Data"
            ]
        );
        layouts.set_profile(Profile::Fpv);
        assert_eq!(
            shown(&layouts),
            [
                "Flight",
                "Controls",
                "Filters",
                "PID tuning",
                "Motors and power",
                "Data"
            ]
        );
        let tuning = layouts.shown()[3];
        layouts.open(tuning);
        layouts.set_profile(Profile::Autopilot);
        assert_eq!(
            shown(&layouts),
            [
                "Flight",
                "Trajectory",
                "Battery",
                "Sensors",
                "Controls",
                "PID tuning",
                "Motors and power",
                "Data"
            ]
        );
        assert_eq!(layouts.active, layouts.shown()[0]);
        // Back to FPV: its PID tuning, not the autopilot's
        layouts.set_profile(Profile::Fpv);
        assert_eq!(layouts.active, tuning);
        assert_eq!(layouts.tabs[tuning].owner, Owner::Template(Profile::Fpv));
    }

    #[test]
    fn a_template_a_profile_gains_comes_after_the_one_before_it_in_what_was_saved() {
        let mut saved = Layouts::default();
        let controls = (saved.tabs.iter())
            .position(|l| {
                l.owner == Owner::Template(Profile::Autopilot)
                    && l.template == Some(Template::Controls)
            })
            .unwrap();
        saved.tabs.remove(controls);
        saved.active = saved.tabs.len() - 1;
        let open = saved.tabs[saved.active].id;
        let mut layouts = saved.loaded().unwrap();
        assert_eq!(layouts.tabs[layouts.active].id, open);
        layouts.set_profile(Profile::Autopilot);
        assert_eq!(
            shown(&layouts),
            [
                "Flight",
                "Trajectory",
                "Battery",
                "Sensors",
                "Controls",
                "PID tuning",
                "Motors and power",
                "Data"
            ]
        );
        // Each once
        let ids: std::collections::BTreeSet<u64> = layouts.tabs.iter().map(|l| l.id).collect();
        assert_eq!(ids.len(), layouts.tabs.len());
    }

    #[test]
    fn a_template_hidden_comes_back_from_the_add_menu() {
        let mut layouts = Layouts::default();
        layouts.set_profile(Profile::Fpv);
        let tuning = layouts.shown()[3];
        layouts.tabs[tuning].hidden = true;
        layouts.set_profile(Profile::Fpv);
        assert_eq!(
            shown(&layouts),
            ["Flight", "Controls", "Filters", "Motors and power", "Data"]
        );
        assert_eq!(layouts.hidden_templates, [Template::Tuning]);
        // Hidden in FPV only
        layouts.set_profile(Profile::Autopilot);
        assert!(shown(&layouts).contains(&"PID tuning".to_owned()));
        layouts.set_profile(Profile::Fpv);
        layouts.with_shown(|shown| shown.unhiding = Some(Template::Tuning));
        assert_eq!(
            shown(&layouts),
            [
                "Flight",
                "Controls",
                "Filters",
                "PID tuning",
                "Motors and power",
                "Data"
            ]
        );
        assert_eq!(layouts.active, tuning);
    }

    #[test]
    fn a_copy_of_a_template_is_for_its_profile_and_an_empty_layout_for_every_one() {
        let mut layouts = Layouts::default();
        layouts.set_profile(Profile::Fpv);
        let tuning = layouts.shown()[3];
        layouts.with_shown(|shown| shown.duplicate(3));
        assert_eq!(layouts.tabs[tuning + 1].name, "PID tuning 2");
        assert_eq!(
            layouts.tabs[tuning + 1].owner,
            Owner::User(Some(Profile::Fpv))
        );
        layouts.add(None);
        layouts.set_profile(Profile::CameraDrone);
        let names = shown(&layouts);
        assert!(names.contains(&"Layout".to_owned()));
        assert!(!names.contains(&"PID tuning 2".to_owned()));
        // For every log, from its tab's menu
        layouts.tabs[tuning + 1].owner = Owner::User(None);
        layouts.set_profile(Profile::CameraDrone);
        assert!(shown(&layouts).contains(&"PID tuning 2".to_owned()));
    }

    #[test]
    fn a_change_tried_on_a_template_is_made_in_a_copy() {
        let mut layouts = Layouts::default();
        let flight = &layouts.tabs[0];
        let mut changed = flight.tree.clone();
        let events = docking::find(&changed, Pane::Events).unwrap();
        changed.remove_recursively(events);
        let change = Customize::new(flight, changed);
        layouts.customize(change);
        let copy = &layouts.tabs[layouts.active];
        assert_eq!(copy.owner, Owner::User(Some(Profile::CameraDrone)));
        assert!(!docking::panes(&copy.tree).contains(&Pane::Events));
        assert!(docking::panes(&layouts.tabs[0].tree).contains(&Pane::Events));
        // Views of its own
        let ids = |layout: &Layout| layout.views().map(|v| v.id()).collect::<Vec<_>>();
        assert!(ids(copy)
            .iter()
            .all(|id| !ids(&layouts.tabs[0]).contains(id)));
    }

    #[test]
    fn a_template_keeps_its_structure_once_drawn() {
        let options = egui_tiles::SimplificationOptions {
            all_panes_must_have_tabs: true,
            ..Default::default()
        };
        for template in Template::ALL {
            let mut tree = template.tree(egui::Id::unique("template"));
            let before = docking::structure(&tree);
            tree.simplify(&options);
            assert_eq!(docking::structure(&tree), before, "{}", template.title());
        }
    }

    #[test]
    fn the_templates_are_made_for_the_flight_and_their_views_keep_their_options() {
        use dronerefly_model::{Channel, FlightData, Frames, LogMeta, Series};
        let series = [Channel::Latitude, Channel::Longitude, Channel::Satellites]
            .map(|channel| (channel, Series::F64(vec![1.0, 2.0])));
        let frames = Frames {
            t: vec![0.0, 1.0],
            series: series.into_iter().collect(),
            ..Frames::default()
        };
        let flight = std::sync::Arc::new(FlightLog::new(FlightData::from_frames(
            LogMeta::default(),
            frames,
        )));
        let mut layouts = Layouts::default();
        let sensors = (layouts.tabs.iter())
            .position(|l| l.template == Some(Template::Sensors))
            .unwrap();
        let map = |layouts: &Layouts| {
            let tree = &layouts.tabs[sensors].tree;
            let tile = docking::find(tree, Pane::Map).unwrap();
            match tree.tiles.get(tile) {
                Some(Tile::Pane(view)) => view.id(),
                _ => unreachable!(),
            }
        };
        let before = map(&layouts);
        layouts.fit_to(Some(&flight));
        let panes = docking::panes(&layouts.tabs[sensors].tree);
        assert_eq!(panes.len(), 2, "{panes:?}");
        assert_eq!(map(&layouts), before);
        // Without a flight, all the panels again
        layouts.fit_to(None);
        assert!(docking::panes(&layouts.tabs[sensors].tree).len() > 2);
    }

    #[test]
    fn two_panels_of_a_kind_keep_their_own_options_when_the_template_is_made_for_the_flight() {
        use dronerefly_model::{Angle, Channel, FlightData, Frames, LogMeta, Series};
        use dronerefly_viewer::panels::analyser::Kind;
        // The gyro after its filters alone: the filtering charts leave the Filters layout
        let frames = Frames {
            t: vec![0.0, 1.0],
            series: [(Channel::Rate(Angle::Roll), Series::F64(vec![1.0, 2.0]))].into(),
            ..Frames::default()
        };
        let flight = std::sync::Arc::new(FlightLog::new(FlightData::from_frames(
            LogMeta::default(),
            frames,
        )));
        let mut layouts = Layouts::default();
        layouts.set_profile(Profile::Fpv);
        let filters = (layouts.tabs.iter())
            .position(|l| l.template == Some(Template::Filters))
            .unwrap();
        let kinds = |layouts: &Layouts| -> Vec<Kind> {
            let tree = &layouts.tabs[filters].tree;
            (docking::panes_in_order(tree).into_iter())
                .filter_map(|id| match tree.tiles.get(id) {
                    Some(Tile::Pane(view)) => Some(view.analyser.as_ref()?.kind),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(kinds(&layouts), [Kind::FrequencyByThrottle, Kind::Density]);
        let panes = docking::panes(&layouts.tabs[filters].tree).len();
        layouts.fit_to(Some(&flight));
        assert!(docking::panes(&layouts.tabs[filters].tree).len() < panes);
        assert_eq!(kinds(&layouts), [Kind::FrequencyByThrottle, Kind::Density]);
    }
}
