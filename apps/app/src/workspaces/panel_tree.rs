//! The tree of a tab's panels, apart from how it is drawn: what is in it, how it is kept tidy,
//! what shows for a flight, and where a panel is added

use dronerefly_flight_views::panels::{Pane, View};
use egui_tiles::{LinearDir, SimplificationOptions, TileId, Tiles};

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
pub fn simplification() -> SimplificationOptions {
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
    pub const ALL: [Place; 3] = [Place::Right, Place::Below, Place::Tab];

    pub fn title(self) -> &'static str {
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

#[cfg(test)]
mod tests {
    use dronerefly_flight_views::panels::charts;

    use super::*;
    use crate::workspaces::default_tabs::DefaultTab;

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
        assert_eq!(shown(&tree).len(), 5);
    }

    #[test]
    fn a_flight_without_positions_shows_the_attitude_in_place_of_the_map() {
        let mut tree = tree(DefaultTab::FlightByAttitude);
        show(&mut tree, None, |pane| pane != Pane::Map);
        let shown = shown(&tree);
        assert!(shown.contains(&Pane::Attitude) && !shown.contains(&Pane::Map));
    }
}
