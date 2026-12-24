//! A workspace as a file, to keep it apart or give it to someone: its name, its tabs, how their
//! panels are arranged and what they show. Nothing of the flights. In the app's own terms, not
//! those of its tiles, so that a file outlives a change of them.

use egui_tiles::{Container, LinearDir, Tile, TileId, Tiles, Tree};
use serde::{Deserialize, Serialize};

use dronerefly_flight_views::panels::map::MapOverlays;
use dronerefly_flight_views::panels::View;

/// The version of the files written, the last one read
const VERSION: u32 = 1;

/// How the name of a file ends
pub const SUFFIX: &str = ".workspace.json";

/// Whether a file dropped or opened as a log is a workspace, by its name: a browser may have
/// numbered it, `Mine.workspace (1).json`
pub fn is_named(name: &str) -> bool {
    name.ends_with(".json") && name.contains(".workspace")
}

/// A workspace in a file
#[derive(Serialize, Deserialize)]
pub struct WorkspaceFile {
    /// Tells the file from any other JSON
    dronerefly_workspace: u32,
    pub name: String,
    pub tabs: Vec<TabFile>,
}

/// A tab in a file
#[derive(Serialize, Deserialize)]
pub struct TabFile {
    pub name: String,
    /// The icon chosen for it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The app's tab it comes from, for its icon: left out when this version doesn't have it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<serde_json::Value>,
    /// What a map added to it shows
    #[serde(default)]
    pub map: MapOverlays,
    /// None for an empty tab
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panels: Option<Panels>,
}

/// Panels and how they share their room
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Panels {
    Panel(Box<View>),
    /// Side by side
    Row(Vec<Share>),
    /// One above the other
    Column(Vec<Share>),
    Grid(Vec<Panels>),
    /// One shown at a time
    Group {
        #[serde(default)]
        open: usize,
        panels: Vec<Panels>,
    },
}

/// Panels and their share of the room
#[derive(Serialize, Deserialize)]
pub struct Share {
    share: f32,
    of: Panels,
}

impl WorkspaceFile {
    pub fn new(name: String, tabs: Vec<TabFile>) -> Self {
        WorkspaceFile {
            dronerefly_workspace: VERSION,
            name,
            tabs,
        }
    }

    pub fn write(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec_pretty(self)
            .map_err(|error| format!("Could not export the workspace: {error}"))
    }

    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Version {
            dronerefly_workspace: u32,
        }
        let Version {
            dronerefly_workspace: version,
        } = serde_json::from_slice(bytes).map_err(|_| "This file isn't a workspace.".to_owned())?;
        if version > VERSION {
            return Err("This workspace was made by a newer version of the app.".to_owned());
        }
        let file: Self = serde_json::from_slice(bytes)
            .map_err(|error| format!("This workspace can't be read: {error}"))?;
        if file.tabs.is_empty() {
            return Err("This workspace has no tabs.".to_owned());
        }
        Ok(file)
    }

    /// The name of its file, without what a file system refuses
    pub fn file_name(&self) -> String {
        let name: String = (self.name.chars())
            .map(|c| match c {
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
                c if c.is_control() => '-',
                c => c,
            })
            .collect();
        format!("{name}{SUFFIX}")
    }
}

impl Panels {
    /// Those of a tree, none when it is empty
    pub fn of(tree: &Tree<View>) -> Option<Panels> {
        fn read(tiles: &Tiles<View>, id: TileId) -> Option<Panels> {
            let all = |ids: &[TileId]| ids.iter().filter_map(|&id| read(tiles, id)).collect();
            Some(match tiles.get(id)? {
                Tile::Pane(view) => Panels::Panel(Box::new(view.clone())),
                Tile::Container(Container::Tabs(tabs)) => Panels::Group {
                    open: (tabs.children.iter())
                        .position(|&child| Some(child) == tabs.active)
                        .unwrap_or(0),
                    panels: all(&tabs.children),
                },
                Tile::Container(Container::Linear(linear)) => {
                    let shares = (linear.children.iter())
                        .filter_map(|&child| {
                            Some(Share {
                                share: linear.shares[child],
                                of: read(tiles, child)?,
                            })
                        })
                        .collect();
                    match linear.dir {
                        LinearDir::Horizontal => Panels::Row(shares),
                        LinearDir::Vertical => Panels::Column(shares),
                    }
                }
                Tile::Container(Container::Grid(grid)) => {
                    let ids: Vec<TileId> = grid.children().copied().collect();
                    Panels::Grid(all(&ids))
                }
            })
        }
        read(&tree.tiles, tree.root?)
    }

    /// Their tree, under `id`
    pub fn tree(self, id: egui::Id) -> Tree<View> {
        fn insert(tiles: &mut Tiles<View>, panels: Panels) -> TileId {
            match panels {
                Panels::Panel(view) => tiles.insert_pane(*view),
                Panels::Group { open, panels } => {
                    let ids: Vec<TileId> = panels.into_iter().map(|p| insert(tiles, p)).collect();
                    let open = ids.get(open).copied();
                    let group = tiles.insert_tab_tile(ids);
                    if let (Some(Tile::Container(Container::Tabs(tabs))), Some(open)) =
                        (tiles.get_mut(group), open)
                    {
                        tabs.set_active(open);
                    }
                    group
                }
                Panels::Grid(panels) => {
                    let ids = panels.into_iter().map(|p| insert(tiles, p)).collect();
                    tiles.insert_grid_tile(ids)
                }
                Panels::Row(shares) => {
                    let (ids, shares) = insert_shares(tiles, shares);
                    let tile = tiles.insert_horizontal_tile(ids.clone());
                    set_shares(tiles, tile, &ids, &shares);
                    tile
                }
                Panels::Column(shares) => {
                    let (ids, shares) = insert_shares(tiles, shares);
                    let tile = tiles.insert_vertical_tile(ids.clone());
                    set_shares(tiles, tile, &ids, &shares);
                    tile
                }
            }
        }
        fn insert_shares(tiles: &mut Tiles<View>, shares: Vec<Share>) -> (Vec<TileId>, Vec<f32>) {
            (shares.into_iter())
                .map(|Share { share, of }| (insert(tiles, of), share))
                .unzip()
        }
        fn set_shares(tiles: &mut Tiles<View>, tile: TileId, ids: &[TileId], shares: &[f32]) {
            if let Some(Tile::Container(Container::Linear(linear))) = tiles.get_mut(tile) {
                for (&id, &share) in ids.iter().zip(shares) {
                    // A file edited by hand can say anything
                    let share = if share.is_finite() { share } else { 1.0 };
                    linear.shares.set_share(id, share.clamp(0.01, 1000.0));
                }
            }
        }
        let mut tiles = Tiles::default();
        let root = insert(&mut tiles, self);
        Tree::new(id, root, tiles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_workspace_of_a_known_version_is_read() {
        let error = |json: &str| WorkspaceFile::read(json.as_bytes()).err().unwrap();
        assert_eq!(error("DJI"), "This file isn't a workspace.");
        assert_eq!(error(r#"{"name": "a"}"#), "This file isn't a workspace.");
        assert!(error(r#"{"dronerefly_workspace": 2, "tabs": 3}"#).contains("newer"));
        assert!(
            error(r#"{"dronerefly_workspace": 1, "name": "a", "tabs": []}"#).contains("no tabs")
        );
        assert!(error(r#"{"dronerefly_workspace": 1, "name": "a"}"#).contains("can't be read"));
    }

    #[test]
    fn a_file_is_named_after_its_workspace() {
        let file = WorkspaceFile::new("Vol: été/hiver".to_owned(), Vec::new());
        assert_eq!(file.file_name(), "Vol- été-hiver.workspace.json");
        assert!(is_named(&file.file_name()) && is_named("Mine.workspace (1).json"));
        assert!(!is_named("flight.json"));
    }
}
