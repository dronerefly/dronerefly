//! What a frame draws under a point of its view: a symbol, a model or a point of a line, found
//! from where each is on the view as it was drawn ([`Projector`]). What a click picks, and what
//! the pointer is over.

use crate::frame::{Frame, LineLayer, LineShown};
use crate::geo::Local;
use crate::math::Vec3;
use crate::model::ModelLayer;
use crate::symbol::SymbolLayer;
use crate::view::Projector;

/// One of the things a frame draws over the land: its layer, among those of its kind in the
/// frame, and which of the layer's
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Under {
    Symbol {
        layer: usize,
        symbol: usize,
    },
    Model {
        layer: usize,
        model: usize,
    },
    /// A point of a line
    Line {
        layer: usize,
        point: usize,
    },
}

/// The nearest a point of the view among places of a frame, each within its own reach of it,
/// in points: what it came with. Of two as near, the first given.
fn nearest<T>(
    projector: &Projector,
    origin: &Local,
    places: impl Iterator<Item = (T, Vec3, f32)>,
    point: [f32; 2],
) -> Option<T> {
    let placed = projector.local().place(origin);
    places
        .filter_map(|(item, place, reach)| {
            let [x, y] = projector.point(placed.apply(place))?;
            let distance = (x - point[0]).hypot(y - point[1]);
            (distance <= reach).then_some((item, distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(item, _)| item)
}

impl SymbolLayer {
    /// The symbol a point of the view is on, or within `reach` points of: its index. Among
    /// several, the one whose place is the nearest, which tells apart symbols that cover each
    /// other; as near, the one drawn over the other. `scale` is the pixels of a point, which
    /// the symbols' sizes are in.
    pub fn under(
        &self,
        projector: &Projector,
        scale: f32,
        point: [f32; 2],
        reach: f32,
    ) -> Option<usize> {
        let symbols = self
            .symbols
            .iter()
            .enumerate()
            .rev()
            .map(|(index, symbol)| {
                let edge = (symbol.icon.radius + symbol.icon.ring_width / 2.0) / scale.max(1e-3);
                (index, symbol.position, edge + reach)
            });
        nearest(projector, &self.origin, symbols, point)
    }
}

impl ModelLayer {
    /// The model whose place is the nearest a point of the view, within `reach` points of it:
    /// its index. By its place alone, whatever its meshes cover; as near, the one drawn over
    /// the other.
    pub fn under(&self, projector: &Projector, point: [f32; 2], reach: f32) -> Option<usize> {
        let models = self.models.iter().enumerate().rev();
        let models = models.map(|(index, model)| (index, model.position, reach));
        nearest(projector, &self.origin, models, point)
    }
}

impl LineLayer {
    /// The point of the line the nearest a point of the view, within `reach` points of it: its
    /// index. Among the points shown, where they are drawn, as high over the ground as the
    /// line stands; as near, the first along the line. By its points alone, not what joins
    /// them.
    pub fn under(&self, projector: &Projector, point: [f32; 2], reach: f32) -> Option<usize> {
        let shows = |t: f64| match self.shown {
            LineShown::All => true,
            LineShown::Until(until) => t <= until,
            LineShown::Trail { until, span } => t <= until && t >= until - span,
            LineShown::Hidden => false,
        };
        let risen = self.style.risen.clamp(0.0, 1.0);
        let points = self.line.points.iter().enumerate();
        let points = points.filter(|(_, p)| shows(p.t)).map(|(index, p)| {
            let [east, north, height] = p.position;
            let drawn = p.ground + (height - p.ground) * risen;
            (index, [east, north, drawn], reach)
        });
        nearest(projector, &self.line.origin, points, point)
    }
}

impl Frame {
    /// What the frame draws under a point of its view, or within `reach` points of it: what is
    /// drawn over the rest first, a symbol, else a model, else a point of a line, and of two
    /// layers the one drawn over the other. `projector` is the frame's own.
    pub fn under(&self, projector: &Projector, point: [f32; 2], reach: f32) -> Option<Under> {
        // The pixels of a point: the frame is in pixels, its projector in points
        let scale = self.size[1] as f32 / projector.size()[1].max(1.0);
        let layers = |count: usize| (0..count).rev();
        let symbol = layers(self.symbols.len()).find_map(|layer| {
            let symbol = self.symbols[layer].under(projector, scale, point, reach)?;
            Some(Under::Symbol { layer, symbol })
        });
        let model = || {
            layers(self.models.len()).find_map(|layer| {
                let model = self.models[layer].under(projector, point, reach)?;
                Some(Under::Model { layer, model })
            })
        };
        let line = || {
            layers(self.lines.len()).find_map(|layer| {
                let point = self.lines[layer].under(projector, point, reach)?;
                Some(Under::Line { layer, point })
            })
        };
        symbol.or_else(model).or_else(line)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::camera::OrbitCamera;
    use crate::frame::{LineStyle, Style};
    use crate::globe::Globe;
    use crate::line::{Line, LinePoint};
    use crate::model::{Model, ModelLook, ModelSize};
    use crate::symbol::{Disc, Symbol};

    fn local() -> Local {
        Local::new(45.0, 6.0)
    }

    /// A view 800 by 600 points looking straight down at its frame's middle from 1 km, on the
    /// globe as far as `transition`
    fn projector(transition: f32) -> Projector {
        let globe = Globe {
            local: local(),
            transition,
            at: [0.0; 2],
        };
        Projector::new(OrbitCamera::top([0.0; 3], 1000.0), globe, [800.0, 600.0])
    }

    /// Where a place of the frame is on the view
    fn on_view(place: Vec3) -> [f32; 2] {
        projector(0.0).point(place).unwrap()
    }

    /// Symbols at places, each a disc of 8 pixels with a ring of 4: 5 points to its edge at 2
    /// pixels a point
    fn symbols(places: &[Vec3]) -> SymbolLayer {
        let symbols = places.iter().map(|&position| Symbol {
            position,
            icon: Disc {
                radius: 8.0,
                color: [255; 4],
                ring_width: 4.0,
                ring: [0, 0, 0, 255],
            },
        });
        SymbolLayer {
            origin: local(),
            symbols: symbols.collect(),
        }
    }

    fn models(places: &[Vec3]) -> ModelLayer {
        let models = places.iter().map(|&position| Model {
            position,
            size: ModelSize::Pixels(10.0),
            look: ModelLook::Solid,
            over: true,
            stem: None,
            parts: Vec::new(),
        });
        ModelLayer {
            origin: local(),
            models: models.collect(),
        }
    }

    /// A line of points 100 m apart to the east from the frame's middle, a second apart, each
    /// `height` meters over the ground at the sea's level
    fn line(count: usize, height: f32, shown: LineShown, risen: f32) -> LineLayer {
        let points = (0..count).map(|index| LinePoint {
            t: index as f64,
            position: [index as f32 * 100.0, 0.0, height],
            ground: 0.0,
            color: [255; 4],
            breaks: false,
        });
        LineLayer {
            line: Arc::new(Line {
                origin: local(),
                points: points.collect(),
            }),
            shown,
            style: LineStyle {
                width: 3.5,
                casing: None,
                hidden: 0.35,
                curtain: 0.0,
                curtain_shown: 1.0,
                shown: 1.0,
                risen,
            },
        }
    }

    #[test]
    fn a_symbol_is_under_the_points_of_its_disc_and_those_within_reach() {
        let projector = projector(0.0);
        let layer = symbols(&[[0.0; 3], [300.0, 0.0, 0.0]]);
        let [x, y] = on_view([300.0, 0.0, 0.0]);
        assert_eq!(layer.under(&projector, 2.0, [x, y], 0.0), Some(1));
        assert_eq!(layer.under(&projector, 2.0, [400.0, 300.0], 0.0), Some(0));
        // To its ring's outer edge, 5 points from its middle, and no further
        assert_eq!(layer.under(&projector, 2.0, [x + 4.9, y], 0.0), Some(1));
        assert_eq!(layer.under(&projector, 2.0, [x + 5.1, y], 0.0), None);
        // But within reach
        assert_eq!(layer.under(&projector, 2.0, [x + 8.9, y], 4.0), Some(1));
        assert_eq!(layer.under(&projector, 2.0, [x + 9.1, y], 4.0), None);
        // At one pixel a point, its disc is twice as many points wide
        assert_eq!(layer.under(&projector, 1.0, [x + 9.9, y], 0.0), Some(1));
    }

    #[test]
    fn of_symbols_that_cover_each_other_the_nearest_is_under_the_point() {
        let projector = projector(0.0);
        // 3 m apart: 2 points on the view, each 5 points wide
        let layer = symbols(&[[0.0; 3], [3.0, 0.0, 0.0], [6.0, 0.0, 0.0]]);
        let [x, y] = on_view([3.0, 0.0, 0.0]);
        assert_eq!(layer.under(&projector, 2.0, [x - 0.5, y], 0.0), Some(1));
        assert_eq!(layer.under(&projector, 2.0, [x - 4.0, y], 0.0), Some(0));
        assert_eq!(layer.under(&projector, 2.0, [x + 4.0, y], 0.0), Some(2));
        // At the same place: the last, drawn over the other
        let layer = symbols(&[[0.0; 3], [0.0; 3]]);
        assert_eq!(layer.under(&projector, 2.0, [400.0, 300.0], 0.0), Some(1));
    }

    #[test]
    fn nothing_is_under_a_point_on_the_far_side_of_the_globe() {
        // Half a world east of the view, where its point of the frame would be far to the
        // right: on the globe it doesn't show
        let far = local().position(45.0, -174.0, 0.0);
        let layer = symbols(&[far]);
        assert_eq!(projector(1.0).point(far), None);
        for x in [0.0, 400.0, 800.0] {
            assert_eq!(layer.under(&projector(1.0), 2.0, [x, 300.0], 1e6), None);
        }
        assert_eq!(
            layer.under(&projector(0.0), 2.0, [400.0, 300.0], 1e9),
            Some(0)
        );
    }

    #[test]
    fn a_model_is_under_the_points_within_reach_of_its_place() {
        let projector = projector(0.0);
        let layer = models(&[[0.0; 3], [300.0, 0.0, 0.0], [300.0, 0.0, 0.0]]);
        let [x, y] = on_view([300.0, 0.0, 0.0]);
        // The last of two at a place, drawn over the other
        assert_eq!(layer.under(&projector, [x + 7.0, y], 8.0), Some(2));
        assert_eq!(layer.under(&projector, [x + 9.0, y], 8.0), None);
        assert_eq!(layer.under(&projector, [400.0, 300.0 - 7.0], 8.0), Some(0));
    }

    #[test]
    fn a_point_of_a_line_is_under_the_points_within_reach_of_where_it_is_drawn() {
        let projector = projector(0.0);
        let [x, y] = on_view([200.0, 0.0, 0.0]);
        let all = line(5, 0.0, LineShown::All, 1.0);
        assert_eq!(all.under(&projector, [x + 3.0, y - 3.0], 10.0), Some(2));
        assert_eq!(all.under(&projector, [x, y - 11.0], 10.0), None);
        // Between two points, the nearest
        let [next, _] = on_view([300.0, 0.0, 0.0]);
        assert!(next - x > 20.0);
        assert_eq!(all.under(&projector, [next - 9.0, y], 10.0), Some(3));
        assert_eq!(all.under(&projector, [(x + next) / 2.0, y], 10.0), None);
        // Only the points shown
        let until = line(5, 0.0, LineShown::Until(1.5), 1.0);
        assert_eq!(until.under(&projector, [x, y], 10.0), None);
        let [second, _] = on_view([100.0, 0.0, 0.0]);
        assert_eq!(until.under(&projector, [second, y], 10.0), Some(1));
        let trail = LineShown::Trail {
            until: 3.0,
            span: 1.0,
        };
        let trail = line(5, 0.0, trail, 1.0);
        assert_eq!(trail.under(&projector, [second, y], 10.0), None);
        assert_eq!(trail.under(&projector, [x, y], 10.0), Some(2));
        let hidden = line(5, 0.0, LineShown::Hidden, 1.0);
        assert_eq!(hidden.under(&projector, [x, y], 10.0), None);
        // A point twice on the line, as where an aircraft hovers: the first
        let mut twice = line(5, 0.0, LineShown::All, 1.0);
        let points = &mut Arc::get_mut(&mut twice.line).unwrap().points;
        points[3].position = points[2].position;
        assert_eq!(twice.under(&projector, [x, y], 10.0), Some(2));
    }

    #[test]
    fn a_line_sunk_onto_the_ground_is_picked_where_it_is_drawn() {
        let projector = projector(0.0);
        // 500 m up, half way to the eye: twice as far from the middle of the view
        let [high, y] = on_view([200.0, 0.0, 500.0]);
        let [low, _] = on_view([200.0, 0.0, 0.0]);
        assert!(high - low > 100.0);
        let stands = line(5, 500.0, LineShown::All, 1.0);
        assert_eq!(stands.under(&projector, [high, y], 10.0), Some(2));
        assert_eq!(stands.under(&projector, [low, y], 10.0), Some(1));
        let sunk = line(5, 500.0, LineShown::All, 0.0);
        assert_eq!(sunk.under(&projector, [low, y], 10.0), Some(2));
        assert_eq!(sunk.under(&projector, [high, y], 10.0), Some(4));
    }

    #[test]
    fn what_is_drawn_over_the_rest_is_what_is_under_a_point() {
        let projector = projector(0.0);
        let frame = |symbols: Vec<SymbolLayer>, models: Vec<ModelLayer>| Frame {
            local: local(),
            map: None,
            land: Vec::new(),
            buildings: Vec::new(),
            lines: vec![line(5, 0.0, LineShown::All, 1.0)],
            models,
            symbols,
            camera: OrbitCamera::top([0.0; 3], 1000.0),
            // 2 pixels a point
            size: [1600, 1200],
            globe: 0.0,
            fog: None,
            style: Style {
                background: [0, 0, 0, 255],
                sky: None,
                ground: [10, 10, 10, 255],
                light: crate::light::Light::default(),
                windows: false,
                shadows: true,
                trees: true,
            },
        };
        let middle = [400.0, 300.0];
        let east = on_view([200.0, 0.0, 0.0]);
        // A symbol, a model and a line's first point at the middle of the view
        let all = frame(
            vec![symbols(&[[0.0; 3]]), symbols(&[[0.0; 3]])],
            vec![models(&[[0.0; 3]])],
        );
        let symbol = Under::Symbol {
            layer: 1,
            symbol: 0,
        };
        assert_eq!(all.under(&projector, middle, 4.0), Some(symbol));
        // Elsewhere, the line alone
        let point = Under::Line { layer: 0, point: 2 };
        assert_eq!(all.under(&projector, east, 4.0), Some(point));
        assert_eq!(all.under(&projector, [100.0, 100.0], 4.0), None);
        // Without the symbols, the model, then the line
        let model = Under::Model { layer: 0, model: 0 };
        let no_symbol = frame(Vec::new(), vec![models(&[[0.0; 3]])]);
        assert_eq!(no_symbol.under(&projector, middle, 4.0), Some(model));
        let line_only = frame(Vec::new(), Vec::new());
        let first = Under::Line { layer: 0, point: 0 };
        assert_eq!(line_only.under(&projector, middle, 4.0), Some(first));
        // The symbols' sizes are in the frame's pixels: 5 points to their edge
        let [x, y] = middle;
        let symbols_only = frame(vec![symbols(&[[0.0; 3]])], Vec::new());
        let symbol = Under::Symbol {
            layer: 0,
            symbol: 0,
        };
        assert_eq!(
            symbols_only.under(&projector, [x, y - 4.9], 0.0),
            Some(symbol)
        );
        assert_eq!(symbols_only.under(&projector, [x, y - 5.1], 0.0), None);
    }
}
