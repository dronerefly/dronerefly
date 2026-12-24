//! The maps of the views, each with its camera and its tiles. A view added takes over the map of
//! one that left, where it was: the land is there at once, and what the user chose of it goes along.

use super::{Basemap, MapCamera, MapControls, MapOverlays, MapSources, MapValue, MapView};
use super::{Lighting, Projection, Shown as TrackShown};
use super::{TileServer, ViewId};

/// What the user chooses of a map that its view doesn't keep: it goes from a view that left to
/// the one that takes its map over, and a map more starts from the last chosen
#[derive(Debug, Clone, PartialEq)]
pub struct MapChoices {
    pub camera: MapCamera,
    pub buildings: bool,
    pub basemap: Basemap,
    pub projection: Projection,
    pub lighting: Lighting,
    /// The windows on the walls of the buildings
    pub windows: bool,
    /// The shadows the buildings cast
    pub shadows: bool,
    /// The trees, where the vector tiles hold them
    pub trees: bool,
    /// The camera's tilt in 3D, in radians down from the horizon; none for the fitted one
    pub tilt: Option<f32>,
    /// How far the camera that follows stays from the aircraft, in meters; none for the default
    pub distance: Option<f32>,
    /// What the host covers of the map, in points from its top, right, bottom and left edges:
    /// the aircraft followed shows in the middle of the rest
    pub padding: [f32; 4],
    pub telemetry: Vec<MapValue>,
    /// How much of the track is drawn
    pub track: TrackShown,
    pub controls: MapControls,
}

struct Shown {
    view: ViewId,
    map: MapView,
    /// What its view last had it show: none until it is given
    overlays: Option<MapOverlays>,
    choices: MapChoices,
}

impl Default for MapChoices {
    fn default() -> Self {
        MapChoices {
            camera: MapCamera::default(),
            buildings: true,
            basemap: Basemap::default(),
            projection: Projection::default(),
            lighting: Lighting::default(),
            windows: true,
            shadows: true,
            trees: true,
            tilt: None,
            distance: None,
            padding: [0.0; 4],
            telemetry: MapValue::defaults(),
            track: TrackShown::default(),
            controls: MapControls::default(),
        }
    }
}

pub struct Maps {
    ctx: egui::Context,
    sources: MapSources,
    /// Those of the views; while there are none, the last one, for the next
    shown: Vec<Shown>,
    last: MapChoices,
    /// No map draws shadows nor trees, whatever was chosen
    simple: bool,
}

impl Maps {
    pub fn new(ctx: &egui::Context, sources: MapSources, last: MapChoices) -> Self {
        Maps {
            ctx: ctx.clone(),
            sources,
            shown: Vec::new(),
            last,
            simple: false,
        }
    }

    /// Has a map for each of these views, and none else, showing what they say
    pub fn show(&mut self, views: &[(ViewId, MapOverlays)]) {
        let (mut kept, left): (Vec<_>, Vec<_>) = std::mem::take(&mut self.shown)
            .into_iter()
            .partition(|shown| views.iter().any(|(id, _)| *id == shown.view));
        let mut left = left.into_iter();
        for &(id, overlays) in views {
            let index = kept.iter().position(|shown| shown.view == id);
            let index = index.unwrap_or_else(|| {
                kept.push(match left.next() {
                    Some(shown) => Shown {
                        view: id,
                        overlays: None,
                        ..shown
                    },
                    None => self.add(id),
                });
                kept.len() - 1
            });
            let shown = &mut kept[index];
            match shown.overlays.replace(overlays) {
                Some(before) if before == overlays => {}
                // Under the user's eyes: the camera goes there
                Some(_) => {
                    shown.map.switch_dimension(overlays.three_d);
                    shown.map.set_layers(overlays);
                }
                None => shown.map.set_overlays(overlays),
            }
        }
        if kept.is_empty() {
            kept.extend(left.next());
        }
        self.shown = kept;
        self.follow_choices();
    }

    fn add(&self, view: ViewId) -> Shown {
        let mut map = MapView::new(&self.ctx, &self.sources);
        map.set_choices(&self.last);
        map.keep_simple(self.simple);
        Shown {
            view,
            map,
            overlays: None,
            choices: self.last.clone(),
        }
    }

    /// What this view shows now, when the user changed it since the last time
    pub fn changed(&mut self, view: ViewId) -> Option<MapOverlays> {
        self.follow_choices();
        let shown = self.shown.iter_mut().find(|shown| shown.view == view)?;
        let live = shown.map.overlays();
        (shown.overlays? != live).then(|| *shown.overlays.insert(live))
    }

    fn follow_choices(&mut self) {
        for shown in &mut self.shown {
            let live = shown.map.choices();
            if live != shown.choices {
                shown.choices = live.clone();
                self.last = live;
            }
        }
    }

    /// What the map of this view chose that its view doesn't keep
    pub fn choices_of(&self, view: ViewId) -> Option<MapChoices> {
        let shown = self.shown.iter().find(|shown| shown.view == view)?;
        Some(shown.map.choices())
    }

    /// Sets them for this view's map alone
    pub fn set_choices_of(&mut self, view: ViewId, choices: &MapChoices) {
        if let Some(map) = self.get_mut(view) {
            map.set_choices(choices);
        }
        self.follow_choices();
    }

    pub fn get_mut(&mut self, view: ViewId) -> Option<&mut MapView> {
        self.shown
            .iter_mut()
            .find(|shown| shown.view == view)
            .map(|shown| &mut shown.map)
    }

    fn each(&mut self) -> impl Iterator<Item = &mut MapView> {
        self.shown.iter_mut().map(|shown| &mut shown.map)
    }

    /// What the user last chose
    pub fn choices(&self) -> &MapChoices {
        &self.last
    }

    pub fn set_camera(&mut self, camera: MapCamera) {
        self.last.camera = camera;
        self.each().for_each(|map| map.set_camera(camera));
    }

    pub fn set_projection(&mut self, projection: Projection) {
        self.last.projection = projection;
        self.each().for_each(|map| map.set_projection(projection));
    }

    pub fn set_lighting(&mut self, lighting: Lighting) {
        self.last.lighting = lighting;
        self.each().for_each(|map| map.set_lighting(lighting));
    }

    pub fn set_windows(&mut self, windows: bool) {
        self.last.windows = windows;
        self.each().for_each(|map| map.set_windows(windows));
    }

    pub fn set_shadows(&mut self, shadows: bool) {
        self.last.shadows = shadows;
        self.each().for_each(|map| map.set_shadows(shadows));
    }

    pub fn set_trees(&mut self, trees: bool) {
        self.last.trees = trees;
        self.each().for_each(|map| map.set_trees(trees));
    }

    /// Leaves the shadows and the trees out of every map whatever was chosen, which stays as it
    /// is, or not
    pub fn keep_simple(&mut self, simple: bool) {
        if self.simple != simple {
            self.simple = simple;
            self.each().for_each(|map| map.keep_simple(simple));
        }
    }

    pub fn zoom_by(&mut self, factor: f32) {
        self.each().for_each(|map| map.zoom_by(factor));
    }

    pub fn set_imagery(&mut self, imagery: Option<TileServer>) {
        self.each().for_each(|map| map.set_imagery(imagery.clone()));
        self.sources.imagery = imagery;
    }

    pub fn set_vector(&mut self, vector: Option<TileServer>) {
        self.each().for_each(|map| map.set_vector(vector.clone()));
        self.sources.vector = vector;
    }

    pub fn set_tree_tiles(&mut self, trees: Option<TileServer>) {
        self.each()
            .for_each(|map| map.set_tree_tiles(trees.clone()));
        self.sources.trees = trees;
    }

    pub fn is_loading(&self) -> bool {
        self.shown.iter().any(|shown| shown.map.is_loading())
    }
}

#[cfg(test)]
mod tests {
    use super::super::ColorBy;
    use super::*;
    use crate::panels::{Pane, View};

    #[test]
    fn shadows_and_trees_left_out_stay_chosen() {
        let mut maps = maps();
        maps.keep_simple(true);
        assert!(maps.choices().shadows && maps.choices().trees);
        // A map more has none either, and tells what was chosen
        let map = maps.add(View::new(Pane::Map).id()).map;
        assert!(map.shadows() && map.trees() && map.scene.is_simple());
    }

    fn maps() -> Maps {
        let ctx = egui::Context::default();
        Maps::new(&ctx, MapSources::none(), MapChoices::default())
    }

    #[test]
    fn two_maps_are_apart() {
        let mut maps = maps();
        let [a, b] = [(); 2].map(|()| View::new(Pane::Map).id());
        let all = MapOverlays::default();
        let by_height = MapOverlays {
            three_d: true,
            colors: ColorBy::Height,
            ..all
        };
        maps.show(&[(a, all), (b, by_height)]);
        assert!(maps.changed(a).is_none() && maps.changed(b).is_none());
        assert!(!maps.get_mut(a).unwrap().three_d() && maps.get_mut(b).unwrap().three_d());

        // What changes in one stays in it, its land too
        let map = maps.get_mut(b).unwrap();
        map.legend = false;
        map.set_basemap(Basemap::Map);
        let changed = MapOverlays {
            legend: false,
            ..by_height
        };
        assert_eq!((maps.changed(a), maps.changed(b)), (None, Some(changed)));
        assert_eq!(maps.changed(b), None);
        let map = maps.get_mut(a).unwrap();
        assert!(map.legend && map.basemap() == Basemap::Satellite);
        // A map more starts from the last choice
        let c = View::new(Pane::Map).id();
        maps.show(&[(a, all), (b, changed), (c, all)]);
        assert_eq!(maps.get_mut(c).unwrap().basemap(), Basemap::Map);
    }

    #[test]
    fn a_view_added_takes_over_the_map_of_one_that_left() {
        let mut maps = maps();
        let [a, b] = [(); 2].map(|()| View::new(Pane::Map).id());
        let all = MapOverlays::default();
        maps.show(&[(a, all)]);
        maps.get_mut(a).unwrap().set_basemap(Basemap::Map);
        // With no map for a while, where it waits
        maps.show(&[]);
        assert!(maps.get_mut(a).is_some());
        maps.show(&[(
            b,
            MapOverlays {
                legend: false,
                ..all
            },
        )]);
        assert!(maps.get_mut(a).is_none());
        let map = maps.get_mut(b).unwrap();
        assert!(map.basemap() == Basemap::Map && !map.legend);
    }
}
