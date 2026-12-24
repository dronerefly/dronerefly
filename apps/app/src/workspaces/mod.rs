//! The workspaces: each a set of tabs, and each tab its own panels. The app has one for each kind
//! of log, and opens it with the flight; the user adds their own, copies of the one open. All of
//! them can be changed, are saved as they are left, and go back to how they started. View state of
//! the app, not commands of the session, and nothing of how they are drawn.

pub mod default_tabs;
pub mod file;
pub mod panel_tree;
pub mod tab_icons;

use std::collections::HashMap;
use std::sync::Arc;

use egui_tiles::{Tile, TileId, Tree};
use serde::{Deserialize, Serialize};

use dronerefly_flight_views::panels::map::MapOverlays;
use dronerefly_flight_views::panels::{Pane, View, ViewId};
use dronerefly_model::{FlightLog, LogKind};

use default_tabs::DefaultTab;
use file::{Panels, TabFile, WorkspaceFile};

/// What the user asks of the workspaces, in their menu or the system's
pub enum Action {
    Open(WorkspaceId),
    Reset,
    New,
    Rename,
    Delete,
    /// Saves the open one in a file
    Export,
    /// Adds the one of a file
    Import,
}

/// The version of what is saved: another one starts again from the app's workspaces
const VERSION: u32 = 1;

/// How many changes can be undone
const HISTORY: usize = 50;

/// Names a workspace
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceId {
    /// The app's, for a kind of log
    App(LogKind),
    /// One the user added
    Own(u64),
}

/// Names a tab in its workspace
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabId {
    /// One the app has ready
    App(DefaultTab),
    /// One the user added or copied
    Own(u64),
}

/// A tab and its panels
#[derive(Clone, Serialize, Deserialize)]
pub struct Tab {
    id: TabId,
    pub name: String,
    /// The icon the user chose
    #[serde(default)]
    pub icon: Option<String>,
    /// The app's tab it is a copy of, for its icon
    #[serde(default)]
    copy_of: Option<DefaultTab>,
    pub tree: Tree<View>,
    /// The group of panels shown alone
    #[serde(default)]
    pub maximized: Option<TileId>,
    /// What a map added to it shows: as the last one changed in it
    #[serde(default)]
    pub map: MapOverlays,
    /// The user changed it: it no longer follows the app's when that one improves. Told as it is
    /// saved, while the tab it started from is known.
    #[serde(default)]
    changed: bool,
}

impl Tab {
    /// One the app has ready, as it makes it
    fn ready(workspace: WorkspaceId, tab: DefaultTab) -> Tab {
        let id = TabId::App(tab);
        Tab {
            id,
            name: tab.title().to_owned(),
            icon: None,
            copy_of: None,
            tree: tab.tree(tree_id(workspace, id)),
            maximized: None,
            map: tab.map(),
            changed: false,
        }
    }

    /// The same panels under another id, their views apart from those copied
    fn copied(&self, workspace: WorkspaceId, id: TabId) -> Tab {
        let tree_id = tree_id(workspace, id);
        let tree = match self.tree.root {
            Some(root) => Tree::new(tree_id, root, self.tree.tiles.clone()),
            None => Tree::empty(tree_id),
        };
        let mut tab = Tab {
            id,
            copy_of: self.default_tab(),
            tree,
            ..self.clone()
        };
        tab.views_mut().for_each(View::renew);
        tab
    }

    pub fn id(&self) -> TabId {
        self.id
    }

    /// The app's tab it is, or is a copy of
    pub fn default_tab(&self) -> Option<DefaultTab> {
        match self.id {
            TabId::App(tab) => Some(tab),
            TabId::Own(_) => self.copy_of,
        }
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

    /// What the user can change in it, but for what every view takes from the last choice: the
    /// lines hidden and the columns of the frames
    fn contents(&self) -> String {
        let json = |value: Result<String, _>| value.unwrap_or_default();
        let panels = panel_tree::arrangement(&self.tree, &|view| {
            let options = match view.pane {
                Pane::Map => json(serde_json::to_string(&view.map.unwrap_or(self.map))),
                Pane::Analyser => json(serde_json::to_string(&view.analyser)),
                _ => String::new(),
            };
            format!("{}{options}", view.pane.id())
        });
        let map = json(serde_json::to_string(&self.map));
        format!("{}|{:?}|{map}|{panels}", self.name, self.icon)
    }
}

/// A set of tabs
#[derive(Clone, Serialize, Deserialize)]
pub struct Workspace {
    id: WorkspaceId,
    name: String,
    pub tabs: Vec<Tab>,
    /// The index of the open tab
    pub active: usize,
    /// The tabs one of the user's started with, to reset it
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    first: Vec<Tab>,
    /// The app's tabs it was given: another one is new, one missing was closed
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    given: Vec<DefaultTab>,
}

impl Workspace {
    /// The app's for a kind of log
    fn ready(kind: LogKind) -> Workspace {
        let id = WorkspaceId::App(kind);
        let given = DefaultTab::of(kind).to_vec();
        Workspace {
            id,
            name: title(kind).to_owned(),
            tabs: given.iter().map(|&tab| Tab::ready(id, tab)).collect(),
            active: 0,
            first: Vec::new(),
            given,
        }
    }

    pub fn id(&self) -> WorkspaceId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// One the user added, which can be renamed and deleted
    pub fn is_own(&self) -> bool {
        matches!(self.id, WorkspaceId::Own(_))
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    /// The tabs it started with
    fn start(&self) -> Vec<Tab> {
        match self.id {
            WorkspaceId::App(kind) => Workspace::ready(kind).tabs,
            WorkspaceId::Own(_) => self.first.clone(),
        }
    }

    /// The tab at `index` as it started, none for one the user made
    fn start_of(&self, index: usize) -> Option<Tab> {
        let id = self.tabs[index].id;
        if let Some(tab) = self.first.iter().find(|tab| tab.id == id) {
            return Some(tab.clone());
        }
        match id {
            TabId::App(tab) => Some(Tab::ready(self.id, tab)),
            TabId::Own(_) => None,
        }
    }

    /// Whether the tab at `index` can be reset: it isn't as it started
    pub fn tab_changed(&self, index: usize) -> bool {
        self.start_of(index)
            .is_some_and(|start| start.contents() != self.tabs[index].contents())
    }

    /// Whether it can be reset: its tabs aren't those it started with
    pub fn changed(&self) -> bool {
        let start = self.start();
        start.len() != self.tabs.len()
            || (start.iter().zip(&self.tabs))
                .any(|(start, tab)| start.id != tab.id || start.contents() != tab.contents())
    }

    /// The app's tabs that aren't in it, to add: those of its kind of log first
    pub fn ready_made(&self) -> Vec<DefaultTab> {
        let own = match self.id {
            WorkspaceId::App(kind) => DefaultTab::of(kind),
            WorkspaceId::Own(_) => &[],
        };
        let mut titles: Vec<&str> = (self.tabs.iter())
            .filter_map(|tab| Some(tab.default_tab()?.title()))
            .collect();
        let mut tabs = Vec::new();
        for &tab in own.iter().chain(&DefaultTab::ALL) {
            // Each title once: a flight has a tab of its own where logs may have no position
            if !titles.contains(&tab.title()) {
                titles.push(tab.title());
                tabs.push(tab);
            }
        }
        tabs
    }

    /// Gives it the tabs the app has gained since it was saved, each after the one before it, and
    /// what the app changed in those the user left as they were
    fn update(&mut self) {
        for index in 0..self.tabs.len() {
            let tab = &self.tabs[index];
            let TabId::App(default) = tab.id else {
                continue;
            };
            let ready = Tab::ready(self.id, default);
            if !tab.changed && ready.contents() != tab.contents() {
                self.tabs[index] = ready;
            }
        }
        let WorkspaceId::App(kind) = self.id else {
            return;
        };
        self.name = title(kind).to_owned();
        let mut open = self.tabs[self.active].id;
        let mut after = 0;
        for &tab in DefaultTab::of(kind) {
            let found = self.tabs.iter().position(|t| t.id == TabId::App(tab));
            if let Some(index) = found {
                after = index + 1;
                continue;
            }
            // One of the same title is what it takes the place of, but one the user changed
            let same = |other: &DefaultTab| other.title() == tab.title();
            let replaced =
                (self.tabs.iter()).position(|t| matches!(&t.id, TabId::App(other) if same(other)));
            if let Some(index) = replaced {
                if !self.tabs[index].changed {
                    if open == self.tabs[index].id {
                        open = TabId::App(tab);
                    }
                    self.tabs[index] = Tab::ready(self.id, tab);
                }
                after = index + 1;
            } else if !self.given.iter().any(same) {
                self.tabs.insert(after, Tab::ready(self.id, tab));
                after += 1;
            }
        }
        self.given = DefaultTab::of(kind).to_vec();
        self.active = self.tabs.iter().position(|t| t.id == open).unwrap_or(0);
    }

    /// `base`, or `base 2`, `base 3`… if a tab has that name
    fn unique_name(&self, base: &str) -> String {
        unique(base, |name| self.tabs.iter().any(|tab| tab.name == name))
    }
}

/// The name of the app's workspace for a kind of log
fn title(kind: LogKind) -> &'static str {
    match kind {
        LogKind::CameraDrone => "Camera drone",
        LogKind::Fpv => "FPV",
        LogKind::Autopilot => "Autopilot",
        LogKind::Other => "Basic",
    }
}

fn unique(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| base.to_owned())
}

fn tree_id(workspace: WorkspaceId, tab: TabId) -> egui::Id {
    egui::Id::unique(("tab", workspace, tab))
}

/// A change that can be undone: the workspace as it was before
#[derive(Clone)]
struct Step {
    id: u64,
    /// Where it was in the list, for one deleted
    index: usize,
    before: Workspace,
    choices: Vec<(LogKind, WorkspaceId)>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Workspaces {
    version: u32,
    /// The app's first, then the user's
    list: Vec<Workspace>,
    open: WorkspaceId,
    /// The workspace last chosen for each kind of log, when not the app's
    #[serde(default)]
    choices: Vec<(LogKind, WorkspaceId)>,
    next_id: u64,
    /// The changes that can be undone, the last one last
    #[serde(skip)]
    history: Vec<Step>,
    #[serde(skip)]
    steps: u64,
    /// The open flight, by its address, and its kind
    #[serde(skip)]
    flight: Option<(usize, LogKind)>,
    /// The tab to open once a flight is open, by its name: for captures
    #[serde(skip)]
    pub opening: Option<String>,
}

impl Default for Workspaces {
    /// The app's, a camera drone's open
    fn default() -> Self {
        Workspaces {
            version: VERSION,
            list: LogKind::ALL.map(Workspace::ready).into(),
            open: WorkspaceId::App(LogKind::CameraDrone),
            choices: Vec::new(),
            next_id: 0,
            history: Vec::new(),
            steps: 0,
            flight: None,
            opening: None,
        }
    }
}

impl Workspaces {
    /// One workspace with these tabs, `None` for an empty one, the last one open, for every log
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub fn of(tabs: &[Option<DefaultTab>]) -> Self {
        let mut workspaces = Workspaces::default();
        let id = WorkspaceId::Own(workspaces.take_id());
        workspaces.list.push(Workspace {
            id,
            name: "Workspace".to_owned(),
            tabs: Vec::new(),
            active: 0,
            first: Vec::new(),
            given: Vec::new(),
        });
        workspaces.open = id;
        workspaces.choices = LogKind::ALL.map(|kind| (kind, id)).into();
        for &tab in tabs {
            workspaces.push_tab(tab);
        }
        workspaces
    }

    /// What to save: each tab told changed or not
    pub fn to_save(&self) -> Self {
        let mut saved = self.clone();
        for workspace in &mut saved.list {
            for index in 0..workspace.tabs.len() {
                workspace.tabs[index].changed = workspace.tab_changed(index);
            }
        }
        saved
    }

    /// What was saved, unless it is of another version; with what the app has gained since
    pub fn loaded(mut self) -> Option<Self> {
        if self.version != VERSION {
            return None;
        }
        self.list.retain(|workspace| !workspace.tabs.is_empty());
        for (index, kind) in LogKind::ALL.into_iter().enumerate() {
            if self.position(WorkspaceId::App(kind)).is_none() {
                let index = index.min(self.list.len());
                self.list.insert(index, Workspace::ready(kind));
            }
        }
        for workspace in &mut self.list {
            workspace.active = workspace.active.min(workspace.tabs.len() - 1);
            for tab in workspace.tabs.iter_mut().chain(&mut workspace.first) {
                panel_tree::drop_unknown(&mut tab.tree);
            }
            workspace.update();
        }
        let ids: Vec<WorkspaceId> = self.list.iter().map(|w| w.id).collect();
        self.choices.retain(|(_, id)| ids.contains(id));
        if !ids.contains(&self.open) {
            self.open = WorkspaceId::App(LogKind::CameraDrone);
        }
        Some(self)
    }

    pub fn list(&self) -> &[Workspace] {
        &self.list
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn list_mut(&mut self) -> &mut [Workspace] {
        &mut self.list
    }

    fn position(&self, id: WorkspaceId) -> Option<usize> {
        self.list.iter().position(|workspace| workspace.id == id)
    }

    fn index(&self) -> usize {
        self.position(self.open).unwrap_or(0)
    }

    /// The open workspace
    pub fn current(&self) -> &Workspace {
        &self.list[self.index()]
    }

    pub fn current_mut(&mut self) -> &mut Workspace {
        let index = self.index();
        &mut self.list[index]
    }

    /// The open tab
    #[cfg(any(test, target_os = "macos"))]
    pub fn tab(&self) -> &Tab {
        self.current().tab()
    }

    #[cfg(any(test, target_os = "macos"))]
    pub fn tab_mut(&mut self) -> &mut Tab {
        self.current_mut().tab_mut()
    }

    fn take_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Follows the open flight: another one opens the workspace of its kind of log, the app's or
    /// the last one chosen for it
    pub fn set_flight(&mut self, flight: Option<&Arc<FlightLog>>) {
        let flight = flight.map(|f| (Arc::as_ptr(f) as usize, LogKind::of(&f.meta)));
        if flight == self.flight {
            return;
        }
        self.flight = flight;
        let Some((_, kind)) = flight else {
            return;
        };
        let chosen = self.choices.iter().find(|(of, _)| *of == kind);
        self.open = chosen.map_or(WorkspaceId::App(kind), |(_, id)| *id);
        if let Some(name) = self.opening.take() {
            let tabs = &self.current().tabs;
            if let Some(index) = tabs.iter().position(|t| t.name.eq_ignore_ascii_case(&name)) {
                self.open_tab(index);
            }
        }
    }

    /// Opens a workspace, and keeps it for the kind of log open
    pub fn open(&mut self, id: WorkspaceId) {
        if self.position(id).is_none() {
            return;
        }
        self.open = id;
        if let Some((_, kind)) = self.flight {
            self.choices.retain(|(of, _)| *of != kind);
            self.choices.push((kind, id));
        }
    }

    /// A name no workspace has, from the open one's
    pub fn new_name(&self) -> String {
        unique(self.current().name(), |name| {
            self.list.iter().any(|workspace| workspace.name == name)
        })
    }

    /// Adds a copy of the open workspace, opened
    pub fn add(&mut self, name: String) {
        let id = WorkspaceId::Own(self.take_id());
        let source = self.current().clone();
        let mut tabs = Vec::with_capacity(source.tabs.len());
        for tab in &source.tabs {
            let tab_id = TabId::Own(self.take_id());
            tabs.push(tab.copied(id, tab_id));
        }
        self.list.push(Workspace {
            id,
            name,
            first: tabs.clone(),
            tabs,
            active: source.active,
            given: Vec::new(),
        });
        self.open(id);
    }

    /// The open workspace as a file
    pub fn export(&self) -> WorkspaceFile {
        let workspace = self.current();
        let tabs = (workspace.tabs.iter())
            .map(|tab| TabFile {
                name: tab.name.clone(),
                icon: tab.icon.clone(),
                from: (tab.default_tab()).and_then(|from| serde_json::to_value(from).ok()),
                map: tab.map,
                panels: Panels::of(&tab.tree),
            })
            .collect();
        WorkspaceFile::new(workspace.name.clone(), tabs)
    }

    /// Adds the workspace of a file as one of the user's, opened. The name it has here.
    pub fn import(&mut self, file: WorkspaceFile) -> String {
        let id = WorkspaceId::Own(self.take_id());
        let base = match file.name.trim() {
            "" => "Workspace",
            name => name,
        };
        let name = unique(base, |name| self.list.iter().any(|w| w.name == name));
        let mut tabs = Vec::with_capacity(file.tabs.len());
        for tab in file.tabs {
            let tab_id = TabId::Own(self.take_id());
            let tree_id = tree_id(id, tab_id);
            let mut tree = match tab.panels {
                Some(panels) => panels.tree(tree_id),
                None => Tree::empty(tree_id),
            };
            panel_tree::drop_unknown(&mut tree);
            tabs.push(Tab {
                id: tab_id,
                name: tab.name,
                icon: tab.icon,
                copy_of: tab.from.and_then(|from| serde_json::from_value(from).ok()),
                tree,
                maximized: None,
                map: tab.map,
                changed: false,
            });
        }
        self.list.push(Workspace {
            id,
            name: name.clone(),
            first: tabs.clone(),
            tabs,
            active: 0,
            given: Vec::new(),
        });
        self.open(id);
        name
    }

    /// Renames the open workspace, one of the user's
    pub fn rename(&mut self, name: String) {
        if self.current().is_own() && self.current().name != name {
            self.remember();
            self.current_mut().name = name;
        }
    }

    /// Deletes the open workspace, one of the user's: the app's for the open log opens. The step
    /// to undo.
    pub fn delete(&mut self) -> Option<u64> {
        if !self.current().is_own() {
            return None;
        }
        let step = self.remember();
        let removed = self.list.remove(self.index()).id;
        self.choices.retain(|(_, id)| *id != removed);
        let kind = self.flight.map_or(LogKind::CameraDrone, |(_, kind)| kind);
        self.open = WorkspaceId::App(kind);
        Some(step)
    }

    /// The open workspace as it started. The step to undo.
    pub fn reset(&mut self) -> u64 {
        let step = self.remember();
        let workspace = self.current_mut();
        let open = workspace.tab().id;
        workspace.tabs = workspace.start();
        for tab in &mut workspace.tabs {
            tab.views_mut().for_each(View::renew);
        }
        workspace.active = (workspace.tabs.iter())
            .position(|tab| tab.id == open)
            .unwrap_or(0);
        step
    }

    /// The app's workspaces as they started; the user's are kept
    pub fn reset_ready(&mut self) {
        for workspace in &mut self.list {
            if let WorkspaceId::App(kind) = workspace.id {
                *workspace = Workspace::ready(kind);
            }
        }
        // What came before goes with them
        self.history.clear();
    }

    /// Keeps the open workspace as it is, before a change. The step to undo.
    fn remember(&mut self) -> u64 {
        let before = self.current().clone();
        self.push_step(before)
    }

    fn push_step(&mut self, before: Workspace) -> u64 {
        self.steps += 1;
        if self.history.len() == HISTORY {
            self.history.remove(0);
        }
        self.history.push(Step {
            id: self.steps,
            index: self.index(),
            before,
            choices: self.choices.clone(),
        });
        self.steps
    }

    /// Keeps the open tab as its panels were before a change made to them: `tree`, with the group
    /// `maximized`
    pub fn remember_panels(&mut self, tree: Tree<View>, maximized: Option<TileId>) {
        let mut before = self.current().clone();
        let tab = before.tab_mut();
        (tab.tree, tab.maximized) = (tree, maximized);
        self.push_step(before);
    }

    /// Undoes the last change; false when there is none
    pub fn undo(&mut self) -> bool {
        let Some(step) = self.history.pop() else {
            return false;
        };
        let Step {
            index,
            mut before,
            choices,
            ..
        } = step;
        self.open = before.id;
        self.choices = choices;
        match self.position(before.id) {
            Some(index) => {
                // What shows in the panels still there isn't part of the change
                let now: HashMap<ViewId, View> = (self.list[index].tabs.iter())
                    .flat_map(Tab::views)
                    .map(|view| (view.id(), view.clone()))
                    .collect();
                for view in before.tabs.iter_mut().flat_map(Tab::views_mut) {
                    if let Some(now) = now.get(&view.id()) {
                        *view = now.clone();
                    }
                }
                self.list[index] = before;
            }
            None => self.list.insert(index.min(self.list.len()), before),
        }
        true
    }

    /// Undoes the changes back to this one, unless it is undone already
    pub fn undo_to(&mut self, step: u64) {
        while self.history.last().is_some_and(|last| last.id >= step) {
            self.undo();
        }
    }

    /// Opens the tab at `index`, if there is one
    pub fn open_tab(&mut self, index: usize) {
        let workspace = self.current_mut();
        if index < workspace.tabs.len() {
            workspace.active = index;
        }
    }

    /// Adds a tab after the others, one of the app's or an empty one, and opens it
    pub fn add_tab(&mut self, tab: Option<DefaultTab>) {
        self.remember();
        self.push_tab(tab);
    }

    fn push_tab(&mut self, tab: Option<DefaultTab>) {
        let id = TabId::Own(self.take_id());
        let workspace = self.current_mut();
        let mut added = match tab {
            // Under its own name when it isn't there, to follow the app's
            Some(tab) => {
                let ready = Tab::ready(workspace.id, tab);
                if workspace.tabs.iter().any(|t| t.id == ready.id) {
                    ready.copied(workspace.id, id)
                } else {
                    ready
                }
            }
            None => Tab {
                id,
                name: "Tab".to_owned(),
                icon: None,
                copy_of: None,
                tree: Tree::empty(tree_id(workspace.id, id)),
                maximized: None,
                map: MapOverlays::default(),
                changed: false,
            },
        };
        added.name = workspace.unique_name(&added.name);
        workspace.tabs.push(added);
        workspace.active = workspace.tabs.len() - 1;
    }

    /// A copy of a tab right after it, opened
    pub fn duplicate_tab(&mut self, index: usize) {
        self.remember();
        let id = TabId::Own(self.take_id());
        let workspace = self.current_mut();
        let mut copy = workspace.tabs[index].copied(workspace.id, id);
        copy.name = workspace.unique_name(&copy.name);
        workspace.tabs.insert(index + 1, copy);
        workspace.active = index + 1;
    }

    /// A tab as it started
    pub fn reset_tab(&mut self, index: usize) {
        let Some(mut start) = self.current().start_of(index) else {
            return;
        };
        self.remember();
        start.views_mut().for_each(View::renew);
        self.current_mut().tabs[index] = start;
    }

    pub fn rename_tab(&mut self, index: usize, name: String) {
        if self.current().tabs[index].name != name {
            self.remember();
            self.current_mut().tabs[index].name = name;
        }
    }

    pub fn set_tab_icon(&mut self, index: usize, icon: Option<String>) {
        self.remember();
        self.current_mut().tabs[index].icon = icon;
    }

    /// Closes a tab, unless it is the last one. The step to undo.
    pub fn close_tab(&mut self, index: usize) -> Option<u64> {
        if self.current().tabs.len() < 2 {
            return None;
        }
        let step = self.remember();
        let workspace = self.current_mut();
        workspace.tabs.remove(index);
        if workspace.active > index || workspace.active == workspace.tabs.len() {
            workspace.active = workspace.active.saturating_sub(1);
        }
        Some(step)
    }

    /// Moves a tab to another place, keeping the open one open
    pub fn reorder_tab(&mut self, from: usize, to: usize) {
        if from == to {
            return;
        }
        self.remember();
        let workspace = self.current_mut();
        let open = workspace.tab().id;
        let tab = workspace.tabs.remove(from);
        workspace.tabs.insert(to.min(workspace.tabs.len()), tab);
        workspace.active = (workspace.tabs.iter())
            .position(|tab| tab.id == open)
            .unwrap_or(0);
    }

    /// Moves a panel of the open tab to another one
    pub fn move_pane(&mut self, tile: TileId, to: usize) {
        let workspace = self.current();
        if to == workspace.active || to >= workspace.tabs.len() {
            return;
        }
        let Some(view) = workspace.tab().tree.tiles.get_pane(&tile).cloned() else {
            return;
        };
        self.remember();
        let workspace = self.current_mut();
        workspace.tab_mut().tree.remove_recursively(tile);
        let target = &mut workspace.tabs[to];
        // A panel added beside a group shown alone would stay unseen
        target.maximized = None;
        if panel_tree::panes(&target.tree).contains(&view.pane) {
            panel_tree::show_pane(&mut target.tree, view.pane);
        } else {
            panel_tree::add_pane(&mut target.tree, None, view);
        }
    }
}

#[cfg(test)]
mod tests {
    use dronerefly_flight_views::panels::map::ColorBy;

    use super::*;

    fn names(workspaces: &Workspaces) -> Vec<&str> {
        let tabs = workspaces.current().tabs.iter();
        tabs.map(|tab| tab.name.as_str()).collect()
    }

    /// A flight of a log of this format
    fn flight(format: &str) -> Arc<FlightLog> {
        use dronerefly_model::{FlightData, Frames, LogMeta};
        let mut meta = LogMeta::default();
        meta.source.format = format.to_owned();
        let frames = Frames {
            t: vec![0.0, 1.0],
            ..Frames::default()
        };
        Arc::new(FlightLog::new(FlightData::from_frames(meta, frames)))
    }

    fn saved_and_loaded(workspaces: &Workspaces) -> Workspaces {
        let json = serde_json::to_string(&workspaces.to_save()).unwrap();
        let back: Workspaces = serde_json::from_str(&json).unwrap();
        back.loaded().unwrap()
    }

    fn remove(workspaces: &mut Workspaces, pane: Pane) {
        let tree = &mut workspaces.tab_mut().tree;
        let tile = panel_tree::find(tree, pane).unwrap();
        tree.remove_recursively(tile);
    }

    #[test]
    fn a_flight_opens_the_workspace_of_its_log() {
        let mut workspaces = Workspaces::default();
        let (dji, fpv) = (flight("DJI flight record"), flight("Blackbox log"));
        workspaces.set_flight(Some(&fpv));
        assert_eq!(workspaces.current().name(), "FPV");
        assert_eq!(
            names(&workspaces),
            [
                "Flight",
                "Controls",
                "Filters",
                "PID tuning",
                "Motors and power",
                "Data"
            ]
        );
        workspaces.open_tab(3);
        workspaces.set_flight(Some(&dji));
        assert_eq!(workspaces.current().name(), "Camera drone");
        // Each keeps its open tab
        workspaces.set_flight(Some(&fpv));
        assert_eq!(workspaces.tab().name, "PID tuning");
    }

    #[test]
    fn the_workspace_chosen_for_a_kind_of_log_opens_with_the_next_one() {
        let mut workspaces = Workspaces::default();
        let (dji, fpv) = (flight("DJI flight record"), flight("Blackbox log"));
        workspaces.set_flight(Some(&dji));
        workspaces.add("Inspection".to_owned());
        workspaces.set_flight(Some(&fpv));
        assert_eq!(workspaces.current().name(), "FPV");
        let mut workspaces = saved_and_loaded(&workspaces);
        workspaces.set_flight(Some(&dji));
        assert_eq!(workspaces.current().name(), "Inspection");
        // Deleted, the app's is back; undone, it opens again
        let step = workspaces.delete().unwrap();
        assert_eq!(workspaces.current().name(), "Camera drone");
        workspaces.undo_to(step);
        workspaces.set_flight(Some(&fpv));
        workspaces.set_flight(Some(&dji));
        assert_eq!(workspaces.current().name(), "Inspection");
    }

    #[test]
    fn a_new_workspace_is_a_copy_that_leaves_the_first_alone() {
        let mut workspaces = Workspaces::default();
        assert_eq!(workspaces.new_name(), "Camera drone 2");
        remove(&mut workspaces, Pane::Events);
        workspaces.add("Mine".to_owned());
        assert!(workspaces.current().is_own() && !workspaces.current().changed());
        assert!(!panel_tree::panes(&workspaces.tab().tree).contains(&Pane::Events));
        remove(&mut workspaces, Pane::Details);
        assert!(workspaces.current().changed());
        workspaces.reset();
        // As it was made, not as the app's
        let panes = panel_tree::panes(&workspaces.tab().tree);
        assert!(panes.contains(&Pane::Details) && !panes.contains(&Pane::Events));
        assert!(!workspaces.current().changed());
        let ids = |workspace: &Workspace| -> Vec<ViewId> {
            let views = workspace.tabs.iter().flat_map(Tab::views);
            views.map(View::id).collect()
        };
        let others = ids(&workspaces.list[0]);
        assert!(ids(workspaces.current())
            .iter()
            .all(|id| !others.contains(id)));
    }

    #[test]
    fn a_workspace_comes_back_from_its_file() {
        let mut workspaces = Workspaces::default();
        workspaces.set_flight(Some(&flight("Blackbox log")));
        workspaces.tab_mut().change_maps(|map| map.legend = false);
        remove(&mut workspaces, Pane::Events);
        workspaces.rename_tab(1, "Mine".to_owned());
        workspaces.add_tab(None);
        let contents = |workspaces: &Workspaces| -> Vec<String> {
            workspaces
                .current()
                .tabs
                .iter()
                .map(Tab::contents)
                .collect()
        };
        let before = contents(&workspaces);
        let bytes = workspaces.export().write().unwrap();
        let name = workspaces.import(WorkspaceFile::read(&bytes).unwrap());
        assert_eq!(
            (name.as_str(), workspaces.current().is_own()),
            ("FPV 2", true)
        );
        assert_eq!(contents(&workspaces), before);
        assert_eq!(
            workspaces.tab().default_tab(),
            Some(DefaultTab::FlightByAttitude)
        );
        assert!(!workspaces.current().changed());
        assert!(saved_and_loaded(&workspaces).current().is_own());
    }

    #[test]
    fn a_file_of_another_version_opens_without_what_is_unknown() {
        let json = r#"{"dronerefly_workspace": 1, "name": " ", "tabs": [{
            "name": "One", "from": "from_the_future",
            "panels": {"row": [
                {"share": -5, "of": {"panel": "map"}},
                {"share": 1, "of": {"group": {"open": 9, "panels": [{"panel": "gone"}]}}}
            ]}
        }]}"#;
        let mut workspaces = Workspaces::default();
        let file = WorkspaceFile::read(json.as_bytes()).unwrap();
        assert_eq!(workspaces.import(file), "Workspace");
        assert_eq!(panel_tree::panes(&workspaces.tab().tree), [Pane::Map]);
        assert_eq!(workspaces.tab().default_tab(), None);
        panel_tree::simplify(&mut workspaces.tab_mut().tree);
        assert!(panel_tree::show(
            &mut workspaces.tab_mut().tree,
            None,
            |_| { true }
        ));
    }

    #[test]
    fn the_apps_workspaces_are_neither_renamed_nor_deleted() {
        let mut workspaces = Workspaces::default();
        workspaces.rename("Mine".to_owned());
        assert_eq!(workspaces.current().name(), "Camera drone");
        assert!(workspaces.delete().is_none());
    }

    #[test]
    fn a_reset_is_undone() {
        let mut workspaces = Workspaces::default();
        assert!(!workspaces.current().changed());
        remove(&mut workspaces, Pane::Events);
        workspaces.close_tab(2);
        let step = workspaces.reset();
        assert_eq!(workspaces.current().tabs.len(), 6);
        assert!(!workspaces.current().changed());
        workspaces.undo_to(step);
        assert_eq!(workspaces.current().tabs.len(), 5);
        assert!(!panel_tree::panes(&workspaces.tab().tree).contains(&Pane::Events));
        // Already undone: the change before it stays
        workspaces.undo_to(step);
        assert_eq!(workspaces.current().tabs.len(), 5);
    }

    #[test]
    fn undoing_a_change_of_the_panels_keeps_what_they_show() {
        let mut workspaces = Workspaces::default();
        let map = workspaces.tab().map;
        for view in workspaces.tab_mut().views_mut() {
            view.settle(map, &Default::default(), &Default::default());
        }
        let before = workspaces.tab().tree.clone();
        remove(&mut workspaces, Pane::Events);
        workspaces.remember_panels(before, None);
        workspaces.tab_mut().change_maps(|map| map.legend = false);
        assert!(workspaces.undo());
        assert!(panel_tree::panes(&workspaces.tab().tree).contains(&Pane::Events));
        assert!(!workspaces.tab().maps()[0].1.legend);
        assert!(!workspaces.undo());
    }

    #[test]
    fn a_tab_left_as_it_was_follows_the_apps_and_one_changed_stays() {
        let mut workspaces = Workspaces::default();
        // As if another version had made both without their events
        let mut old = workspaces.to_save();
        remove(&mut old, Pane::Events);
        let back = old.clone().loaded().unwrap();
        assert!(panel_tree::panes(&back.tab().tree).contains(&Pane::Events));
        old.tab_mut().changed = true;
        let back = old.loaded().unwrap();
        assert!(!panel_tree::panes(&back.tab().tree).contains(&Pane::Events));
        // Told as it is saved
        remove(&mut workspaces, Pane::Events);
        let back = saved_and_loaded(&workspaces);
        assert!(!panel_tree::panes(&back.tab().tree).contains(&Pane::Events));
    }

    #[test]
    fn a_tab_the_app_gains_comes_in_and_one_closed_stays_closed() {
        let mut workspaces = Workspaces::default();
        workspaces.close_tab(2);
        let mut saved = workspaces.to_save();
        // Sensors, unknown to the version that saved it
        let workspace = saved.current_mut();
        let sensors = TabId::App(DefaultTab::Sensors);
        workspace.tabs.retain(|tab| tab.id != sensors);
        workspace.given.retain(|tab| *tab != DefaultTab::Sensors);
        let back = saved.loaded().unwrap();
        assert_eq!(
            names(&back),
            ["Flight", "Trajectory", "Sensors", "Controls", "Data"]
        );
        // Battery, closed, is offered first
        assert_eq!(back.current().ready_made()[0], DefaultTab::Battery);
    }

    #[test]
    fn a_tab_that_replaces_another_takes_its_place_but_not_one_changed() {
        let (old, new) = (DefaultTab::Controls, DefaultTab::ControlsByAttitude);
        for changed in [false, true] {
            let mut saved = Workspaces::default();
            saved.open(WorkspaceId::App(LogKind::Autopilot));
            let workspace = saved.current_mut();
            let count = workspace.tabs.len();
            let index = (workspace.tabs.iter())
                .position(|tab| tab.id == TabId::App(new))
                .unwrap();
            workspace.tabs[index] = Tab::ready(workspace.id, old);
            workspace.tabs[index].changed = changed;
            workspace.active = index;
            workspace.given = vec![old];
            workspace.update();
            let kept = if changed { old } else { new };
            assert_eq!(workspace.tabs.len(), count);
            assert_eq!(workspace.tabs[index].id, TabId::App(kept));
            assert_eq!(workspace.active, index);
            // Closed, it doesn't come back in the new one's place
            workspace.tabs.remove(index);
            workspace.given = vec![old];
            workspace.active = 0;
            workspace.update();
            assert_eq!(workspace.tabs.len(), count - 1);
        }
    }

    #[test]
    fn a_tab_closed_comes_back_from_the_ready_made_ones() {
        let mut workspaces = Workspaces::default();
        let titles = |workspaces: &Workspaces| -> Vec<&str> {
            let tabs = workspaces.current().ready_made().into_iter();
            tabs.map(DefaultTab::title).collect()
        };
        assert_eq!(
            titles(&workspaces),
            ["Filters", "PID tuning", "Motors and power"]
        );
        workspaces.close_tab(2);
        workspaces.add_tab(Some(DefaultTab::Battery));
        assert_eq!(workspaces.tab().id, TabId::App(DefaultTab::Battery));
        assert_eq!(titles(&workspaces).len(), 3);
    }

    #[test]
    fn tabs_have_their_own_names() {
        let tabs = [
            Some(DefaultTab::Flight),
            Some(DefaultTab::Flight),
            None,
            None,
        ];
        let workspaces = Workspaces::of(&tabs);
        assert_eq!(names(&workspaces), ["Flight", "Flight 2", "Tab", "Tab 2"]);
        assert_eq!(workspaces.current().active, 3);
    }

    #[test]
    fn the_last_tab_stays() {
        let mut workspaces = Workspaces::of(&[Some(DefaultTab::Flight)]);
        assert!(workspaces.close_tab(0).is_none());
        assert_eq!(workspaces.current().tabs.len(), 1);
    }

    #[test]
    fn closing_a_tab_then_undoing_puts_it_back() {
        let tabs = [Some(DefaultTab::Flight), Some(DefaultTab::Battery), None];
        let mut workspaces = Workspaces::of(&tabs);
        workspaces.open_tab(1);
        let step = workspaces.close_tab(1).unwrap();
        assert_eq!(names(&workspaces), ["Flight", "Tab"]);
        // The next one opens
        assert_eq!(workspaces.current().active, 1);
        workspaces.undo_to(step);
        assert_eq!(names(&workspaces), ["Flight", "Battery", "Tab"]);
        assert_eq!(workspaces.current().active, 1);
    }

    #[test]
    fn reordering_keeps_the_open_tab() {
        let tabs = [Some(DefaultTab::Flight), Some(DefaultTab::Battery), None];
        let mut workspaces = Workspaces::of(&tabs);
        workspaces.open_tab(0);
        workspaces.reorder_tab(0, 2);
        assert_eq!(names(&workspaces), ["Battery", "Tab", "Flight"]);
        assert_eq!(workspaces.current().active, 2);
    }

    #[test]
    fn a_panel_moves_to_another_tab() {
        let mut workspaces = Workspaces::of(&[Some(DefaultTab::Flight), None]);
        workspaces.open_tab(0);
        let tile = panel_tree::find(&workspaces.tab().tree, Pane::Map).unwrap();
        workspaces.move_pane(tile, 1);
        let tabs = &workspaces.current().tabs;
        assert!(!panel_tree::panes(&tabs[0].tree).contains(&Pane::Map));
        assert_eq!(panel_tree::panes(&tabs[1].tree), [Pane::Map]);
    }

    #[test]
    fn a_copy_of_a_tab_has_views_of_its_own_with_the_same_options() {
        let mut workspaces = Workspaces::of(&[Some(DefaultTab::Flight)]);
        let map = MapOverlays {
            legend: false,
            ..MapOverlays::default()
        };
        for view in workspaces.tab_mut().views_mut() {
            view.settle(map, &Default::default(), &Default::default());
        }
        workspaces.duplicate_tab(0);
        let [of, copy] = [0, 1].map(|tab| workspaces.current().tabs[tab].maps()[0]);
        assert_ne!(of.0, copy.0);
        assert_eq!((of.1, copy.1), (map, map));
        // Its own, with the icon of the first
        assert!(workspaces.current().start_of(1).is_none());
        assert_eq!(workspaces.tab().default_tab(), Some(DefaultTab::Flight));
    }

    #[test]
    fn unknown_panels_are_dropped() {
        let workspaces = Workspaces::default();
        let mut saved = workspaces.to_save();
        saved.tab_mut().changed = true;
        let json = serde_json::to_string(&saved).unwrap();
        let json = json.replace("\"events\"", "\"from_the_future\"");
        let back: Workspaces = serde_json::from_str(&json).unwrap();
        let back = back.loaded().unwrap();
        assert!(back.tab().views().all(|view| view.pane != Pane::Unknown));
        assert!(!panel_tree::panes(&back.tab().tree).contains(&Pane::Events));
    }

    #[test]
    fn resetting_a_tab_brings_back_its_map() {
        let mut workspaces = Workspaces::of(&[Some(DefaultTab::Data)]);
        assert!(!workspaces.current().tab_changed(0));
        for view in workspaces.tab_mut().views_mut() {
            view.settle(
                DefaultTab::Data.map(),
                &Default::default(),
                &Default::default(),
            );
        }
        // What a view starts with is no change
        assert!(!workspaces.current().tab_changed(0));
        workspaces.tab_mut().change_maps(|map| map.three_d = true);
        assert!(workspaces.current().tab_changed(0));
        workspaces.reset_tab(0);
        assert_eq!(workspaces.tab().map, DefaultTab::Data.map());
        assert_eq!(workspaces.tab().maps()[0].1, DefaultTab::Data.map());
    }

    #[test]
    fn another_version_starts_again() {
        let workspaces = Workspaces {
            version: VERSION + 1,
            ..Workspaces::default()
        };
        assert!(workspaces.loaded().is_none());
    }

    #[test]
    fn a_tab_colors_its_track_by_its_subject() {
        assert_eq!(DefaultTab::Flight.map().colors, ColorBy::Speed);
        assert_eq!(DefaultTab::Trajectory.map().colors, ColorBy::Height);
        assert_eq!(DefaultTab::Sensors.map().colors, ColorBy::Signal);
    }
}
