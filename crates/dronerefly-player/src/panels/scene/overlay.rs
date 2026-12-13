//! What is drawn over the scene's image, by egui: a note while there is no scene; the
//! distances of the nearby obstacles by their arcs; and which point of the track a click picks.
//! The names of the map are in `labels`.

use dronerefly_model::Quantity;
use dronerefly_scene::camera::FOV_Y;
use dronerefly_scene::globe::Globe;
use dronerefly_scene::math::{self, Mat4};
use dronerefly_scene::models::ARC_RADIUS;
use dronerefly_scene::{OrbitCamera, Pose, Track, TrackShown};
use egui::{vec2, CornerRadius, Pos2, Rect, Stroke};

use crate::theme;
use crate::ui::hint::{self, Hint, Outline, Side};
use crate::ui::widgets;
use crate::units::Units;

/// Points on the screen for a unit of the aircraft's model, as the scene draws it
const MODEL_POINTS: f32 = 24.0;
/// How far the camera's pinhole reaches from the aircraft, in units of its model
const PINHOLE_DEPTH: f32 = 1.4;

/// How far from the track a click still picks it, in points
const PICK_DISTANCE: f32 = 10.0;

/// The time of the track's point nearest the pointer, the track standing `risen` over the
/// land under it as the scene draws it
pub(super) fn pick(
    camera: &OrbitCamera,
    globe: &Globe,
    track: &Track,
    rect: Rect,
    pointer: Pos2,
    shown: TrackShown,
    risen: f32,
) -> Option<f64> {
    let size = [rect.width(), rect.height()];
    let placed = globe.local.place(&track.origin);
    let shows = |t: f64| match shown {
        TrackShown::All => true,
        TrackShown::Until(until) => t <= until,
        TrackShown::Trail { now, seconds } => t <= now && t >= now - seconds,
        TrackShown::Hidden => false,
    };
    track
        .points
        .iter()
        .filter(|p| shows(p.t))
        .filter_map(|p| {
            let [east, north, height] = p.position;
            let at = [east, north, super::sink(height, p.ground, risen)];
            let [x, y] = globe.project(camera, placed.apply(at), size)?;
            Some((p.t, (rect.min + egui::vec2(x, y)).distance(pointer)))
        })
        .filter(|&(_, d)| d <= PICK_DISTANCE)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(t, _)| t)
}

/// The distances of the nearby obstacles, each just out of the middle of its arc, which the
/// scene draws as part of the aircraft: in front, on the right, behind and on the left
pub(super) fn obstacles(
    ui: &egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    camera: &OrbitCamera,
    pose: &Pose,
    sides: &[Option<(f64, egui::Color32)>; 4],
    units: Units,
) {
    let size = [rect.width(), rect.height()];
    let screen = |point: [f32; 3]| {
        camera
            .project(point, size)
            .map(|[x, y]| rect.min + vec2(x, y))
    };
    let Some(center) = screen(pose.position) else {
        return;
    };
    // Meters for a unit of the aircraft's model, which keeps its size on the screen whatever
    // its distance, as the scene draws it
    let distance = math::length(camera.from_eye(pose.position)).max(0.1);
    let unit = 2.0 * distance * (FOV_Y / 2.0).tan() / rect.height().max(1.0) * MODEL_POINTS;
    // Turned as the scene turns the model: its roll, its pitch, then its heading
    let turn = Mat4::rotation_z(-pose.yaw)
        .mul(&Mat4::rotation_x(pose.pitch))
        .mul(&Mat4::rotation_y(pose.roll));
    for (side, (distance, color)) in sides
        .iter()
        .enumerate()
        .filter_map(|(side, s)| Some((side, (*s)?)))
    {
        let angle = side as f32 * std::f32::consts::FRAC_PI_2;
        let r = ARC_RADIUS * unit;
        let [x, y, z, _] = turn.transform([angle.sin() * r, angle.cos() * r, 0.0]);
        let Some(mid) = screen(math::add(pose.position, [x, y, z])) else {
            continue;
        };
        let out = (mid - center).normalized();
        let text = format!(
            "{}{}",
            widgets::number(units.convert(Quantity::Length, distance), 1),
            units.unit(Quantity::Length)
        );
        let galley = painter.layout_no_wrap(text, theme::mono(10.0), theme::ink());
        let size = galley.size() + vec2(10.0, 4.0);
        let reach = (out.x * size.x).abs().max((out.y * size.y).abs()) / 2.0;
        let pill = Rect::from_center_size(mid + out * (reach + 9.0), size);
        painter.rect(
            pill,
            CornerRadius::same((pill.height() / 2.0) as u8),
            theme::overlay(),
            Stroke::new(1.0, color),
            egui::StrokeKind::Inside,
        );
        painter.galley(pill.min + vec2(5.0, 2.0), galley, theme::ink());
        let titles = [
            "Obstacle in front",
            "Obstacle on the right",
            "Obstacle behind",
            "Obstacle on the left",
        ];
        if let Some((response, _)) = hint::hovered(ui, pill, titles[side]) {
            let hint = Hint {
                title: titles[side],
                values: vec![(
                    "Distance",
                    format!(
                        "{} {}",
                        widgets::number(units.convert(Quantity::Length, distance), 1),
                        units.unit(Quantity::Length)
                    ),
                )],
                detail: None,
            };
            hint::show(ui, &response, Outline::Rect(pill), Side::Below, 6.0, hint);
        }
    }
}

/// How far the badge of a recording keeps from the camera's pinhole, in points
const BADGE_GAP: f32 = 6.0;

/// The video the camera records: a badge past its pinhole, red as it is, with a recorder's dot,
/// shown when `lit`, and the time it has been recording, as the air traffic's badges
pub(super) fn recording(
    painter: &egui::Painter,
    rect: Rect,
    camera: &OrbitCamera,
    pose: &Pose,
    recording: &dronerefly_model::Recording,
    playhead: f64,
    lit: bool,
) {
    let size = [rect.width(), rect.height()];
    let screen = |point: [f32; 3]| {
        camera
            .project(point, size)
            .map(|[x, y]| rect.min + vec2(x, y))
    };
    let Some(center) = screen(pose.position) else {
        return;
    };
    // The far end of the pinhole, as the scene draws it: along the gimbal, else the nose
    let distance = math::length(camera.from_eye(pose.position)).max(0.1);
    let unit = 2.0 * distance * (FOV_Y / 2.0).tan() / rect.height().max(1.0) * MODEL_POINTS;
    let (pitch, heading) = pose.gimbal.unwrap_or((pose.pitch, pose.yaw));
    let reach = PINHOLE_DEPTH * unit;
    let [x, y, z] = pose.position;
    let tip = screen([
        x + heading.sin() * pitch.cos() * reach,
        y + heading.cos() * pitch.cos() * reach,
        z + pitch.sin() * reach,
    ])
    .unwrap_or(center);
    let away = (tip - center).normalized();
    let away = if away.is_finite() && away.length() > 0.5 {
        away
    } else {
        vec2(1.0, 0.0)
    };
    // Since its start, when the log saw it
    // REC in red as the dot, the time in the text's color
    let mut text = egui::text::LayoutJob::default();
    let part = |color| egui::TextFormat::simple(theme::mono(10.0), color);
    text.append("REC", 0.0, part(theme::error()));
    if recording.started {
        let elapsed = crate::timeline::clock(playhead - recording.span.start);
        text.append(&format!(" {elapsed}"), 0.0, part(theme::ink()));
    }
    let galley = painter.layout_job(text);
    // The dot, then the text
    let dot = 2.5;
    let pill_size = galley.size() + vec2(10.0 + 2.0 * dot + 4.0, 4.0);
    let reach = BADGE_GAP + 0.5 * (away.x.abs() * pill_size.x + away.y.abs() * pill_size.y);
    let pill = Rect::from_center_size(tip + away * reach, pill_size);
    painter.rect(
        pill,
        CornerRadius::same((pill.height() / 2.0) as u8),
        theme::overlay(),
        Stroke::new(1.0, theme::error()),
        egui::StrokeKind::Inside,
    );
    if lit {
        painter.circle_filled(
            egui::pos2(pill.min.x + 5.0 + dot, pill.center().y),
            dot,
            theme::error(),
        );
    }
    painter.galley(
        pill.min + vec2(5.0 + 2.0 * dot + 4.0, 2.0),
        galley,
        theme::ink(),
    );
}
