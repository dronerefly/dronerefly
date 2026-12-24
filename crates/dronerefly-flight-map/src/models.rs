//! The models of a flight: the aircraft and its camera, the arcs of the obstacles around it
//! and the home point, made of a few plain volumes.

use dronerefly_map::math::Mat4;
use dronerefly_map::math::{self, Vec3};
use dronerefly_map::mesh::{add_box, ring_indices, Mesh, SolidVertex};
use dronerefly_model::Airframe;

/// The colors of the aircraft, as the attitude panel draws it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AircraftColors {
    /// The front arms and their propellers, as the lights of a drone's front
    pub front: [u8; 4],
    /// The rear arms and their propellers
    pub rear: [u8; 4],
    pub body: [u8; 4],
    /// The sides of the body, as the outline of the attitude panel's
    pub edge: [u8; 4],
}

/// The frame of a multirotor, in the units of the attitude panel: the bearing of each arm in
/// degrees clockwise from the nose, how long they are from the middle, how wide its propellers
/// are, and whether each arm has two, one over the other
struct Layout {
    arms: &'static [f32],
    arm: f32,
    propeller: f32,
    coaxial: bool,
}

/// How high the propellers are over the arms, and the lower ones of a coaxial frame under them
const PROPELLER_HEIGHT: f32 = 0.07;
const LOWER_PROPELLER_HEIGHT: f32 = -0.08;

/// The frame of an airframe: the quad's arms as long as the body is wide, more arms longer and
/// their propellers narrower, so that they never meet. The shapes without a model of their own are
/// drawn as a quad. None for a wing.
fn layout(airframe: Airframe) -> Option<Layout> {
    let x4 = &[45.0, -45.0, -135.0, 135.0];
    match airframe {
        Airframe::Quad
        | Airframe::Tri
        | Airframe::Plane
        | Airframe::Vtol
        | Airframe::Helicopter
        | Airframe::Rover => Some(Layout {
            arms: x4,
            arm: 0.877,
            propeller: 0.34,
            coaxial: false,
        }),
        Airframe::Hexa => Some(Layout {
            arms: &[30.0, -30.0, -90.0, -150.0, 150.0, 90.0],
            arm: 0.92,
            propeller: 0.38,
            coaxial: false,
        }),
        Airframe::Octo => Some(Layout {
            arms: &[22.5, -22.5, -67.5, -112.5, -157.5, 157.5, 112.5, 67.5],
            arm: 1.0,
            propeller: 0.34,
            coaxial: false,
        }),
        Airframe::OctoQuad => Some(Layout {
            arms: x4,
            arm: 0.877,
            propeller: 0.34,
            coaxial: true,
        }),
        Airframe::Wing => None,
    }
}

/// Where a rotor of a multirotor turns, on the arm at `bearing` degrees clockwise from the nose,
/// the lower of a coaxial pair if `lower`: the middle of its propeller and how wide it is. None
/// for a wing, or a bearing without an arm.
pub fn rotor_place(airframe: Airframe, bearing: f64, lower: bool) -> Option<(Vec3, f32)> {
    let layout = layout(airframe)?;
    let bearing = bearing as f32;
    let arm = layout.arms.iter().find(|&&arm| {
        (arm - bearing)
            .rem_euclid(360.0)
            .min((bearing - arm).rem_euclid(360.0))
            < 1.0
    })?;
    let (sin, cos) = arm.to_radians().sin_cos();
    let height = match lower && layout.coaxial {
        true => LOWER_PROPELLER_HEIGHT,
        false => PROPELLER_HEIGHT,
    };
    Some((
        [sin * layout.arm, cos * layout.arm, height],
        layout.propeller,
    ))
}
/// The body, front first, and where the camera's lens is on it
const BODY: [[f32; 2]; 4] = [[0.2, 0.32], [-0.2, 0.32], [-0.22, -0.3], [0.22, -0.3]];
pub const LENS: Vec3 = [0.0, 0.3, 0.08];
/// How far the camera's picture is from its lens, in units of the models: the aircraft is two
pub const CAMERA_DEPTH: f32 = 1.4;

/// The wing's pusher propeller, behind the middle of its trailing edge, upright, facing ahead
pub const PUSHER: Vec3 = [0.0, -0.44, 0.065];
pub const PUSHER_RADIUS: f32 = 0.26;

/// The aircraft of a frame as the attitude panel draws it, nose to the north (+y), about two
/// units wide
pub fn aircraft_mesh(airframe: Airframe, colors: AircraftColors) -> Mesh<SolidVertex> {
    match layout(airframe) {
        Some(layout) => multirotor_mesh(&layout, colors),
        None => wing_mesh(colors),
    }
}

/// A multirotor in volumes as Rerun shows its model: a frame of tubes with its front arms in
/// their color, motors, propellers as translucent discs in a ring, a pair on each arm of a
/// coaxial frame, and a body over the roots of the arms with the camera's gimbal under its nose
fn multirotor_mesh(layout: &Layout, colors: AircraftColors) -> Mesh<SolidVertex> {
    let mut mesh = Mesh::default();
    let end = |bearing: f32, length: f32| {
        let (sin, cos) = bearing.to_radians().sin_cos();
        [sin * length, cos * length]
    };
    let ahead = |bearing: f32| bearing.abs() < 90.0;
    let heights: &[f32] = match layout.coaxial {
        true => &[PROPELLER_HEIGHT, LOWER_PROPELLER_HEIGHT],
        false => &[PROPELLER_HEIGHT],
    };
    for &bearing in layout.arms {
        let color = if ahead(bearing) {
            colors.front
        } else {
            colors.rear
        };
        let [x, y] = end(bearing, layout.arm);
        let [rx, ry] = end(bearing, 0.26);
        // From just inside the body, so that no arm goes through it: a painter that sorts
        // triangles, with no depth, can draw it right
        add_tube(&mut mesh, [rx, ry, 0.0], [x, y, 0.0], 0.04, color);
        add_disc(&mut mesh, [x, y, 0.01], 0.07, 0.05, color);
        if layout.coaxial {
            add_disc(&mut mesh, [x, y, -0.03], 0.07, 0.04, color);
        }
        for &z in heights {
            add_ring(&mut mesh, [x, y, z], layout.propeller, 0.022, color);
        }
    }
    // The body: its top and bottom, and its sides in the color of the outline
    let (top, bottom) = (0.1, -0.06);
    let at = |i: usize, z: f32| [BODY[i][0], BODY[i][1], z];
    for (z, normal) in [(top, [0.0, 0.0, 1.0]), (bottom, [0.0, 0.0, -1.0])] {
        let first = mesh.vertices.len() as u32;
        for i in 0..4 {
            mesh.vertices.push(SolidVertex {
                position: at(i, z),
                normal,
                color: colors.body,
            });
        }
        mesh.indices
            .extend(ring_indices(1).iter().map(|i| i + first));
    }
    for i in 0..4 {
        let j = (i + 1) % 4;
        let along = math::sub(at(j, 0.0), at(i, 0.0));
        // Out of the body, whose corners go counterclockwise
        let normal = math::normalize([along[1], -along[0], 0.0]);
        let first = mesh.vertices.len() as u32;
        for position in [at(i, bottom), at(j, bottom), at(j, top), at(i, top)] {
            mesh.vertices.push(SolidVertex {
                position,
                normal,
                color: colors.edge,
            });
        }
        mesh.indices
            .extend(ring_indices(1).iter().map(|i| i + first));
    }
    // The gimbal, a ball under the nose
    add_ball(&mut mesh, [0.0, 0.3, -0.03], 0.075, colors.edge);
    // Last, so that what they cover is drawn first: the propellers, translucent
    for &bearing in layout.arms {
        let [r, g, b, _] = if ahead(bearing) {
            colors.front
        } else {
            colors.rear
        };
        let [x, y] = end(bearing, layout.arm);
        for &z in heights {
            add_flat_disc(&mut mesh, [x, y, z], layout.propeller, [r, g, b, 40]);
        }
    }
    mesh
}

/// The right half of the wing, from the nose around its outline, x right, y ahead: the
/// leading edge to the tip, the tip, and the trailing edge back to the middle, the elevon cut
/// out of it
const NOSE: [f32; 2] = [0.0, 0.5];
const TIP_FRONT: [f32; 2] = [1.0, -0.12];
const TIP_BACK: [f32; 2] = [1.0, -0.42];
const ROOT_BACK: [f32; 2] = [0.0, -0.28];
/// The right elevon: its hinge from the inner end to the outer, then its trailing edge from the
/// outer end to the inner, on the wing's trailing edge, clear of the propeller
const ELEVON: [[f32; 2]; 4] = [
    [0.3, -0.202],
    [0.96, -0.2944],
    [0.96, -0.4144],
    [0.3, -0.322],
];
/// How far an elevon turns either way at the end of its servo, in radians
const ELEVON_THROW: f32 = 0.5;
/// The wing's thickness, and its elevons' a little less, so that their faces never meet
const WING_HALF: f32 = 0.025;
const ELEVON_HALF: f32 = 0.02;
/// Half the thickness of a winglet, on the inside of the tip
const WINGLET_HALF: f32 = 0.007;

/// The flying wing, in the quad's style: a delta two units wide, thin, its leading edge in the
/// color of the quad's front arms, a winglet up at each tip, a pod along its middle, and the
/// pusher propeller behind it, upright, as a translucent disc in a ring around its motor. Its
/// elevons are apart: [`elevon_mesh`], turned by [`elevon_placed`].
fn wing_mesh(colors: AircraftColors) -> Mesh<SolidVertex> {
    let mut mesh = Mesh::default();
    let strip = 0.12;
    let behind = |[x, y]: [f32; 2]| [x, y - strip];
    let [hinge_in, hinge_out, edge_out, edge_in] = ELEVON;
    for side in [1.0, -1.0] {
        // The top and the bottom: the strip of the leading edge, then the rest around the
        // elevon, in convex pieces
        let pieces = [
            (
                [NOSE, TIP_FRONT, behind(TIP_FRONT), behind(NOSE)],
                colors.front,
            ),
            (
                [behind(NOSE), behind(TIP_FRONT), hinge_out, hinge_in],
                colors.body,
            ),
            (
                [behind(TIP_FRONT), TIP_BACK, edge_out, hinge_out],
                colors.body,
            ),
            ([behind(NOSE), hinge_in, edge_in, ROOT_BACK], colors.body),
        ];
        for (corners, color) in pieces {
            add_plate(&mut mesh, corners, side, WING_HALF, color, colors.edge);
        }
        // Its edges around, out of it; the middle is inside the wing
        let outline = [
            NOSE, TIP_FRONT, TIP_BACK, edge_out, hinge_out, hinge_in, edge_in, ROOT_BACK,
        ];
        for (i, pair) in outline.windows(2).enumerate() {
            let color = if i == 0 { colors.front } else { colors.edge };
            add_edge(&mut mesh, pair[0], pair[1], side, WING_HALF, color);
        }
        // The winglet, upright on the tip, swept back, a little thick: its outline from the
        // front of its foot, as y ahead and z up, its sides, then its edges but the foot
        let fin: [[f32; 2]; 4] = [
            [-0.2, WING_HALF],
            [-0.42, WING_HALF],
            [-0.48, 0.2],
            [-0.36, 0.2],
        ];
        let (inner, outer) = (1.0 - 2.0 * WINGLET_HALF, 1.0);
        let at = |x: f32, [y, z]: [f32; 2]| [x * side, y, z];
        add_face(
            &mut mesh,
            fin.map(|p| at(outer, p)),
            [side, 0.0, 0.0],
            colors.rear,
        );
        add_face(
            &mut mesh,
            fin.map(|p| at(inner, p)),
            [-side, 0.0, 0.0],
            colors.rear,
        );
        let middle = fin
            .iter()
            .fold([0.0; 2], |m, p| [m[0] + p[0] / 4.0, m[1] + p[1] / 4.0]);
        for i in 1..4 {
            let (a, b) = (fin[i], fin[(i + 1) % 4]);
            let mut normal = [0.0, b[1] - a[1], a[0] - b[0]];
            let out = [0.0, a[0] - middle[0], a[1] - middle[1]];
            if math::dot(normal, out) < 0.0 {
                normal = math::scale(normal, -1.0);
            }
            let corners = [at(inner, a), at(inner, b), at(outer, b), at(outer, a)];
            add_face(&mut mesh, corners, math::normalize(normal), colors.edge);
        }
    }
    // The pod on the wing, with the camera ahead: just over its top, not through it, or the
    // painter of the attitude panel, which sorts triangles with no depth, would draw its sides
    // where the wing hides them
    let (foot, roof) = (WING_HALF + 0.002, 0.1);
    let middle = [0.0, 0.08, (foot + roof) / 2.0];
    add_box(
        &mut mesh,
        middle,
        [0.08, 0.3, (roof - foot) / 2.0],
        colors.body,
    );
    let [x, y, z] = PUSHER;
    // The motor out of the pod's back, over the wing as the pod
    add_tube(
        &mut mesh,
        [x, -0.2, z],
        [x, y + 0.03, z],
        0.035,
        colors.edge,
    );
    // The propeller, last as the quad's, so that what it covers is drawn first
    let [r, g, b, _] = colors.rear;
    let mut propeller = Mesh::default();
    add_ring(&mut propeller, [0.0; 3], PUSHER_RADIUS, 0.018, colors.rear);
    add_flat_disc(&mut propeller, [0.0; 3], PUSHER_RADIUS, [r, g, b, 40]);
    append_upright(&mut mesh, &propeller, PUSHER);
    mesh
}

/// The side of a wing's elevon
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    fn sign(self) -> f32 {
        match self {
            Side::Left => -1.0,
            Side::Right => 1.0,
        }
    }
}

/// A wing's elevon on its side, in the wing's frame, level: a thin plate in the color of the
/// edges, darker than the wing so that it shows apart
pub fn elevon_mesh(colors: AircraftColors, side: Side) -> Mesh<SolidVertex> {
    let mut mesh = Mesh::default();
    let sign = side.sign();
    add_plate(
        &mut mesh,
        ELEVON,
        sign,
        ELEVON_HALF,
        colors.edge,
        colors.edge,
    );
    for i in 0..4 {
        let (a, b) = (ELEVON[i], ELEVON[(i + 1) % 4]);
        add_edge(&mut mesh, a, b, sign, ELEVON_HALF, colors.edge);
    }
    mesh
}

/// Where an elevon goes on the wing, turned about its hinge from -1, all down, to 1, all up
pub fn elevon_placed(side: Side, turn: f32) -> Mat4 {
    let sign = side.sign();
    let at = |[x, y]: [f32; 2]| [x * sign, y, 0.0];
    let (from, to) = (at(ELEVON[0]), at(ELEVON[1]));
    let axis = math::normalize(math::sub(to, from));
    // About a hinge going out toward the tip, a turn that raises the back is clockwise on the
    // right, counterclockwise on the left
    let angle = -turn.clamp(-1.0, 1.0) * ELEVON_THROW * sign;
    Mat4::translation(from)
        .mul(&rotation(axis, angle))
        .mul(&Mat4::translation(math::scale(from, -1.0)))
}

/// Turned by `angle` radians about a unit `axis` through the origin, counterclockwise looking
/// from its end
fn rotation(axis: Vec3, angle: f32) -> Mat4 {
    let (s, c) = angle.sin_cos();
    let column = |j: usize| {
        let mut e = [0.0; 3];
        e[j] = 1.0;
        let turned = math::add(
            math::add(math::scale(e, c), math::scale(math::cross(axis, e), s)),
            math::scale(axis, (1.0 - c) * axis[j]),
        );
        [turned[0], turned[1], turned[2], 0.0]
    };
    Mat4([column(0), column(1), column(2), [0.0, 0.0, 0.0, 1.0]])
}

/// The top and the bottom of a flat piece of four corners of the right half, mirrored to the
/// left when `side` is negative, `half` thick either way
fn add_plate(
    mesh: &mut Mesh<SolidVertex>,
    corners: [[f32; 2]; 4],
    side: f32,
    half: f32,
    top: [u8; 4],
    bottom: [u8; 4],
) {
    let at = |[x, y]: [f32; 2], z: f32| [x * side, y, z];
    add_face(mesh, corners.map(|c| at(c, half)), [0.0, 0.0, 1.0], top);
    add_face(
        mesh,
        corners.map(|c| at(c, -half)),
        [0.0, 0.0, -1.0],
        bottom,
    );
}

/// The edge of a flat piece from `a` to `b`, going clockwise around it on the right half seen
/// from above, mirrored as [`add_plate`]: facing out of it
fn add_edge(
    mesh: &mut Mesh<SolidVertex>,
    a: [f32; 2],
    b: [f32; 2],
    side: f32,
    half: f32,
    color: [u8; 4],
) {
    let at = |[x, y]: [f32; 2], z: f32| [x * side, y, z];
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    // Clockwise, the piece is on the right: out is on the left
    let normal = math::normalize([-dy * side, dx, 0.0]);
    let corners = [at(a, -half), at(b, -half), at(b, half), at(a, half)];
    add_face(mesh, corners, normal, color);
}

/// A flat face of four corners going around it, `normal` out of it
fn add_face(mesh: &mut Mesh<SolidVertex>, corners: [Vec3; 4], normal: Vec3, color: [u8; 4]) {
    let first = mesh.vertices.len() as u32;
    for position in corners {
        mesh.vertices.push(SolidVertex {
            position,
            normal,
            color,
        });
    }
    mesh.indices
        .extend(ring_indices(1).iter().map(|i| i + first));
}

/// A part made lying flat (in x and y) stood up to face ahead (in x and z), its middle at
/// `center`
fn append_upright(mesh: &mut Mesh<SolidVertex>, part: &Mesh<SolidVertex>, center: Vec3) {
    let first = mesh.vertices.len() as u32;
    let up = |[x, y, z]: Vec3| [x, -z, y];
    for v in &part.vertices {
        mesh.vertices.push(SolidVertex {
            position: math::add(up(v.position), center),
            normal: up(v.normal),
            color: v.color,
        });
    }
    mesh.indices.extend(part.indices.iter().map(|i| i + first));
}

/// The camera as a pinhole, as the attitude panel draws it: a pyramid from the lens at the
/// origin to a picture in 16:9 `depth` ahead (+y), its top up (+z) marked by a triangle. Flat
/// colors, unlit.
pub fn camera_mesh(color: [u8; 4], depth: f32) -> Mesh<SolidVertex> {
    let mut mesh = Mesh::default();
    let (w, h) = (depth * 0.5, depth * 0.5 * 9.0 / 16.0);
    let corner = |r: f32, u: f32| [r, depth, u];
    let picture = [corner(-w, h), corner(w, h), corner(w, -h), corner(-w, -h)];
    let [r, g, b, _] = color;
    // The picture, translucent
    let first = mesh.vertices.len() as u32;
    for position in picture {
        mesh.vertices.push(SolidVertex {
            position,
            normal: [0.0; 3],
            color: [r, g, b, 46],
        });
    }
    mesh.indices
        .extend(ring_indices(1).iter().map(|i| i + first));
    // Its top, as Rerun marks it
    let first = mesh.vertices.len() as u32;
    for position in [
        corner(-w * 0.3, h),
        corner(w * 0.3, h),
        corner(0.0, h * 1.5),
    ] {
        mesh.vertices.push(SolidVertex {
            position,
            normal: [0.0; 3],
            color: [r, g, b, 128],
        });
    }
    mesh.indices.extend([first, first + 1, first + 2]);
    // The edges: from the lens to each corner, and around the picture
    let thin = depth * 0.012;
    for (i, &p) in picture.iter().enumerate() {
        add_flat_beam(&mut mesh, [0.0; 3], p, thin, color);
        add_flat_beam(&mut mesh, p, picture[(i + 1) % 4], thin, color);
    }
    mesh
}

/// The home point: a pole with a ball on top, about a meter high
pub fn home_mesh(color: [u8; 4]) -> Mesh<SolidVertex> {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 0.4], [0.03, 0.03, 0.4], color);
    add_ball(&mut mesh, [0.0, 0.0, 0.92], 0.13, color);
    add_disc(&mut mesh, [0.0, 0.0, 0.005], 0.18, 0.005, color);
    mesh
}

/// Where the arcs of the obstacles are from the aircraft's middle, in units of its model, and
/// how far each spans either side of its direction, in radians
pub const ARC_RADIUS: f32 = 1.8;
pub const ARC_SPAN: f32 = 0.7;

/// An arc in front of the aircraft, in its plane, for an obstacle on that side: white, its
/// opacity a narrow band with a soft glow either side, fading out toward its ends; tinted
/// and turned to its side where it is drawn
pub fn arc_mesh() -> Mesh<SolidVertex> {
    // Across it, from the inside out: how far from the middle, and how opaque
    let profile = [
        (-0.3, 0.0),
        (-0.09, 0.22),
        (-0.07, 1.0),
        (0.07, 1.0),
        (0.09, 0.22),
        (0.3, 0.0),
    ];
    let steps = 48;
    let mut mesh = Mesh::default();
    for i in 0..=steps {
        let s = i as f32 / steps as f32 * 2.0 - 1.0;
        let angle = s * ARC_SPAN;
        let fade = (1.0 - s.powi(4)).max(0.0);
        for (offset, opacity) in profile {
            let r = ARC_RADIUS + offset;
            mesh.vertices.push(SolidVertex {
                position: [angle.sin() * r, angle.cos() * r, 0.0],
                normal: [0.0; 3],
                color: [255, 255, 255, (opacity * fade * 255.0).round() as u8],
            });
        }
        if i > 0 {
            let n = profile.len() as u32;
            let (a, b) = ((i as u32 - 1) * n, i as u32 * n);
            for j in 0..n - 1 {
                mesh.indices
                    .extend([a + j, a + j + 1, b + j, a + j + 1, b + j + 1, b + j]);
            }
        }
    }
    mesh
}

/// A beam of square section from `a` to `b`, in its flat color
fn add_flat_beam(mesh: &mut Mesh<SolidVertex>, a: Vec3, b: Vec3, radius: f32, color: [u8; 4]) {
    beam(mesh, a, b, radius, color, false);
}

fn beam(mesh: &mut Mesh<SolidVertex>, a: Vec3, b: Vec3, radius: f32, color: [u8; 4], lit: bool) {
    let along = math::normalize(math::sub(b, a));
    // Any direction across it
    let other = if along[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let u = math::scale(math::normalize(math::cross(along, other)), radius);
    let v = math::scale(math::normalize(math::cross(along, u)), radius);
    let sides = [
        (u, v),
        (v, math::scale(u, -1.0)),
        (math::scale(u, -1.0), math::scale(v, -1.0)),
        (math::scale(v, -1.0), u),
    ];
    for (p, q) in sides {
        let normal = if lit {
            math::normalize(math::add(p, q))
        } else {
            [0.0; 3]
        };
        let first = mesh.vertices.len() as u32;
        for position in [
            math::add(a, p),
            math::add(b, p),
            math::add(b, q),
            math::add(a, q),
        ] {
            mesh.vertices.push(SolidVertex {
                position,
                normal,
                color,
            });
        }
        mesh.indices
            .extend(ring_indices(1).iter().map(|i| i + first));
    }
}

/// A flat disc facing up, unlit
fn add_flat_disc(mesh: &mut Mesh<SolidVertex>, center: Vec3, radius: f32, color: [u8; 4]) {
    let sides = 32;
    let middle = mesh.vertices.len() as u32;
    mesh.vertices.push(SolidVertex {
        position: center,
        normal: [0.0; 3],
        color,
    });
    for i in 0..sides {
        let a = i as f32 / sides as f32 * std::f32::consts::TAU;
        mesh.vertices.push(SolidVertex {
            position: [
                center[0] + radius * a.cos(),
                center[1] + radius * a.sin(),
                center[2],
            ],
            normal: [0.0; 3],
            color,
        });
    }
    for i in 0..sides as u32 {
        mesh.indices
            .extend([middle, middle + 1 + i, middle + 1 + (i + 1) % sides as u32]);
    }
}

/// A round tube from `a` to `b`, lit, its sides smooth
fn add_tube(mesh: &mut Mesh<SolidVertex>, a: Vec3, b: Vec3, radius: f32, color: [u8; 4]) {
    let sides = 10;
    let along = math::normalize(math::sub(b, a));
    let other = if along[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let u = math::normalize(math::cross(along, other));
    let v = math::cross(along, u);
    let first = mesh.vertices.len() as u32;
    for i in 0..sides {
        let angle = i as f32 / sides as f32 * std::f32::consts::TAU;
        let normal = math::add(math::scale(u, angle.cos()), math::scale(v, angle.sin()));
        for end in [a, b] {
            mesh.vertices.push(SolidVertex {
                position: math::add(end, math::scale(normal, radius)),
                normal,
                color,
            });
        }
    }
    for i in 0..sides as u32 {
        let (p, q) = (first + 2 * i, first + 2 * ((i + 1) % sides as u32));
        mesh.indices.extend([p, p + 1, q, q, p + 1, q + 1]);
    }
}

/// A ring lying flat, of round section `thickness` thick: the edge of a propeller, lit
fn add_ring(
    mesh: &mut Mesh<SolidVertex>,
    center: Vec3,
    radius: f32,
    thickness: f32,
    color: [u8; 4],
) {
    let (around, section) = (32, 8);
    let first = mesh.vertices.len() as u32;
    for i in 0..around {
        let a = i as f32 / around as f32 * std::f32::consts::TAU;
        let out = [a.cos(), a.sin(), 0.0];
        for j in 0..section {
            let b = j as f32 / section as f32 * std::f32::consts::TAU;
            let normal = math::add(math::scale(out, b.cos()), [0.0, 0.0, b.sin()]);
            mesh.vertices.push(SolidVertex {
                position: math::add(
                    math::add(center, math::scale(out, radius)),
                    math::scale(normal, thickness),
                ),
                normal,
                color,
            });
        }
    }
    for i in 0..around as u32 {
        for j in 0..section as u32 {
            let next_i = (i + 1) % around as u32;
            let next_j = (j + 1) % section as u32;
            let at = |i: u32, j: u32| first + i * section as u32 + j;
            mesh.indices.extend([
                at(i, j),
                at(next_i, j),
                at(i, next_j),
                at(i, next_j),
                at(next_i, j),
                at(next_i, next_j),
            ]);
        }
    }
}

/// A flat cylinder about a vertical axis
fn add_disc(mesh: &mut Mesh<SolidVertex>, center: Vec3, radius: f32, half: f32, color: [u8; 4]) {
    let sides = 16;
    let point = |i: usize, z: f32| {
        let a = i as f32 / sides as f32 * std::f32::consts::TAU;
        [
            center[0] + radius * a.cos(),
            center[1] + radius * a.sin(),
            center[2] + z,
        ]
    };
    for (z, normal) in [(half, [0.0, 0.0, 1.0]), (-half, [0.0, 0.0, -1.0])] {
        let middle = mesh.vertices.len() as u32;
        mesh.vertices.push(SolidVertex {
            position: [center[0], center[1], center[2] + z],
            normal,
            color,
        });
        for i in 0..sides {
            mesh.vertices.push(SolidVertex {
                position: point(i, z),
                normal,
                color,
            });
        }
        for i in 0..sides as u32 {
            let (a, b) = (middle + 1 + i, middle + 1 + (i + 1) % sides as u32);
            if z > 0.0 {
                mesh.indices.extend([middle, a, b]);
            } else {
                mesh.indices.extend([middle, b, a]);
            }
        }
    }
    for i in 0..sides {
        let first = mesh.vertices.len() as u32;
        let a = i as f32 / sides as f32 * std::f32::consts::TAU;
        let normal = [a.cos(), a.sin(), 0.0];
        for p in [
            point(i, -half),
            point(i + 1, -half),
            point(i + 1, half),
            point(i, half),
        ] {
            mesh.vertices.push(SolidVertex {
                position: p,
                normal,
                color,
            });
        }
        mesh.indices
            .extend(ring_indices(1).iter().map(|i| i + first));
    }
}

/// A ball, as an octahedron split twice
fn add_ball(mesh: &mut Mesh<SolidVertex>, center: Vec3, radius: f32, color: [u8; 4]) {
    let axes: [Vec3; 6] = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    let mut triangles: Vec<[Vec3; 3]> = Vec::new();
    for i in 0..4 {
        let (a, b) = (axes[i], axes[(i + 1) % 4]);
        triangles.push([a, b, axes[4]]);
        triangles.push([b, a, axes[5]]);
    }
    for _ in 0..2 {
        triangles = triangles
            .into_iter()
            .flat_map(|[a, b, c]| {
                let mid = |p: Vec3, q: Vec3| math::normalize(math::scale(math::add(p, q), 0.5));
                let (ab, bc, ca) = (mid(a, b), mid(b, c), mid(c, a));
                [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            })
            .collect();
    }
    for triangle in triangles {
        let first = mesh.vertices.len() as u32;
        for p in triangle {
            mesh.vertices.push(SolidVertex {
                position: math::add(center, math::scale(p, radius)),
                normal: p,
                color,
            });
        }
        mesh.indices.extend([first, first + 1, first + 2]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(placed: Mat4, [x, y]: [f32; 2], sign: f32) -> Vec3 {
        let [x, y, z, _] = placed.transform([x * sign, y, 0.0]);
        [x, y, z]
    }

    #[test]
    fn the_propellers_of_neighbouring_arms_never_meet() {
        for airframe in [
            Airframe::Quad,
            Airframe::Hexa,
            Airframe::Octo,
            Airframe::OctoQuad,
        ] {
            let layout = layout(airframe).unwrap();
            let places: Vec<_> = layout
                .arms
                .iter()
                .map(|&b| rotor_place(airframe, f64::from(b), false).unwrap())
                .collect();
            for (i, (a, radius)) in places.iter().enumerate() {
                for (b, _) in &places[i + 1..] {
                    let apart = math::length(math::sub(*a, *b));
                    assert!(apart > 2.0 * radius + 0.05, "{airframe:?}: {apart}");
                }
            }
        }
    }

    #[test]
    fn a_rotor_is_at_the_end_of_its_arm() {
        let (front_right, _) = rotor_place(Airframe::Quad, 45.0, false).unwrap();
        assert!(math::length(math::sub(front_right, [0.62, 0.62, PROPELLER_HEIGHT])) < 0.01);
        let (lower, _) = rotor_place(Airframe::OctoQuad, -135.0, true).unwrap();
        assert!(lower[0] < 0.0 && lower[1] < 0.0 && lower[2] == LOWER_PROPELLER_HEIGHT);
        assert!(rotor_place(Airframe::Hexa, 45.0, false).is_none());
        assert!(rotor_place(Airframe::Wing, 0.0, false).is_none());
    }

    #[test]
    fn an_elevon_up_raises_its_trailing_edge_and_keeps_its_hinge() {
        for (side, sign) in [(Side::Left, -1.0), (Side::Right, 1.0)] {
            let up = elevon_placed(side, 1.0);
            let hinge = moved(up, ELEVON[1], sign);
            assert!(
                math::length(math::sub(hinge, [ELEVON[1][0] * sign, ELEVON[1][1], 0.0])) < 1e-5
            );
            assert!(moved(up, ELEVON[2], sign)[2] > 0.05);
            assert!(moved(elevon_placed(side, -1.0), ELEVON[2], sign)[2] < -0.05);
        }
    }

    #[test]
    fn the_edges_of_the_wing_face_out() {
        let mesh = wing_mesh(AircraftColors {
            front: [255, 0, 0, 255],
            rear: [128; 4],
            body: [40; 4],
            edge: [200; 4],
        });
        // The edges, upright, out of the wing's middle, but the winglets and the elevon's cut
        let outer: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|v| v.color != [128; 4] && v.normal[2] == 0.0)
            .filter(|v| v.position[2].abs() == WING_HALF)
            .filter(|v| v.position[0].abs() > 0.97 || v.position[1] > 0.0)
            .collect();
        assert!(!outer.is_empty());
        assert!(outer
            .iter()
            .all(|v| math::dot(v.normal, [v.position[0], v.position[1], 0.0]) > 0.0));
    }

    #[test]
    fn the_sides_of_the_body_face_out() {
        let edge = [200, 201, 202, 255];
        let mesh = aircraft_mesh(
            Airframe::Quad,
            AircraftColors {
                front: [255, 0, 0, 255],
                rear: [128; 4],
                body: [40; 4],
                edge,
            },
        );
        // The top corners of the sides: the gimbal under the nose doesn't reach so high
        let sides: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|v| v.color == edge && v.normal[2] == 0.0 && v.position[2] == 0.1)
            .collect();
        assert_eq!(sides.len(), 8);
        assert!(sides.iter().all(|v| math::dot(v.normal, v.position) > 0.0));
    }

    #[test]
    fn the_models_are_closed_meshes() {
        let colors = AircraftColors {
            front: [255, 0, 0, 255],
            rear: [128; 4],
            body: [40; 4],
            edge: [200; 4],
        };
        for mesh in [
            aircraft_mesh(Airframe::Quad, colors),
            aircraft_mesh(Airframe::Wing, colors),
            aircraft_mesh(Airframe::Hexa, colors),
            aircraft_mesh(Airframe::Octo, colors),
            aircraft_mesh(Airframe::OctoQuad, colors),
            elevon_mesh(colors, Side::Left),
            elevon_mesh(colors, Side::Right),
            camera_mesh([0, 0, 255, 255], 1.0),
            home_mesh([255; 4]),
            arc_mesh(),
        ] {
            assert_eq!(mesh.indices.len() % 3, 0);
            assert!(mesh
                .indices
                .iter()
                .all(|&i| (i as usize) < mesh.vertices.len()));
        }
    }
}
