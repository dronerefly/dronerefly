//! The maps of the open layout, each with its camera and its tiles. A layout opened takes over
//! the map of the one left, where it was: the land is there at once, and what the user chose of
//! it goes along.

use super::{Basemap, MapCamera, MapOverlays, MapSources, MapValue, MapView, Projection};
use super::{TileServer, ViewId};

/// What the user chooses of a map that no layout keeps: it goes from layout to layout, and a
/// map more starts from the last chosen
#[derive(Debug, Clone, PartialEq)]
pub struct MapChoices {
    pub camera: MapCamera,
    pub buildings: bool,
    pub basemap: Basemap,
    pub projection: Projection,
    pub telemetry: Vec<MapValue>,
}

struct Shown {
    view: ViewId,
    map: MapView,
    /// What its view last had it show: none until it is given
    overlays: Option<MapOverlays>,
    choices: MapChoices,
}

pub struct Maps {
    ctx: egui::Context,
    sources: MapSources,
    /// Those of the open layout; without any there, the last one, for the next layout
    shown: Vec<Shown>,
    last: MapChoices,
    /// Shown or not by the host, whatever the views say
    sticks: Option<bool>,
}

impl Maps {
    pub fn new(
        ctx: &egui::Context,
        sources: MapSources,
        last: MapChoices,
        sticks: Option<bool>,
    ) -> Self {
        Maps {
            ctx: ctx.clone(),
            sources,
            shown: Vec::new(),
            last,
            sticks,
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
            let before = shown.overlays.replace(overlays);
            if before != Some(overlays) {
                let fixed = MapOverlays {
                    sticks: self.sticks.unwrap_or(overlays.sticks),
                    ..overlays
                };
                if before.is_some_and(|before| before.three_d == overlays.three_d) {
                    shown.map.set_layers(fixed);
                } else {
                    shown.map.set_overlays(fixed);
                }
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
        Shown {
            view,
            map,
            overlays: None,
            choices: self.last.clone(),
        }
    }

    /// What the user changed since the last time, by view
    pub fn changed(&mut self) -> Vec<(ViewId, MapOverlays)> {
        self.follow_choices();
        let sticks = self.sticks;
        self.shown
            .iter_mut()
            .filter_map(|shown| {
                let kept = shown.overlays?;
                let mut live = shown.map.overlays();
                // Those the host fixed aren't the view's
                if sticks.is_some() {
                    live.sticks = kept.sticks;
                }
                (live != kept).then(|| {
                    shown.overlays = Some(live);
                    (shown.view, live)
                })
            })
            .collect()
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

    pub fn zoom_by(&mut self, factor: f32) {
        self.each().for_each(|map| map.zoom_by(factor));
    }

    /// To 3D or back to 2D, the cameras going from one to the other
    pub fn switch_dimension(&mut self, three_d: bool) {
        self.each().for_each(|map| map.switch_dimension(three_d));
    }

    pub fn sources(&self) -> &MapSources {
        &self.sources
    }

    pub fn set_imagery(&mut self, imagery: Option<TileServer>) {
        self.each().for_each(|map| map.set_imagery(imagery.clone()));
        self.sources.imagery = imagery;
    }

    pub fn set_vector(&mut self, vector: Option<TileServer>) {
        self.each().for_each(|map| map.set_vector(vector.clone()));
        self.sources.vector = vector;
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

    fn maps() -> Maps {
        let last = MapChoices {
            camera: MapCamera::Free,
            buildings: true,
            basemap: Basemap::Satellite,
            projection: Projection::Globe,
            telemetry: MapValue::defaults(),
        };
        Maps::new(&egui::Context::default(), MapSources::none(), last, None)
    }

    #[test]
    fn two_maps_of_a_layout_are_apart() {
        let mut maps = maps();
        let [a, b] = [(); 2].map(|()| View::new(Pane::Map).id());
        let all = MapOverlays::default();
        let by_height = MapOverlays {
            three_d: true,
            colors: ColorBy::Height,
            ..all
        };
        maps.show(&[(a, all), (b, by_height)]);
        assert!(maps.changed().is_empty());
        assert!(!maps.get_mut(a).unwrap().three_d() && maps.get_mut(b).unwrap().three_d());

        // What changes in one stays in it, its land too
        let map = maps.get_mut(b).unwrap();
        map.legend = false;
        map.set_basemap(Basemap::Map);
        let changed = MapOverlays {
            legend: false,
            ..by_height
        };
        assert_eq!(maps.changed(), [(b, changed)]);
        assert!(maps.changed().is_empty());
        let map = maps.get_mut(a).unwrap();
        assert!(map.legend && map.basemap() == Basemap::Satellite);
        // A map more starts from the last choice
        let c = View::new(Pane::Map).id();
        maps.show(&[(a, all), (b, changed), (c, all)]);
        assert_eq!(maps.get_mut(c).unwrap().basemap(), Basemap::Map);
    }

    #[test]
    fn a_layout_opened_takes_over_the_map_of_the_one_left() {
        let mut maps = maps();
        let [a, b] = [(); 2].map(|()| View::new(Pane::Map).id());
        let all = MapOverlays::default();
        maps.show(&[(a, all)]);
        maps.get_mut(a).unwrap().set_basemap(Basemap::Map);
        // By a layout without a map, where it waits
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
