//! What the environment asks for at launch, `VIEWER_*`: visual checks without a person

use dronerefly_flight_views::panels::map::{MapSources, TileServer};

use super::screenshot::Screenshot;
use super::{Done, ViewerApp};
use crate::content::State;
use crate::dialogs::settings::Layers;
use crate::platform::files;
use crate::workspaces::{Tab, Workspaces};

/// What the Mapbox token is used for: `VIEWER_MAPBOX_LAYERS`, the names of `satellite` and `map`,
/// or neither for the trees alone
pub fn layers(kept: Layers) -> Layers {
    std::env::var("VIEWER_MAPBOX_LAYERS").map_or(kept, |names| Layers {
        satellite: names.contains("satellite"),
        map: names.contains("map"),
    })
}

/// The map's tiles the environment asks for at launch: `VIEWER_MAP=none` for none, as a host
/// that makes no outside request, and `VIEWER_IMAGERY` for an imagery server's URL
pub fn map(mut map: MapSources, layers: Layers) -> MapSources {
    if std::env::var("VIEWER_MAP").as_deref() == Ok("none") {
        return MapSources::none();
    }
    // A Mapbox token, as one set in the settings
    if let Ok(token) = std::env::var("VIEWER_MAPBOX") {
        map = crate::dialogs::settings::mapbox_sources(&token, layers);
    }
    if let Ok(url) = std::env::var("VIEWER_IMAGERY") {
        map.imagery = Some(TileServer::new(
            url.clone(),
            crate::dialogs::settings::host_of(&url),
        ));
    }
    map
}

/// The tabs of every workspace: the one a capture shows depends on its flight
pub fn every_tab(workspaces: &mut Workspaces) -> impl Iterator<Item = &mut Tab> {
    (workspaces.list_mut().iter_mut()).flat_map(|workspace| &mut workspace.tabs)
}

/// What the environment asks for at launch, to look at the viewer in a given state
pub fn state(mut state: State) -> State {
    use std::env::var_os;

    if let Some(units) = var_os("VIEWER_UNITS")
        .and_then(|u| dronerefly_flight_views::units::Units::from_name(u.to_str()?))
    {
        state.units = units;
    }
    // The serial numbers hidden, as by the setting
    if var_os("VIEWER_HIDE_SERIALS").is_some() {
        state.hide_serials = true;
    }
    // The axes of each stick: mode1 to mode4
    if let Some(mode) = var_os("VIEWER_STICK_MODE").and_then(|m| m.into_string().ok()) {
        use dronerefly_flight_views::StickMode;
        state.stick_mode = StickMode::ALL
            .into_iter()
            .find(|m| format!("{m:?}").eq_ignore_ascii_case(&mode))
            .unwrap_or_default();
    }
    // The world far out flat, in Mercator, or on the globe
    if let Some(projection) = var_os("VIEWER_PROJECTION") {
        state.map_projection = if projection == "mercator" {
            dronerefly_flight_views::panels::map::Projection::Mercator
        } else {
            dronerefly_flight_views::panels::map::Projection::Globe
        };
    }
    // Whether the trees show, with a Mapbox token
    if let Some(trees) = var_os("VIEWER_TREES") {
        state.map_trees = trees != "0";
    }
    // Whether the buildings have windows
    if let Some(windows) = var_os("VIEWER_BUILDING_WINDOWS") {
        state.map_windows = windows != "0";
    }
    // Whether the buildings cast shadows
    if let Some(shadows) = var_os("VIEWER_SHADOWS") {
        state.map_shadows = shadows != "0";
    }
    // The land as a map, or as aerial imagery
    if let Some(basemap) = var_os("VIEWER_BASEMAP") {
        state.map_basemap = if basemap == "map" {
            dronerefly_flight_views::panels::map::Basemap::Map
        } else {
            dronerefly_flight_views::panels::map::Basemap::Satellite
        };
    }
    // The light of the scene: auto, dawn, day, dusk or night
    if let Some(lighting) = var_os("VIEWER_LIGHTING").and_then(|l| l.into_string().ok()) {
        use dronerefly_flight_views::panels::map::Lighting;
        state.map_lighting = Lighting::ALL
            .into_iter()
            .find(|l| format!("{l:?}").eq_ignore_ascii_case(&lighting))
            .unwrap_or_default();
    }
    // The telemetry under the map, in its order, by the values' ids: `height,agl,wind`
    if let Some(values) = var_os("VIEWER_TELEMETRY").and_then(|v| v.into_string().ok()) {
        state.map_telemetry = values
            .split(',')
            .filter_map(dronerefly_flight_views::panels::map::MapValue::from_id)
            .collect();
    }
    // The 3D camera: free, follow, fpv or pilot
    if let Some(camera) = var_os("VIEWER_CAMERA").and_then(|c| c.into_string().ok()) {
        state.map_camera = match camera.as_str() {
            "follow" => dronerefly_flight_views::panels::map::MapCamera::Follow,
            "fpv" => dronerefly_flight_views::panels::map::MapCamera::Fpv,
            "pilot" => dronerefly_flight_views::panels::map::MapCamera::Pilot,
            _ => dronerefly_flight_views::panels::map::MapCamera::Free,
        };
    }
    // A workspace of the app's tabs, by their names, `empty` for an empty one, the last one open
    if let Some(names) = var_os("VIEWER_TABS").and_then(|n| n.into_string().ok()) {
        use crate::workspaces::default_tabs::DefaultTab;
        let tabs: Vec<_> = names
            .split(',')
            .map(|name| {
                DefaultTab::ALL
                    .into_iter()
                    .find(|tab| tab.title().eq_ignore_ascii_case(name))
            })
            .collect();
        state.workspaces = Some(Workspaces::of(&tabs));
    }
    // The app's workspaces, the tab of this name open in the flight's
    if let Some(tab) = var_os("VIEWER_TAB").and_then(|t| t.into_string().ok()) {
        let mut workspaces = Workspaces::default();
        workspaces.opening = Some(tab);
        state.workspaces = Some(workspaces);
    }
    // What the track's colors show, in every tab: speed, height, agl, distance, battery,
    // signal, satellites or time
    if let Some(colors) = var_os("VIEWER_COLORS").and_then(|c| c.into_string().ok()) {
        if let Ok(colors) = serde_json::from_value(serde_json::Value::String(colors)) {
            for tab in every_tab(state.workspaces.get_or_insert_default()) {
                tab.change_maps(|map| map.colors = colors);
            }
        }
    }
    // The group of a panel shown alone, in every tab that has it
    if let Some(pane) = var_os("VIEWER_MAXIMIZE").and_then(|p| p.into_string().ok()) {
        let pane = dronerefly_flight_views::panels::Pane::from(pane);
        for tab in every_tab(state.workspaces.get_or_insert_default()) {
            // Each panel in its group, as once drawn
            crate::workspaces::panel_tree::simplify(&mut tab.tree);
            tab.maximized = crate::workspaces::panel_tree::find(&tab.tree, pane)
                .and_then(|tile| tab.tree.tiles.parent_of(tile));
        }
    }
    if let Some(choice) = var_os("VIEWER_THEME")
        .and_then(|t| dronerefly_flight_views::theme::Choice::from_name(t.to_str()?))
    {
        state.theme = choice;
    }
    state
}

impl ViewerApp {
    /// `VIEWER_OPEN` (a log), `VIEWER_AT` (seconds), `VIEWER_ZOOM` (the map nearer or farther
    /// by a factor), `VIEWER_SNAPSHOT` (an image of the flight
    /// shown large, from 0), `VIEWER_PLAY` (seconds of playback before the shot), `VIEWER_SETTINGS`
    /// (the settings open on `general`, `map` or `key`) and `VIEWER_SCREENSHOT` (a PNG, then
    /// quit): visual checks without a person
    pub fn launch_options(&mut self) {
        use std::env::var_os;

        if let Some(path) = var_os("VIEWER_OPEN") {
            let path = std::path::PathBuf::from(path);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            let id = self.start_loading(name, "Reading the file");
            let read = files::read(path);
            self.jobs.spawn(async move { Done::Read(id, read.await) });
        }
        self.open_at = var_os("VIEWER_AT").and_then(|t| t.to_str()?.parse().ok());
        self.open_snapshot = var_os("VIEWER_SNAPSHOT").and_then(|n| n.to_str()?.parse().ok());
        if let Some(page) = var_os("VIEWER_SETTINGS") {
            self.settings.page = match page.to_str() {
                Some("map") => crate::dialogs::settings::Page::Map,
                Some("key") => crate::dialogs::settings::Page::Key,
                _ => crate::dialogs::settings::Page::General,
            };
            self.settings.open = true;
        }
        // The maps in 3D, or in 2D with 0
        if let Some(three_d) = var_os("VIEWER_3D") {
            let three_d = three_d != "0";
            for tab in every_tab(&mut self.content.workspaces) {
                tab.change_maps(|map| map.three_d = three_d);
            }
        }
        self.screenshot = Screenshot::asked();
    }
}
