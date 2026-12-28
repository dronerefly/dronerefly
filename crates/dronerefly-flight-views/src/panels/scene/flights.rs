//! The flights of a library on a map of the world, seen from above: a mark where one or several took
//! off, and their tracks once the view is near enough. It is given what to show, and tells what is in
//! view and what the pointer is on: what a click does is its host's.
//!
//! The land is flat here, without its heights: from above they only move what stands on it.

use dronerefly_map::geo::{mercator, mercator_inverse, Local};
use dronerefly_map::vector::style::Palette;
use dronerefly_map::{
    Drag, Drawn, OrbitCamera, Projection, Projector, Servers, View, Viewpoint, Viewport,
};
use egui::{
    vec2, Align2, Color32, CornerRadius, CursorIcon, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2,
};

use super::{gestures, labels, look, next_id, platform, SceneCallback};
use crate::language::map_language;
use crate::panels::map::chrome::{control_plate, icon_button, margin, Credits, SIDE};
use crate::panels::map::{MapSources, TileServer};
use crate::theme;
use crate::ui::icons::Icon;

/// Room around the flights the view is fitted to, in points: that of the marks and the buttons
const PADDING: f32 = 72.0;
/// The least the view shows across when it is fitted, in meters: a flight and what is around it
const LEAST: f32 = 700.0;
/// A track narrower than this on the view, in points, would be hidden by its mark
const TRACK_FROM: f32 = 16.0;
/// How far from a mark the pointer still is on it, in points
const NEAR: f32 = 4.0;

const WHITE: Color32 = Color32::from_rgb(0xf4, 0xf5, 0xf7);

/// Where flights took off
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    /// Latitude and longitude
    pub at: [f64; 2],
    /// How many, when there are several: written in it
    pub count: Option<String>,
    /// That of the flight, else the accent
    pub color: Option<Color32>,
}

impl Mark {
    fn radius(&self) -> f32 {
        match &self.count {
            None => 6.5,
            Some(count) => 9.0 + 3.5 * count.chars().count().max(1) as f32,
        }
    }
}

/// Where a flight went
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    /// Latitudes and longitudes
    pub points: Vec<[f64; 2]>,
    pub color: Option<Color32>,
}

/// What is over the map
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub marks: &'a [Mark],
    pub tracks: &'a [Track],
    /// The flight chosen, over the others
    pub chosen: Option<&'a Track>,
}

/// What is in view
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    /// South, west, north and east; west greater than east across the antimeridian
    pub bounds: [f64; 4],
    /// Of web maps: 0 is the world in a tile of 256 points
    pub zoom: f64,
}

/// What the pointer did
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Pointed {
    /// The mark under it, and where it is on the screen
    pub over: Option<(usize, Rect)>,
    pub clicked: Option<usize>,
    pub double_clicked: Option<usize>,
    /// A click beside the marks
    pub away: bool,
}

pub struct FlightsMap {
    id: u64,
    view: View,
    /// Aerial imagery rather than a map
    satellite: bool,
    /// The places to go to at the next frame, on the world's square
    fit: Option<Vec<[f64; 2]>>,
    /// Those of the button: all the flights
    whole: Vec<[f64; 2]>,
    seen: Option<Seen>,
    /// How far on its way to a place this frame is, from 0 to 1
    dive: Option<([f64; 2], f32)>,
    /// The camera without it
    surface: Option<OrbitCamera>,
}

impl FlightsMap {
    pub fn new(ctx: &egui::Context, sources: MapSources) -> Self {
        let servers = Servers {
            elevation: None,
            imagery: sources.imagery,
            vector: sources.vector,
            trees: None,
        };
        let platform = platform::ViewerPlatform::of(ctx);
        let mut view = View::new(platform, labels::typeface(), servers);
        view.set_language(map_language());
        view.set_flat(true);
        // The globe would hide the flights of its other side
        view.set_projection(Projection::Mercator);
        view.show_buildings(false);
        FlightsMap {
            id: next_id(),
            view,
            satellite: false,
            fit: None,
            whole: Vec::new(),
            seen: None,
            dive: None,
            surface: None,
        }
    }

    pub fn set_sources(&mut self, sources: MapSources) {
        self.view.set_imagery(sources.imagery);
        self.view.set_vector(sources.vector);
    }

    pub fn is_satellite(&self) -> bool {
        self.satellite
    }

    pub fn show_satellite(&mut self, satellite: bool) {
        self.satellite = satellite;
    }

    /// Goes where these places are all seen: at once the first time, else flying there
    pub fn go_to(&mut self, places: &[[f64; 2]]) {
        let places = places.iter().map(|[lat, lon]| mercator(*lat, *lon).into());
        self.fit = Some(places.collect());
    }

    /// Goes where all the flights are, as its button does
    pub fn go_to_all(&mut self, places: &[[f64; 2]]) {
        self.go_to(places);
        self.whole = self.fit.clone().unwrap_or_default();
    }

    /// As last drawn
    pub fn seen(&self) -> Option<Seen> {
        self.seen
    }

    /// Whether tiles are on their way, or the camera is
    pub fn is_loading(&self) -> bool {
        self.view.is_busy() || self.fit.is_some()
    }

    /// The next frame is drawn nearer a place, from 0 where the camera is to 1: it stays where it is
    pub fn dive(&mut self, dive: Option<([f64; 2], f32)>) {
        self.dive = dive;
    }

    pub fn ui(&mut self, ui: &mut Ui, rect: Rect, shown: Shown) -> Pointed {
        let pointed = self.draw(ui, rect, shown);
        if let Some(camera) = self.surface.take() {
            self.view.set_camera(camera);
        }
        pointed
    }

    fn draw(&mut self, ui: &mut Ui, rect: Rect, shown: Shown) -> Pointed {
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let size: [f32; 2] = rect.size().into();
        let mut gestures = gestures::read(ui, &response, rect);
        // Always from above, north up
        if let Some((drag, _)) = &mut gestures.drag {
            *drag = Drag::Pan;
        }
        let viewport = Viewport {
            origin: rect.min.into(),
            size,
            scale: ui.ctx().pixels_per_point(),
        };
        let local = self.view.begin(&gestures, &viewport, Local::default);
        let farthest = self.view.farthest();
        let fit = self.fit.take();
        let to = fit.and_then(|places| OrbitCamera::over(&local, &places, size, PADDING, LEAST));
        let to = to.map(|mut camera| {
            camera.distance = camera.distance.min(farthest);
            camera
        });
        match (to, self.view.camera().is_some()) {
            (Some(camera), true) => self.view.fly_to(camera),
            (camera, _) => {
                let [east, north] = local.to_local(0.0, 0.0);
                let world = OrbitCamera::top([east, north, 0.0], farthest);
                self.view.start(|_| camera.unwrap_or(world));
            }
        }
        if let Some((([lat, lon], part), camera)) = self.dive.take().zip(self.view.camera()) {
            /// Zoom levels to the end of the way
            const DEEP: f32 = 3.0;
            let [east, north] = local.to_local(lat, lon);
            let mut nearer = camera;
            nearer.target[0] += (east - camera.target[0]) * f64::from(part);
            nearer.target[1] += (north - camera.target[1]) * f64::from(part);
            let least = LEAST.min(camera.distance);
            nearer.distance = (camera.distance * (-DEEP * part).exp2()).max(least);
            self.view.set_camera(nearer);
            self.surface = Some(camera);
        }
        self.view.advance(&Viewpoint::Free);

        let map = !self.satellite && self.view.vector().is_some();
        let dark = theme::palette().dark;
        self.view.paint(map.then_some(match dark {
            true => Palette::Dark,
            false => Palette::Light,
        }));
        let mut style = look::style(look::themed(map && dark), false, false, false);
        if !map {
            style.sky = Some(look::sky(viewport.scale));
        }
        let Some(drawn) = self.view.frame(style) else {
            return Pointed::default();
        };
        let Drawn {
            frame,
            names,
            projector,
        } = drawn;
        if self.surface.is_none() {
            self.seen = Some(seen(&frame.camera, &projector));
        }
        let painter = ui.painter().with_clip_rect(rect);
        painter.add(egui_wgpu::Callback::new_paint_callback(
            rect,
            SceneCallback {
                id: self.id,
                host_frame: ui.ctx().cumulative_pass_nr(),
                frame,
            },
        ));
        if let Some(names) = names {
            labels::paint(&painter, rect, self.id, names);
        }
        if self.view.is_moving() {
            ui.ctx().request_repaint();
        }

        let place = |[lat, lon]: [f64; 2]| {
            let [x, y] = projector.place(lat, lon, 0.0)?;
            Some(rect.min + vec2(x, y))
        };
        // Around the tracks, that they are seen on any land
        let edge = match map && !dark {
            true => WHITE,
            false => theme::DARK.sunken.gamma_multiply(0.6),
        };
        for track in shown.tracks {
            paint_track(&painter, rect, track, &place, (2.0, edge));
        }
        let marks: Vec<Option<(Pos2, f32)>> = (shown.marks.iter())
            .map(|mark| Some((place(mark.at)?, mark.radius())))
            .collect();
        let under = |at: Pos2| {
            let mut all = marks.iter().enumerate().rev();
            all.find_map(|(index, mark)| {
                let (center, radius) = (*mark)?;
                let on = center.distance(at) <= radius + NEAR;
                on.then(|| {
                    (
                        index,
                        Rect::from_center_size(center, Vec2::splat(2.0 * radius)),
                    )
                })
            })
        };
        let hover = response.hover_pos().filter(|_| !response.dragged());
        let over = hover.and_then(under);
        for (index, (mark, at)) in shown.marks.iter().zip(&marks).enumerate() {
            if let Some((center, radius)) = *at {
                let lit = over.is_some_and(|(over, _)| over == index);
                paint_mark(&painter, mark, center, radius, lit);
            }
        }
        if let Some(chosen) = shown.chosen {
            // Over the others on a light map too
            let edge = match map && !dark {
                true => theme::LIGHT.ink[0],
                false => WHITE,
            };
            paint_track(&painter, rect, chosen, &place, (3.0, edge));
            if let Some(center) = chosen.points.first().and_then(|at| place(*at)) {
                let (color, edge) = (
                    chosen.color.unwrap_or(theme::accent()),
                    Stroke::new(2.0, WHITE),
                );
                painter.circle(center, 6.5, color, edge);
                painter.circle_stroke(center, 11.0, edge);
            }
        }
        if gestures.drag.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if over.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let at = response.interact_pointer_pos().and_then(under);
        let at = at.map(|(index, _)| index);
        if response.double_clicked() && at.is_none() && !self.whole.is_empty() {
            self.fit = Some(self.whole.clone());
            ui.ctx().request_repaint();
        }

        let servers: Vec<TileServer> = self.view.servers().into_iter().cloned().collect();
        self.buttons(ui, rect);
        if let Some(credits) = Credits::of(ui, rect, &servers) {
            credits.written(ui, rect, &servers);
        }
        Pointed {
            over,
            clicked: at.filter(|_| response.clicked()),
            double_clicked: at.filter(|_| response.double_clicked()),
            away: response.clicked() && at.is_none(),
        }
    }

    /// Down the right side: the zoom, all the flights, and what the land is painted with
    fn buttons(&mut self, ui: &mut Ui, map: Rect) {
        let m = margin(map);
        let mut top = map.top() + m;
        let mut column = |count: usize| -> Vec<Rect> {
            let at = Pos2::new(map.right() - m - SIDE, top);
            let plate = Rect::from_min_size(at, vec2(SIDE, SIDE * count as f32));
            top = plate.bottom() + 8.0;
            control_plate(ui, plate);
            let place = |index| at + vec2(0.0, SIDE * index as f32);
            let places = (0..count).map(place);
            places
                .map(|at| Rect::from_min_size(at, Vec2::splat(SIDE)))
                .collect()
        };
        let both = self.view.vector().is_some() && self.view.imagery().is_some();
        let zoom = column(2);
        let others = column(if both { 2 } else { 1 });
        for (place, icon, tip, factor) in [
            (zoom[0], Icon::Add, "Zoom in", 0.5),
            (zoom[1], Icon::Remove, "Zoom out", 2.0),
        ] {
            if icon_button(ui, place, tip, icon, tip, false).clicked() {
                self.view.zoom_by(factor);
                ui.ctx().request_repaint();
            }
        }
        if icon_button(ui, others[0], "all", Icon::Fit, "All the flights", false).clicked() {
            self.fit = Some(self.whole.clone()).filter(|whole| !whole.is_empty());
            ui.ctx().request_repaint();
        }
        if let Some(place) = others.get(1) {
            let on = self.satellite;
            let tip = if on {
                "Show a map"
            } else {
                "Show the satellite imagery"
            };
            if icon_button(ui, *place, "satellite", Icon::Layers, tip, on).clicked() {
                self.satellite = !on;
                ui.ctx().request_repaint();
            }
        }
    }
}

/// What a camera looking straight down sees. On the globe, what is near its edge is farther than
/// the scale tells: the whole world, from where that shows.
fn seen(camera: &OrbitCamera, projector: &Projector) -> Seen {
    let per_point = projector.world_per_point();
    let [x, y] = (projector.local()).to_world(camera.target[0], camera.target[1]);
    let half = |side: f32| f64::from(side) / 2.0 * per_point;
    let [width, height] = projector.size().map(half);
    let bounds = if width.max(height) > 0.15 {
        [-90.0, -180.0, 90.0, 180.0]
    } else {
        let at = |x: f64, y: f64| mercator_inverse(x.rem_euclid(1.0), y.clamp(0.0, 1.0));
        let (north, west) = at(x - width, y - height);
        let (south, east) = at(x + width, y + height);
        [south, west, north, east]
    };
    Seen {
        bounds,
        zoom: -(256.0 * per_point).log2(),
    }
}

/// A track as a line so wide, over an edge of another color
fn paint_track(
    painter: &egui::Painter,
    view: Rect,
    track: &Track,
    place: &impl Fn([f64; 2]) -> Option<Pos2>,
    (width, edge): (f32, Color32),
) {
    let line: Option<Vec<Pos2>> = track.points.iter().map(|at| place(*at)).collect();
    let Some(line) = line.filter(|line| line.len() > 1) else {
        return;
    };
    let around = Rect::from_points(&line);
    if around.size().max_elem() < TRACK_FROM || !around.intersects(view) {
        return;
    }
    let color = track.color.unwrap_or(theme::accent());
    painter.add(Shape::line(line.clone(), Stroke::new(width + 2.5, edge)));
    painter.add(Shape::line(line, Stroke::new(width, color)));
}

fn paint_mark(painter: &egui::Painter, mark: &Mark, center: Pos2, radius: f32, lit: bool) {
    let around = Rect::from_center_size(center, Vec2::splat(2.0 * radius));
    let shadow = egui::epaint::Shadow {
        offset: [0, 1],
        blur: 6,
        spread: 1,
        color: Color32::from_black_alpha(90),
    };
    painter.add(shadow.as_shape(around, CornerRadius::same(radius.ceil() as u8)));
    let radius = if lit { radius + 1.5 } else { radius };
    let color = mark.color.unwrap_or(theme::accent());
    painter.circle(center, radius, color, Stroke::new(2.0, WHITE));
    if let Some(count) = &mark.count {
        let font = theme::semibold(12.0);
        painter.text(center, Align2::CENTER_CENTER, count, font, Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1000.0, 800.0));

    fn map() -> (egui::Context, FlightsMap) {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &Default::default(), crate::Theme::Dark);
        let map = FlightsMap::new(&ctx, MapSources::none());
        (ctx, map)
    }

    fn frame(
        ctx: &egui::Context,
        map: &mut FlightsMap,
        marks: &[Mark],
        now: f64,
        events: Vec<egui::Event>,
    ) -> Pointed {
        let input = egui::RawInput {
            screen_rect: Some(RECT),
            time: Some(now),
            events,
            ..Default::default()
        };
        let shown = Shown {
            marks,
            tracks: &[],
            chosen: None,
        };
        let mut pointed = Pointed::default();
        let mut output = ctx.run_ui(input, |ui| pointed = map.ui(ui, RECT, shown));
        output.textures_delta.clear();
        pointed
    }

    #[test]
    fn a_dive_leaves_the_camera_where_it_is() {
        let (ctx, mut map) = self::map();
        map.go_to_all(&[[48.0, 2.0], [49.0, 4.0]]);
        frame(&ctx, &mut map, &[], 0.0, Vec::new());
        let before = map.seen().unwrap();
        for step in 1..10 {
            map.dive(Some(([48.5, 3.5], step as f32 / 10.0)));
            frame(&ctx, &mut map, &[], f64::from(step) * 0.02, Vec::new());
            assert_eq!(map.seen(), Some(before));
        }
        frame(&ctx, &mut map, &[], 1.0, Vec::new());
        let after = map.seen().unwrap();
        assert!((after.zoom - before.zoom).abs() < 1e-3);
        for (after, before) in after.bounds.iter().zip(before.bounds) {
            assert!((after - before).abs() < 1e-3, "{after} {before}");
        }
    }

    #[test]
    fn the_view_goes_to_the_flights_and_tells_what_it_sees() {
        let (ctx, mut map) = self::map();
        frame(&ctx, &mut map, &[], 0.0, Vec::new());
        // Nowhere to go yet: the world
        let world = [-90.0, -180.0, 90.0, 180.0];
        assert_eq!(map.seen().unwrap().bounds, world);

        let (ctx, mut map) = self::map();
        map.go_to_all(&[[48.0, 2.0], [48.1, 2.2]]);
        frame(&ctx, &mut map, &[], 0.0, Vec::new());
        let Seen { bounds, zoom } = map.seen().unwrap();
        let [south, west, north, east] = bounds;
        assert!(south < 48.0 && north > 48.1, "{bounds:?}");
        assert!(west < 2.0 && east > 2.2, "{bounds:?}");
        assert!(north - south < 0.4, "{bounds:?}");
        assert!((10.0..13.0).contains(&zoom), "{zoom}");

        // Then it flies there
        map.go_to(&[[45.0, 6.0]]);
        for step in 1..200 {
            frame(&ctx, &mut map, &[], f64::from(step) * 0.05, Vec::new());
        }
        let [south, west, north, east] = map.seen().unwrap().bounds;
        assert!(south < 45.0 && north > 45.0 && west < 6.0 && east > 6.0);
        assert!(north - south < 0.05);
    }

    #[test]
    fn a_click_tells_the_mark_it_is_on_or_that_there_is_none() {
        let (ctx, mut map) = self::map();
        map.go_to_all(&[[48.0, 2.0]]);
        let mark = |count: Option<&str>| Mark {
            at: [48.0, 2.0],
            count: count.map(str::to_owned),
            color: None,
        };
        let marks = [mark(None), mark(Some("12"))];
        frame(&ctx, &mut map, &marks, 0.0, Vec::new());
        let mut click = |at: Pos2, now: f64| {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let moved = vec![egui::Event::PointerMoved(at)];
            frame(&ctx, &mut map, &marks, now, moved);
            frame(&ctx, &mut map, &marks, now + 0.05, vec![button(true)]);
            frame(&ctx, &mut map, &marks, now + 0.1, vec![button(false)])
        };
        // The one on top
        let on = click(RECT.center(), 1.0);
        assert_eq!((on.clicked, on.away), (Some(1), false));
        assert_eq!(on.over.map(|(index, _)| index), Some(1));
        let beside = click(RECT.center() + vec2(60.0, 0.0), 5.0);
        assert_eq!((beside.clicked, beside.away), (None, true));
    }
}
