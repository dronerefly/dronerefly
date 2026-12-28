//! What the environment asks for at launch, `VIEWER_*`: visual checks without a person

use dronerefly_flight_views::{MapSources, TileServer};

use super::screenshot::Screenshot;
use super::ViewerApp;
use crate::content::State;
use crate::dialogs::settings::Layers;
use crate::library::{Kept, Libraries, LibraryView};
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

    if let Some(units) =
        var_os("VIEWER_UNITS").and_then(|u| dronerefly_flight_views::Units::from_name(u.to_str()?))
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
            dronerefly_flight_views::Projection::Mercator
        } else {
            dronerefly_flight_views::Projection::Globe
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
            dronerefly_flight_views::Basemap::Map
        } else {
            dronerefly_flight_views::Basemap::Satellite
        };
    }
    // The light of the scene: auto, theme, dawn, day, dusk or night
    if let Some(lighting) = var_os("VIEWER_LIGHTING").and_then(|l| l.into_string().ok()) {
        use dronerefly_flight_views::Lighting;
        state.map_lighting = Lighting::ALL
            .into_iter()
            .find(|l| format!("{l:?}").eq_ignore_ascii_case(&lighting))
            .unwrap_or_default();
    }
    // The telemetry under the map, in its order, by the values' ids: `height,agl,wind`
    if let Some(values) = var_os("VIEWER_TELEMETRY").and_then(|v| v.into_string().ok()) {
        state.map_telemetry = values
            .split(',')
            .filter_map(dronerefly_flight_views::MapValue::from_id)
            .collect();
    }
    // The 3D camera: free, follow, fpv or pilot
    if let Some(camera) = var_os("VIEWER_CAMERA").and_then(|c| c.into_string().ok()) {
        state.map_camera = match camera.as_str() {
            "follow" => dronerefly_flight_views::MapCamera::Follow,
            "fpv" => dronerefly_flight_views::MapCamera::Fpv,
            "pilot" => dronerefly_flight_views::MapCamera::Pilot,
            _ => dronerefly_flight_views::MapCamera::Free,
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
        let pane = dronerefly_flight_views::Pane::from(pane);
        for tab in every_tab(state.workspaces.get_or_insert_default()) {
            // Each panel in its group, as once drawn
            crate::workspaces::panel_tree::simplify(&mut tab.tree);
            tab.maximized = crate::workspaces::panel_tree::find(&tab.tree, pane)
                .and_then(|tile| tab.tree.tiles.parent_of(tile));
        }
    }
    // The names of the maps; a capture is the same on every computer
    let language = var_os("VIEWER_LANGUAGE").and_then(|l| l.into_string().ok());
    let captured = Screenshot::asked().map(|_| "en".to_owned());
    if let Some(language) = language.or(captured) {
        dronerefly_flight_views::internal::set_map_language(&language);
    }
    if let Some(choice) =
        var_os("VIEWER_THEME").and_then(|t| dronerefly_flight_views::Theme::from_name(t.to_str()?))
    {
        state.theme = choice;
    }
    state
}

/// The user's libraries. A capture never has them: only the one in the folder `VIEWER_LIBRARY`, made
/// there if need be, with the features and rights of `VIEWER_LIBRARY_HAS` and
/// `VIEWER_LIBRARY_CAN`, after what `VIEWER_LIBRARY_IMPORT` names was added to it, and
/// `VIEWER_LIBRARY_CHOOSE` flights chosen, the first filters ticked with `VIEWER_LIBRARY_TICK`, the first one open with
/// `VIEWER_LIBRARY_PLAY` (`alone`: without the flights beside it). With `VIEWER_SESSION`, the one in memory that the web has. Without a folder, those of the server at `VIEWER_SERVER` that
/// `VIEWER_SERVER_TOKEN` opens, the first one being opened. And in the view `VIEWER_LIBRARY_VIEW` names: `overview` or `map`
pub fn libraries(ctx: &egui::Context, kept: impl FnOnce() -> Kept) -> Libraries {
    use std::env::var_os;

    let server = || std::env::var("VIEWER_SERVER").ok();
    let token = || std::env::var("VIEWER_SERVER_TOKEN").ok();
    let asked = match (var_os("VIEWER_LIBRARY"), server().zip(token())) {
        _ if var_os("VIEWER_SESSION").is_some() => Some(Libraries::in_memory(ctx, Kept::default())),
        (Some(folder), _) => Some(Libraries::only(ctx, folder.into())),
        (None, Some((address, token))) => Some(Libraries::of_server(ctx, &address, token)),
        (None, None) => None,
    };
    if let Some(mut libraries) = asked {
        libraries.first = crate::library::First {
            import: var_os("VIEWER_LIBRARY_IMPORT").map(Into::into),
            choose: (var_os("VIEWER_LIBRARY_CHOOSE"))
                .and_then(|n| n.to_str()?.parse().ok())
                .unwrap_or(0),
            tick: var_os("VIEWER_LIBRARY_TICK").is_some(),
            play: var_os("VIEWER_LIBRARY_PLAY").is_some(),
            // The map has the time to come before it goes
            after: std::time::Duration::from_secs(match var_os("VIEWER_SLIDE") {
                Some(_) => 3,
                None => 0,
            }),
            seen: None,
        };
        let alone = var_os("VIEWER_LIBRARY_PLAY").is_some_and(|how| how == "alone");
        libraries.column = alone.then_some(false);
        libraries.kept.view = match var_os("VIEWER_LIBRARY_VIEW") {
            Some(view) if view == "overview" => LibraryView::Overview,
            Some(view) if view == "map" => LibraryView::Map,
            _ => LibraryView::List,
        };
        return libraries;
    }
    if Screenshot::asked().is_some() {
        return Libraries::closed(ctx, Kept::default());
    }
    Libraries::new(ctx, kept())
}

impl ViewerApp {
    /// `VIEWER_OPEN` (a log), `VIEWER_AT` (seconds), `VIEWER_ZOOM` (the map nearer or farther
    /// by a factor), `VIEWER_SNAPSHOT` (an image of the flight
    /// shown large, from 0), `VIEWER_PLAY` (seconds of playback before the shot), `VIEWER_SETTINGS`
    /// (the settings open on `general`, `map`, `key` or `libraries`) and `VIEWER_SCREENSHOT` (a PNG, then
    /// quit): visual checks without a person
    pub fn launch_options(&mut self) {
        use std::env::var_os;

        // A log given as the app's argument, as file managers do
        let given = || std::env::args_os().nth(1);
        if let Some(path) = var_os("VIEWER_OPEN").or_else(given) {
            // From the folder the app was launched in
            let path = std::path::PathBuf::from(path);
            self.open_path(std::path::absolute(&path).unwrap_or(path));
        }
        self.open_at = var_os("VIEWER_AT").and_then(|t| t.to_str()?.parse().ok());
        // Between the library and the flight, as far as this part of the way
        self.desktop.slide.stop = var_os("VIEWER_SLIDE").and_then(|p| p.to_str()?.parse().ok());
        self.open_snapshot = var_os("VIEWER_SNAPSHOT").and_then(|n| n.to_str()?.parse().ok());
        if let Some(page) = var_os("VIEWER_SETTINGS") {
            self.settings.page = match page.to_str() {
                Some("map") => crate::dialogs::settings::Page::Map,
                Some("key") => crate::dialogs::settings::Page::Key,
                Some("libraries") => crate::dialogs::settings::Page::Libraries,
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
