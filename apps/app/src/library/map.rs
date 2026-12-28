//! The flights that fit the filters on a map of the world: near each other, they are one mark with
//! their count, until the view is near enough to tell them apart. A click on a mark goes nearer, or
//! shows its flights at the right when they took off at the same place.

use dronerefly_flight_views::internal::{
    flights_map::{FlightsMap, Mark, Pointed, Seen, Shown, Track},
    icons::{self, Icon},
    theme, widgets,
};
use dronerefly_flight_views::MapSources;
use dronerefly_library::{track, Bounds, FlightRow, MapCluster, MapFlights, MapView};
use egui::{Align2, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};

use super::screen::{air_time, color, day, Look};
use super::shelf::{Row, Shelf};
use super::{count, list, panel, thousands, Action};

/// Meters: takeoffs all within them are one place, whose flights are listed
const PLACE: f64 = 200.0;
/// From this zoom, a place is seen near enough
const NEAR: f64 = 13.5;

/// The map itself, the same for all the libraries: it keeps its tiles
#[derive(Default)]
pub struct Atlas {
    map: Option<FlightsMap>,
    sources: Option<MapSources>,
}

impl Atlas {
    pub fn set_sources(&mut self, sources: MapSources) {
        if let Some(map) = &mut self.map {
            map.set_sources(sources.clone());
        }
        self.sources = Some(sources);
    }

    fn seen(&self) -> Option<Seen> {
        self.map.as_ref()?.seen()
    }

    pub fn is_loading(&self) -> bool {
        self.map.as_ref().is_some_and(FlightsMap::is_loading)
    }

    /// See [`FlightsMap::dive`]
    pub fn dive(&mut self, dive: Option<([f64; 2], f32)>) {
        if let Some(map) = &mut self.map {
            map.dive(dive);
        }
    }

    /// Goes where all these flights are
    fn show(&mut self, bounds: Bounds, satellite: bool, ctx: &egui::Context) {
        let sources = &self.sources;
        let map = self.map.get_or_insert_with(|| {
            let sources = sources.clone().unwrap_or_else(MapSources::none);
            let mut map = FlightsMap::new(ctx, sources);
            map.show_satellite(satellite);
            map
        });
        map.go_to_all(&around(bounds));
    }
}

/// What a library shows on the map
pub struct Mapped {
    /// The flights aren't those that fit any more
    pub old: bool,
    asking: bool,
    /// The view goes to the flights once they are there: others fit than before
    pub fit: bool,
    /// What was last asked
    asked: Option<MapView>,
    found: Option<MapFlights>,
    marks: Vec<Mark>,
    tracks: Vec<Track>,
    /// The flights of the place that was clicked, listed at the right
    pub here: Option<Here>,
    /// The last time they were asked: an older answer is let go
    pub here_asked: u64,
}

impl Default for Mapped {
    fn default() -> Self {
        Mapped {
            old: true,
            asking: false,
            fit: true,
            asked: None,
            found: None,
            marks: Vec::new(),
            tracks: Vec::new(),
            here: None,
            here_asked: 0,
        }
    }
}

pub struct Here {
    pub bounds: Bounds,
    pub rows: Vec<Row>,
    /// Of them all, when more are there than those in `rows`
    pub total: usize,
}

impl Mapped {
    /// What to ask to show what is seen, if anything: more than that, to move without waiting
    pub fn question(&mut self, atlas: &Atlas) -> Option<MapView> {
        if self.asking {
            return None;
        }
        let wanted = match atlas.seen().filter(|_| self.found.is_some()) {
            Some(seen) if !self.old && self.asked.is_some_and(|asked| covers(asked, seen)) => {
                return None;
            }
            Some(seen) => wider(seen),
            // Only to know where the flights are
            None if self.old => MapView {
                bounds: Bounds::WORLD,
                zoom: 0.0,
            },
            None => return None,
        };
        self.asking = true;
        self.old = false;
        Some(wanted)
    }

    pub fn found(
        &mut self,
        view: MapView,
        found: Option<MapFlights>,
        atlas: &mut Atlas,
        satellite: bool,
        ctx: &egui::Context,
    ) {
        self.asking = false;
        self.asked = Some(view);
        // The first is of the whole world at once: not to be seen
        let first = self.found.is_none();
        let found = found.unwrap_or_default();
        self.marks.clear();
        self.tracks.clear();
        if !first || atlas.seen().is_some_and(|seen| covers(view, seen)) {
            self.marks.extend(found.clusters.iter().map(|cluster| {
                let flight = found
                    .flights
                    .iter()
                    .find(|f| Some(&f.id) == cluster.id.as_ref());
                Mark {
                    at: cluster.at,
                    count: cluster.id.is_none().then(|| thousands(cluster.flights)),
                    color: flight.and_then(|flight| color(flight.color.as_deref())),
                }
            }));
            self.tracks
                .extend(found.flights.iter().filter_map(|flight| {
                    Some(Track {
                        points: track::decode(flight.track.as_deref()?)?,
                        color: color(flight.color.as_deref()),
                    })
                }));
        }
        // Not where those of before were
        if self.fit && !self.old {
            if let Some(bounds) = found.bounds {
                self.fit = false;
                atlas.show(bounds, satellite, ctx);
            }
        }
        self.found = Some(found);
    }

    /// Whether there is a map to see, rather than words that tell there is none
    pub fn is_drawn(&self) -> bool {
        self.found
            .as_ref()
            .is_none_or(|found| found.bounds.is_some())
    }

    /// A flight of the place that was clicked
    pub fn row(&self, id: &str) -> Option<&Row> {
        let mut rows = self.here.as_ref()?.rows.iter();
        rows.find(|row| row.flight.id == id)
    }
}

/// Places around flights that a view is fitted to: across more than half of the world, corners alone
/// would tell the other half
fn around(bounds: Bounds) -> [[f64; 2]; 5] {
    let width = width(&bounds);
    [0.0, 0.25, 0.5, 0.75, 1.0].map(|part| {
        let lat = if part < 0.5 {
            bounds.south
        } else {
            bounds.north
        };
        [lat, bounds.west + part * width]
    })
}

/// Degrees from the west to the east of bounds
fn width(bounds: &Bounds) -> f64 {
    match bounds.east - bounds.west {
        wide if wide >= 360.0 => 360.0,
        wide => wide.rem_euclid(360.0),
    }
}

fn bounds(seen: Seen) -> Bounds {
    let [south, west, north, east] = seen.bounds;
    Bounds {
        south,
        west,
        north,
        east,
    }
}

/// Whether what was asked shows what is seen: the same zoom level, and all of it
fn covers(asked: MapView, seen: Seen) -> bool {
    let (outer, inner) = (asked.bounds, bounds(seen));
    let from = (inner.west - outer.west).rem_euclid(360.0);
    let across = width(&outer) >= 360.0 || from + width(&inner) <= width(&outer);
    asked.zoom == seen.zoom.max(0.0).round()
        && across
        && outer.south <= inner.south
        && inner.north <= outer.north
}

/// Half a view more on each side, at the level of the zoom
fn wider(seen: Seen) -> MapView {
    let seen_bounds = bounds(seen);
    let (tall, wide) = (
        (seen_bounds.north - seen_bounds.south) / 2.0,
        width(&seen_bounds) / 2.0,
    );
    let lon = |lon: f64| (lon + 180.0).rem_euclid(360.0) - 180.0;
    let bounds = match wide >= 90.0 {
        true => Bounds::WORLD,
        false => Bounds {
            south: (seen_bounds.south - tall).max(-90.0),
            west: lon(seen_bounds.west - wide),
            north: (seen_bounds.north + tall).min(90.0),
            east: lon(seen_bounds.east + wide),
        },
    };
    MapView {
        bounds,
        zoom: seen.zoom.max(0.0).round(),
    }
}

/// Whether takeoffs are at one place, as a field is
fn is_place(bounds: &Bounds) -> bool {
    const DEGREE: f64 = 111_195.0;
    let north = (bounds.north - bounds.south) * DEGREE;
    let east = width(bounds) * DEGREE * bounds.south.to_radians().cos();
    north.hypot(east) <= PLACE
}

pub fn ui(
    shelf: &mut Shelf,
    atlas: &mut Atlas,
    look: Look,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    if shelf.is_filtered() {
        list::filtered(shelf, look, false, ui);
        let line = Stroke::new(1.0, theme::line());
        let y = ui.cursor().top();
        ui.painter().hline(ui.max_rect().x_range(), y, line);
    }
    let Some(found) = &shelf.map.found else {
        return;
    };
    if found.bounds.is_none() {
        let (title, detail) = match found.without_position {
            0 => ("No flight found", "Try other words, or fewer filters."),
            _ => (
                "No flight to show on the map",
                "None of these logs has a GPS position.",
            ),
        };
        return widgets::placeholder(ui, Icon::Map, title, detail);
    }
    let Some(map) = &mut atlas.map else {
        return;
    };
    let chosen = shelf.one().and_then(|row| chosen(&row.flight));
    let shown = Shown {
        marks: &shelf.map.marks,
        tracks: &shelf.map.tracks,
        chosen: chosen.as_ref(),
    };
    let rect = ui.available_rect_before_wrap();
    let satellite = map.is_satellite();
    let pointed = map.ui(ui, rect, shown);
    if map.is_satellite() != satellite {
        actions.push(Action::Satellite(!satellite));
    }
    if let Some((index, place)) = pointed.over {
        if let Some(cluster) = found.clusters.get(index) {
            tip(shelf, cluster, place, ui);
        }
    }
    if found.without_position > 0 {
        let without = count(found.without_position as usize, "flight");
        note(ui, rect, &format!("{without} without a GPS position"));
    }
    clicks(shelf, map, pointed, ui, actions);
    let seen = map.seen();
    if seen.is_some_and(|seen| !shelf.map.asked.is_some_and(|asked| covers(asked, seen))) {
        // What comes in view is asked between two frames
        ui.ctx().request_repaint();
    }
}

/// The flight chosen, as it is over the others: its takeoff at least
fn chosen(flight: &FlightRow) -> Option<Track> {
    let points = flight.track.as_deref().and_then(track::decode);
    let mut points = points.unwrap_or_default();
    // The mark is at the takeoff, not where the log starts
    points.insert(0, flight.takeoff?);
    Some(Track {
        points,
        color: color(flight.color.as_deref()),
    })
}

fn clicks(
    shelf: &mut Shelf,
    map: &mut FlightsMap,
    pointed: Pointed,
    ui: &Ui,
    actions: &mut Vec<Action>,
) {
    if pointed.away || pointed.clicked.is_some() {
        // What was typed elsewhere ends
        if let Some(focused) = ui.memory(|m| m.focused()) {
            ui.memory_mut(|m| m.surrender_focus(focused));
        }
    }
    if pointed.away {
        shelf.chosen.clear();
        shelf.map.here = None;
        return;
    }
    let clusters = shelf.map.found.as_ref().map(|found| &found.clusters);
    let of = |index: Option<usize>| clusters?.get(index?).cloned();
    if let Some(id) = of(pointed.double_clicked).and_then(|cluster| cluster.id) {
        actions.push(Action::Open(id));
    } else if let Some(cluster) = of(pointed.clicked) {
        let far = map.seen().is_some_and(|seen| seen.zoom < NEAR);
        match &cluster.id {
            Some(id) if shelf.row(id).is_some() => {
                shelf.map.here = None;
                shelf.choose(id);
            }
            Some(_) => actions.push(Action::Here(cluster.bounds, cluster.id)),
            None => {
                if is_place(&cluster.bounds) {
                    shelf.chosen.clear();
                    actions.push(Action::Here(cluster.bounds, None));
                }
                if far || !is_place(&cluster.bounds) {
                    map.go_to(&around(cluster.bounds));
                    ui.ctx().request_repaint();
                }
            }
        }
    }
}

/// What a mark is, over it
fn tip(shelf: &Shelf, cluster: &MapCluster, place: Rect, ui: &Ui) {
    let row = cluster.id.as_deref().and_then(|id| shelf.row(id));
    let (title, under) = match row {
        Some(row) => {
            let date = row.start().map(|start| day(&start, true));
            let under: Vec<String> = date.into_iter().chain([air_time(&row.flight)]).collect();
            (row.title(), Some(under.join(", ")))
        }
        None => (count(cluster.flights as usize, "flight"), None),
    };
    let text = |text: &str, font, ink| ui.painter().layout(text.to_owned(), font, ink, 260.0);
    let title = text(&title, theme::medium(12.5), theme::ink());
    let under = under.map(|under| text(&under, theme::body(12.0), theme::ink_2()));
    let mut size = title.size();
    if let Some(under) = &under {
        size.x = size.x.max(under.size().x);
        size.y += under.size().y + 2.0;
    }
    let size = size + Vec2::new(18.0, 12.0);
    // Over it, else under; never out of the map
    let room = ui.max_rect().shrink(6.0);
    let x = (place.center().x - size.x / 2.0).min(room.right() - size.x);
    let y = match place.top() - 8.0 - size.y {
        y if y < room.top() => place.bottom() + 8.0,
        y => y,
    };
    let rect = Rect::from_min_size(Pos2::new(x.max(room.left()), y), size);
    let radius = CornerRadius::same(theme::CONTROL_RADIUS + 2);
    ui.painter().add(theme::shadow().as_shape(rect, radius));
    plate(ui, rect);
    let at = rect.min + Vec2::new(9.0, 6.0);
    let second = at + Vec2::new(0.0, title.size().y + 2.0);
    ui.painter().galley(at, title, theme::ink());
    if let Some(under) = under {
        ui.painter().galley(second, under, theme::ink_2());
    }
}

fn plate(ui: &Ui, rect: Rect) {
    let radius = CornerRadius::same(theme::CONTROL_RADIUS + 2);
    let line = Stroke::new(1.0, theme::line());
    let inside = egui::StrokeKind::Inside;
    ui.painter()
        .rect(rect, radius, theme::panel(), line, inside);
}

/// In the corner of the map: what it doesn't show
fn note(ui: &Ui, map: Rect, text: &str) {
    let (font, ink) = (theme::body(12.0), theme::ink_2());
    let text = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
    let size = text.size() + Vec2::new(18.0, 12.0);
    let rect = Rect::from_min_size(map.min + Vec2::splat(12.0), size);
    plate(ui, rect);
    ui.painter()
        .galley(rect.min + Vec2::new(9.0, 6.0), text, ink);
}

/// At the right of the map: the flight chosen, or those of the place that was clicked
pub fn side(shelf: &mut Shelf, look: Look, ui: &mut Ui, actions: &mut Vec<Action>) {
    const BAR: f32 = 40.0;
    let several = shelf.map.here.as_ref().filter(|here| here.rows.len() > 1);
    let Some(here) = several else {
        if shelf.chosen.is_empty() {
            let detail = "Click one on the map to see it, twice to open it.";
            return widgets::placeholder(ui, Icon::Flight, "No flight chosen", detail);
        }
        return panel::ui(shelf, look, ui, actions);
    };
    let title = format!("{} here", count(here.total, "flight"));
    let back = !shelf.chosen.is_empty();
    let rect = ui.available_rect_before_wrap();
    let bar = rect.with_max_y(rect.top() + BAR);
    let sense = if back { Sense::click() } else { Sense::hover() };
    let response = ui.interact(bar, ui.scope_id().with("here"), sense);
    let painter = ui.painter();
    painter.hline(bar.x_range(), bar.bottom(), Stroke::new(1.0, theme::line()));
    let mut left = bar.left() + 16.0;
    if back {
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
        if response.hovered() {
            painter.rect_filled(bar.with_max_y(bar.bottom() - 0.5), 0, theme::wash_hover());
        }
        let icon = Pos2::new(left + 6.0, bar.center().y);
        let icon = Rect::from_center_size(icon, Vec2::splat(14.0));
        icons::paint(painter, icon, Icon::Left, theme::ink_2());
        left += 22.0;
    }
    let at = Pos2::new(left, bar.center().y);
    painter.text(
        at,
        Align2::LEFT_CENTER,
        title,
        theme::semibold(13.0),
        theme::ink(),
    );
    let rest = rect.with_min_y(bar.bottom());
    if back {
        let builder = UiBuilder::new().id_salt("one of them").max_rect(rest);
        panel::ui(shelf, look, &mut ui.new_child(builder), actions);
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            shelf.chosen.clear();
        }
        return;
    }
    let rest = rest.shrink2(Vec2::new(8.0, 0.0));
    let builder = UiBuilder::new().id_salt("those here").max_rect(rest);
    let ui = &mut ui.new_child(builder);
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut clicked = None;
    egui::ScrollArea::vertical()
        .id_salt(("library here", shelf.map.here_asked))
        .auto_shrink(false)
        .show_rows(ui, list::SMALL, here.rows.len(), |ui, range| {
            for row in &here.rows[range] {
                let response = list::small_row(row, false, ui);
                if response.double_clicked() {
                    actions.push(Action::Open(row.flight.id.clone()));
                } else if response.clicked() {
                    clicked = Some(row.flight.id.clone());
                }
            }
        });
    if let Some(id) = clicked {
        shelf.choose(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(bounds: [f64; 4], zoom: f64) -> Seen {
        Seen { bounds, zoom }
    }

    #[test]
    fn what_was_asked_is_enough_until_the_view_leaves_it() {
        let first = seen([45.0, 6.0, 46.0, 8.0], 9.2);
        let asked = wider(first);
        assert_eq!(asked.zoom, 9.0);
        assert!(covers(asked, first));
        assert!(covers(asked, seen([45.4, 6.8, 46.4, 8.8], 9.4)));
        assert!(!covers(asked, seen([45.0, 8.0, 46.0, 10.0], 9.2)));
        assert!(!covers(asked, seen([46.0, 6.0, 47.0, 8.0], 9.2)));
        assert!(!covers(asked, seen([45.4, 6.8, 45.6, 7.0], 9.6)));
        // Across the antimeridian, and the whole world
        let across = seen([-18.0, 179.0, -17.0, -179.0], 9.0);
        assert!(covers(wider(across), across));
        assert!(!covers(wider(across), seen([-18.0, 6.0, -17.0, 8.0], 9.0)));
        let world = seen([-90.0, -180.0, 90.0, 180.0], 1.0);
        assert!(covers(wider(world), world));
    }

    #[test]
    fn a_field_is_a_place_and_a_town_is_not() {
        let around = |side: f64| Bounds {
            south: 45.0,
            west: 6.0,
            north: 45.0 + side,
            east: 6.0 + side,
        };
        assert!(is_place(&around(0.0)) && is_place(&around(0.001)));
        assert!(!is_place(&around(0.01)));
    }
}
