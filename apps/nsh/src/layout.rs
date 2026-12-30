//! How the panels of a view share its room: a tree of rows and columns, which the user pulls and
//! rearranges.

use serde::{Deserialize, Serialize};

use crate::panels::Panel;

/// Between two panels
pub const LINE: f32 = 1.0;
/// A panel's title, all that is left of it once folded
pub const TITLE: f32 = 34.0;
/// A panel folded in a row: its title up its side
pub const FOLDED: f32 = 28.0;
/// The least a panel is pulled to
const LEAST: f32 = 40.0;
/// Pulled under this, it folds
const SNAP: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Along {
    Row,
    Column,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "Written", into = "Written")]
pub enum Node {
    Leaf {
        panel: Panel,
        weight: f32,
        folded: bool,
    },
    Split {
        along: Along,
        weight: f32,
        nodes: Vec<Node>,
    },
}

/// A node as it is kept: its panels by their ids
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Written {
    Panel {
        panel: String,
        weight: f32,
        #[serde(default)]
        folded: bool,
    },
    Row {
        row: Vec<Written>,
        weight: f32,
    },
    Column {
        column: Vec<Written>,
        weight: f32,
    },
}

impl From<Node> for Written {
    fn from(node: Node) -> Written {
        match node {
            Node::Leaf {
                panel,
                weight,
                folded,
            } => Written::Panel {
                panel: panel.id().to_owned(),
                weight,
                folded,
            },
            Node::Split {
                along,
                weight,
                nodes,
            } => {
                let nodes = nodes.into_iter().map(Written::from).collect();
                match along {
                    Along::Row => Written::Row { row: nodes, weight },
                    Along::Column => Written::Column {
                        column: nodes,
                        weight,
                    },
                }
            }
        }
    }
}

impl Written {
    /// None without a panel this version knows
    fn read(self) -> Option<Node> {
        let (along, weight, nodes) = match self {
            Written::Panel {
                panel,
                weight,
                folded,
            } => {
                return Some(Node::Leaf {
                    panel: Panel::from_id(&panel)?,
                    weight,
                    folded,
                });
            }
            Written::Row { row, weight } => (Along::Row, weight, row),
            Written::Column { column, weight } => (Along::Column, weight, column),
        };
        let nodes: Vec<Node> = nodes.into_iter().filter_map(Written::read).collect();
        (!nodes.is_empty()).then_some(Node::Split {
            along,
            weight,
            nodes,
        })
    }
}

impl From<Written> for Node {
    fn from(written: Written) -> Node {
        written.read().unwrap_or_else(|| row(1.0, []))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn has(&self, [x, y]: [f32; 2]) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }

    /// Between it and another, whose share is given
    pub fn towards(self, to: Area, share: f32) -> Area {
        let between = |from: f32, to: f32| (from + (to - from) * share).round();
        Area {
            x: between(self.x, to.x),
            y: between(self.y, to.y),
            w: between(self.w, to.w),
            h: between(self.h, to.h),
        }
    }

    /// The half of it on a side
    pub fn half(self, side: Side) -> Area {
        let Area { x, y, w, h } = self;
        match side {
            Side::Left => Area { w: w / 2.0, ..self },
            Side::Right => Area {
                x: x + w / 2.0,
                w: w / 2.0,
                ..self
            },
            Side::Top => Area { h: h / 2.0, ..self },
            Side::Bottom => Area {
                y: y + h / 2.0,
                h: h / 2.0,
                ..self
            },
        }
    }

    /// The side a point of it is the nearest to
    pub fn side(&self, [x, y]: [f32; 2]) -> Side {
        let (x, y) = ((x - self.x) / self.w, (y - self.y) / self.h);
        let sides = [
            (x, Side::Left),
            (1.0 - x, Side::Right),
            (y, Side::Top),
            (1.0 - y, Side::Bottom),
        ];
        let nearest = sides.into_iter().min_by(|a, b| a.0.total_cmp(&b.0));
        nearest.expect("four sides").1
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// Where a panel is
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub panel: Panel,
    pub area: Area,
    pub folded: bool,
    /// Folded in a row: its title is up its side
    pub upright: bool,
    /// The last of its column, or under no other chart: it writes the time
    pub last: bool,
}

/// The line between two nodes, which moves them
#[derive(Debug, Clone, PartialEq)]
pub struct Handle {
    /// The way down to their parent, then the first of the two and the other
    pub path: Vec<usize>,
    pub between: [usize; 2],
    pub along: Along,
    pub area: Area,
    /// How long the first of the two is, and both
    pub first: f32,
    pub both: f32,
}

pub fn leaf(panel: Panel, weight: f32) -> Node {
    Node::Leaf {
        panel,
        weight,
        folded: false,
    }
}

pub fn folded(panel: Panel) -> Node {
    Node::Leaf {
        panel,
        weight: 1.0,
        folded: true,
    }
}

pub fn row(weight: f32, nodes: impl Into<Vec<Node>>) -> Node {
    Node::Split {
        along: Along::Row,
        weight,
        nodes: nodes.into(),
    }
}

pub fn column(weight: f32, nodes: impl Into<Vec<Node>>) -> Node {
    Node::Split {
        along: Along::Column,
        weight,
        nodes: nodes.into(),
    }
}

impl Node {
    fn weight(&self) -> f32 {
        match self {
            Node::Leaf { weight, .. } | Node::Split { weight, .. } => *weight,
        }
    }

    fn weight_mut(&mut self) -> &mut f32 {
        match self {
            Node::Leaf { weight, .. } | Node::Split { weight, .. } => weight,
        }
    }

    fn is_folded(&self) -> bool {
        matches!(self, Node::Leaf { folded: true, .. })
    }

    fn shows(&self, has: &dyn Fn(Panel) -> bool) -> bool {
        match self {
            Node::Leaf { panel, .. } => has(*panel),
            Node::Split { nodes, .. } => nodes.iter().any(|node| node.shows(has)),
        }
    }

    /// The panels the flight `has` in an area, and the lines between them
    pub fn places(&self, area: Area, has: &dyn Fn(Panel) -> bool) -> (Vec<Place>, Vec<Handle>) {
        let (mut places, mut handles) = (Vec::new(), Vec::new());
        if self.shows(has) {
            self.place(
                area,
                has,
                None,
                true,
                &mut Vec::new(),
                &mut (&mut places, &mut handles),
            );
        }
        (places, handles)
    }

    fn place(
        &self,
        area: Area,
        has: &dyn Fn(Panel) -> bool,
        parent: Option<Along>,
        last: bool,
        path: &mut Vec<usize>,
        out: &mut (&mut Vec<Place>, &mut Vec<Handle>),
    ) {
        let (along, nodes) = match self {
            Node::Leaf { panel, folded, .. } => {
                out.0.push(Place {
                    panel: *panel,
                    area,
                    folded: *folded,
                    upright: *folded && parent == Some(Along::Row),
                    last,
                });
                return;
            }
            Node::Split { along, nodes, .. } => (*along, nodes),
        };
        let shown: Vec<(usize, &Node)> = nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.shows(has))
            .collect();
        let whole = match along {
            Along::Row => area.w,
            Along::Column => area.h,
        };
        let fold = match along {
            Along::Row => FOLDED,
            Along::Column => TITLE,
        };
        let open = |node: &&(usize, &Node)| !node.1.is_folded();
        let taken = (shown.len() - 1) as f32 * LINE
            + shown.iter().filter(|node| node.1.is_folded()).count() as f32 * fold;
        let weights: f32 = shown
            .iter()
            .filter(open)
            .map(|(_, node)| node.weight())
            .sum();
        let room = (whole - taken).max(0.0);
        let size_of = |node: &Node| match node.is_folded() {
            true => fold,
            false => room * node.weight() / weights,
        };
        let mut at = 0.0;
        for (order, (index, node)) in shown.iter().enumerate() {
            let size = size_of(node);
            if order > 0 {
                let before = shown[order - 1];
                if !before.1.is_folded() && !node.is_folded() {
                    out.1.push(Handle {
                        path: path.clone(),
                        between: [before.0, *index],
                        along,
                        area: cut(area, along, at, LINE),
                        first: size_of(before.1),
                        both: size_of(before.1) + size,
                    });
                }
                at += LINE;
            }
            let next_is_chart = matches!(
                shown.get(order + 1),
                Some((
                    _,
                    Node::Leaf {
                        panel: Panel::Chart(_),
                        folded: false,
                        ..
                    }
                ))
            );
            path.push(*index);
            let last = along == Along::Row || !next_is_chart;
            node.place(
                cut(area, along, at, size),
                has,
                Some(along),
                last,
                path,
                out,
            );
            path.pop();
            at += size;
        }
    }

    fn at(&mut self, path: &[usize]) -> Option<&mut Node> {
        let Some((first, rest)) = path.split_first() else {
            return Some(self);
        };
        match self {
            Node::Split { nodes, .. } => nodes.get_mut(*first)?.at(rest),
            Node::Leaf { .. } => None,
        }
    }

    /// Moves a line by some points since it was grabbed, when the first of the two nodes it is
    /// between was `first` points long: they share their room otherwise. A panel left with too
    /// little folds, and opens again with the room it had.
    pub fn pull(&mut self, handle: &Handle, first: f32, by: f32) {
        let both = handle.both;
        let Some(Node::Split { nodes, .. }) = self.at(&handle.path) else {
            return;
        };
        let [a, b] = handle.between;
        if a >= nodes.len() || b >= nodes.len() || both < 2.0 * LEAST {
            return;
        }
        let weights = nodes[a].weight() + nodes[b].weight();
        let to = first + by;
        let squeezed = match () {
            () if to < SNAP => Some(a),
            () if both - to < SNAP => Some(b),
            () => None,
        };
        let folds = squeezed.is_some_and(|at| match &mut nodes[at] {
            Node::Leaf { folded, .. } => {
                *folded = true;
                true
            }
            Node::Split { .. } => false,
        });
        let share = if folds { first } else { to }.clamp(LEAST, both - LEAST) / both;
        *nodes[a].weight_mut() = weights * share;
        *nodes[b].weight_mut() = weights * (1.0 - share);
    }

    pub fn toggle_fold(&mut self, which: Panel) {
        match self {
            Node::Leaf { panel, folded, .. } if *panel == which => *folded = !*folded,
            Node::Leaf { .. } => {}
            Node::Split { nodes, .. } => {
                for node in nodes {
                    node.toggle_fold(which);
                }
            }
        }
    }

    /// The panels in it, in the order of the tree
    pub fn panels(&self) -> Vec<Panel> {
        match self {
            Node::Leaf { panel, .. } => vec![*panel],
            Node::Split { nodes, .. } => nodes.iter().flat_map(Node::panels).collect(),
        }
    }

    /// With one more panel, under those of the last column
    #[must_use]
    pub fn with(&self, panel: Panel) -> Node {
        let under = |node: Node| {
            let whole = node.weight();
            let mut nodes = match node {
                Node::Split {
                    along: Along::Column,
                    nodes,
                    ..
                } => nodes,
                mut node => {
                    *node.weight_mut() = 1.0;
                    vec![node]
                }
            };
            let open = nodes.iter().filter(|node| !node.is_folded());
            let (sum, count) = open.fold((0.0, 0), |(sum, n), node| (sum + node.weight(), n + 1));
            // As much room as the others have on average
            let weight = if count > 0 { sum / count as f32 } else { 1.0 };
            nodes.push(leaf(panel, weight));
            column(whole, nodes)
        };
        match self.clone() {
            Node::Split { nodes, .. } if nodes.is_empty() => leaf(panel, 1.0),
            Node::Split {
                along: Along::Row,
                weight,
                mut nodes,
            } => {
                let last = nodes.pop().expect("a node");
                nodes.push(under(last));
                row(weight, nodes)
            }
            node => under(node),
        }
    }

    /// Without one of its panels
    #[must_use]
    pub fn removed(&self, panel: Panel) -> Node {
        let left = self.clone().without(panel, &mut None);
        left.map_or(row(1.0, []), Node::flattened)
    }

    /// Takes a panel to a side of another
    #[must_use]
    pub fn moved(&self, panel: Panel, to: Panel, side: Side) -> Node {
        if panel == to {
            return self.clone();
        }
        let mut taken = None;
        let Some(mut tree) = self.clone().without(panel, &mut taken) else {
            return self.clone();
        };
        let Some(taken) = taken else {
            return self.clone();
        };
        tree.put(&taken, to, side);
        tree.flattened()
    }

    fn without(self, which: Panel, taken: &mut Option<Node>) -> Option<Node> {
        match self {
            Node::Leaf { panel, .. } if panel == which => {
                *taken = Some(self);
                None
            }
            Node::Leaf { .. } => Some(self),
            Node::Split {
                along,
                weight,
                nodes,
            } => {
                let nodes: Vec<Node> = nodes
                    .into_iter()
                    .filter_map(|node| node.without(which, taken))
                    .collect();
                (!nodes.is_empty()).then_some(Node::Split {
                    along,
                    weight,
                    nodes,
                })
            }
        }
    }

    fn put(&mut self, new: &Node, beside: Panel, side: Side) {
        match self {
            Node::Leaf { panel, weight, .. } if *panel == beside => {
                let whole = std::mem::replace(weight, 1.0);
                let mut new = new.clone();
                *new.weight_mut() = 1.0;
                let old = self.clone();
                let nodes = match side {
                    Side::Left | Side::Top => vec![new, old],
                    Side::Right | Side::Bottom => vec![old, new],
                };
                *self = match side {
                    Side::Left | Side::Right => row(whole, nodes),
                    Side::Top | Side::Bottom => column(whole, nodes),
                };
            }
            Node::Leaf { .. } => {}
            Node::Split { nodes, .. } => {
                for node in nodes {
                    node.put(new, beside, side);
                }
            }
        }
    }

    /// Without the splits of one node, nor a row right in a row
    fn flattened(self) -> Node {
        let Node::Split {
            along,
            weight,
            nodes,
        } = self
        else {
            return self;
        };
        let mut flat = Vec::new();
        for node in nodes.into_iter().map(Node::flattened) {
            match node {
                Node::Split {
                    along: inner,
                    weight,
                    nodes,
                } if inner == along => {
                    let whole: f32 = nodes.iter().map(Node::weight).sum();
                    flat.extend(nodes.into_iter().map(|mut node| {
                        *node.weight_mut() *= weight / whole;
                        node
                    }));
                }
                node => flat.push(node),
            }
        }
        if flat.len() == 1 {
            let mut only = flat.remove(0);
            *only.weight_mut() = weight;
            return only;
        }
        Node::Split {
            along,
            weight,
            nodes: flat,
        }
    }
}

/// The part of an area from `at`, `size` long
fn cut(area: Area, along: Along, at: f32, size: f32) -> Area {
    match along {
        Along::Row => Area {
            x: area.x + at,
            w: size,
            ..area
        },
        Along::Column => Area {
            y: area.y + at,
            h: size,
            ..area
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_is_kept_without_the_panels_unknown() {
        let mut layout = flight();
        layout.toggle_fold(Panel::Events);
        let json = serde_json::to_string(&layout).unwrap();
        assert_eq!(serde_json::from_str::<Node>(&json).unwrap(), layout);
        let without: Node = serde_json::from_str(&json.replace("events", "to come")).unwrap();
        assert_eq!(
            without.panels(),
            [Panel::Map, Panel::States, Panel::Details]
        );
        let nothing: Node = serde_json::from_str(r#"{"panel":"to come","weight":1}"#).unwrap();
        assert!(nothing.panels().is_empty());
    }

    const WHOLE: Area = Area {
        x: 0.0,
        y: 0.0,
        w: 1001.0,
        h: 600.0,
    };

    fn flight() -> Node {
        row(
            1.0,
            [
                column(
                    3.0,
                    [
                        leaf(Panel::Map, 2.0),
                        row(1.0, [leaf(Panel::States, 1.0), leaf(Panel::Events, 1.0)]),
                    ],
                ),
                leaf(Panel::Details, 1.0),
            ],
        )
    }

    fn area_of(node: &Node, panel: Panel) -> Area {
        let (places, _) = node.places(WHOLE, &|_| true);
        places.iter().find(|p| p.panel == panel).unwrap().area
    }

    #[test]
    fn the_panels_fill_the_room_and_a_missing_one_leaves_its_own() {
        assert_eq!(area_of(&flight(), Panel::Map).w, 750.0);
        assert_eq!(area_of(&flight(), Panel::Details).w, 250.0);
        let (places, handles) = flight().places(WHOLE, &|panel| panel != Panel::Events);
        let states = places.iter().find(|p| p.panel == Panel::States).unwrap();
        assert_eq!(states.area.w, 750.0);
        assert_eq!((places.len(), handles.len()), (3, 2));
        assert_eq!(flight().places(WHOLE, &|_| false), (vec![], vec![]));
    }

    #[test]
    fn a_line_moves_only_what_is_beside_it() {
        let mut layout = flight();
        let (_, handles) = layout.places(WHOLE, &|_| true);
        let outer = handles.iter().find(|h| h.path.is_empty()).unwrap();
        layout.pull(outer, outer.first, 500.0 - outer.first);
        assert_eq!(area_of(&layout, Panel::Details).w, 500.0);
        // Never to nothing
        layout.pull(outer, 500.0, -580.0);
        assert_eq!(area_of(&layout, Panel::Map).w.round(), LEAST);
    }

    #[test]
    fn a_panel_left_with_too_little_folds_and_opens_as_it_was() {
        let mut layout = flight();
        let before = area_of(&layout, Panel::Details).w;
        let (_, handles) = layout.places(WHOLE, &|_| true);
        let outer = handles.iter().find(|h| h.path.is_empty()).unwrap();
        let far = outer.both - outer.first;
        layout.pull(outer, outer.first, far - LEAST);
        assert_eq!(area_of(&layout, Panel::Details).w.round(), LEAST);
        layout.pull(outer, outer.first, far - 10.0);
        assert_eq!(area_of(&layout, Panel::Details).w, FOLDED);
        layout.toggle_fold(Panel::Details);
        assert_eq!(area_of(&layout, Panel::Details).w.round(), before.round());
    }

    #[test]
    fn a_folded_panel_keeps_its_title_and_gives_its_room() {
        let mut layout = flight();
        layout.toggle_fold(Panel::Map);
        assert_eq!(area_of(&layout, Panel::Map).h, TITLE);
        assert_eq!(area_of(&layout, Panel::States).h, 600.0 - TITLE - LINE);
        layout.toggle_fold(Panel::Events);
        let (places, _) = layout.places(WHOLE, &|_| true);
        let events = places.iter().find(|p| p.panel == Panel::Events).unwrap();
        assert!(events.upright && events.area.w == FOLDED);
    }

    #[test]
    fn a_panel_moves_beside_another_and_no_empty_split_stays() {
        let layout = flight().moved(Panel::Details, Panel::Events, Side::Right);
        let events = area_of(&layout, Panel::Events);
        assert_eq!(
            area_of(&layout, Panel::Details).x,
            events.x + events.w + LINE
        );
        assert_eq!(area_of(&layout, Panel::Map).w, WHOLE.w);
        // To where it is: as before
        assert_eq!(flight().moved(Panel::Map, Panel::Map, Side::Left), flight());
        let nodes = |node: &Node| node.places(WHOLE, &|_| true).0.len();
        assert_eq!(nodes(&layout), nodes(&flight()));
    }

    #[test]
    fn the_side_is_the_nearest() {
        let area = Area {
            x: 10.0,
            y: 10.0,
            w: 100.0,
            h: 100.0,
        };
        assert_eq!(area.side([15.0, 60.0]), Side::Left);
        assert_eq!(area.side([60.0, 105.0]), Side::Bottom);
        assert_eq!(area.half(Side::Bottom).y, 60.0);
    }

    #[test]
    fn a_panel_added_goes_under_the_last_column_and_can_be_removed() {
        let empty = row(1.0, []);
        let one = empty.with(Panel::Map);
        assert_eq!(one, leaf(Panel::Map, 1.0));
        let two = one.with(Panel::Events);
        assert_eq!(two.panels(), [Panel::Map, Panel::Events]);
        let wide = row(1.0, [leaf(Panel::Map, 2.0), leaf(Panel::Details, 1.0)]);
        let three = wide.with(Panel::Events);
        let whole = Area {
            w: 301.0,
            h: 201.0,
            ..Area::default()
        };
        let (places, _) = three.places(whole, &|_| true);
        assert_eq!(places[2].panel, Panel::Events);
        assert_eq!((places[2].area.x, places[2].area.h), (201.0, 100.0));
        assert_eq!(three.removed(Panel::Events), wide);
        assert_eq!(one.removed(Panel::Map), empty);
        assert!(empty.places(whole, &|_| true).0.is_empty());
    }
}
