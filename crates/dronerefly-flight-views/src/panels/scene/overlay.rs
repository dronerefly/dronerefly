//! What is drawn over the scene's image, by egui: the distances of the nearby obstacles by
//! their arcs, the badges of a recording and of the series of photos; and which point of the track a click picks. Each is
//! placed by the projector of the frame the map's view drew. The names of the map are in
//! `labels`.

use dronerefly_flight_map::models::ARC_RADIUS;
use dronerefly_flight_map::{Photos, Pose};
use dronerefly_map::math::{self, Mat4};
use dronerefly_map::{LineLayer, Projector};
use dronerefly_model::Quantity;
use egui::{vec2, CornerRadius, Rect, Stroke};

use super::look::MODEL_POINTS;
use crate::theme;
use crate::ui::hint::{self, Hint, Outline, Side};
use crate::ui::widgets;
use crate::units::Units;

/// How far the camera's pinhole reaches from the aircraft, in units of its model
const PINHOLE_DEPTH: f32 = 1.4;

/// How far from the track a click still picks it, in points
const PICK_DISTANCE: f32 = 10.0;

/// The time of the track's point nearest a point of the view, as the scene draws the track
pub(super) fn pick(projector: &Projector, track: &LineLayer, at: [f32; 2]) -> Option<f64> {
    let point = track.under(projector, at, PICK_DISTANCE)?;
    Some(track.line.points.get(point)?.t)
}

/// The distances of the nearby obstacles, each just out of the middle of its arc, which the
/// scene draws as part of the aircraft: in front, on the right, behind and on the left
pub(super) fn obstacles(
    ui: &egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    projector: &Projector,
    pose: &Pose,
    sides: &[Option<(f64, egui::Color32)>; 4],
    units: Units,
) {
    let screen = |point: [f32; 3]| projector.point(point).map(|[x, y]| rect.min + vec2(x, y));
    let Some(center) = screen(pose.position) else {
        return;
    };
    // Meters for a unit of the aircraft's model, which keeps its size on the screen whatever
    // its distance, as the scene draws it
    let unit = projector.meters_per_point(pose.position) * MODEL_POINTS;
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

/// How far the badge of a series keeps from its photo's place, in points
const SERIES_GAP: f32 = 8.0;

/// How many photos the series have, bursts and exposure brackets: a badge by each of them, on
/// the other side of the way their pinholes look. A badge that would cover another one is left
/// out, the last photo's shown first. `placed` brings the photos into the view's frame.
pub(super) fn series(
    painter: &egui::Painter,
    rect: Rect,
    projector: &Projector,
    photos: &Photos,
    placed: impl Fn([f32; 3]) -> [f32; 3],
) {
    let screen = |point: [f32; 3]| projector.point(point).map(|[x, y]| rect.min + vec2(x, y));
    let mut pills: Vec<Rect> = Vec::new();
    let others = photos.shown.clone().filter(|&i| photos.last != Some(i));
    for index in photos.last.into_iter().chain(others) {
        let Some(shot) = photos.shots.get(index).filter(|shot| shot.photos > 1) else {
            continue;
        };
        let position = placed(shot.position);
        let Some(center) = screen(position).filter(|at| rect.contains(*at)) else {
            continue;
        };
        let unit = projector.meters_per_point(position) * MODEL_POINTS;
        let [x, y, z] = position;
        let tip = screen([
            x + shot.heading.sin() * shot.pitch.cos() * unit,
            y + shot.heading.cos() * shot.pitch.cos() * unit,
            z + shot.pitch.sin() * unit,
        ]);
        // Above when the camera looks along the view
        let away = tip
            .map(|tip| center - tip)
            .filter(|away| away.length() > 2.0)
            .map_or(vec2(0.0, -1.0), |away| away.normalized());
        let text = format!("×{}", shot.photos);
        let galley = painter.layout_no_wrap(text, theme::mono(10.0), theme::ink());
        let size = galley.size() + vec2(10.0, 4.0);
        let reach = SERIES_GAP + 0.5 * (away.x.abs() * size.x + away.y.abs() * size.y);
        let pill = Rect::from_center_size(center + away * reach, size);
        if pills.iter().any(|other| other.intersects(pill)) {
            continue;
        }
        pills.push(pill);
        painter.rect(
            pill,
            CornerRadius::same((pill.height() / 2.0) as u8),
            theme::overlay(),
            Stroke::new(1.0, theme::accent()),
            egui::StrokeKind::Inside,
        );
        painter.galley(pill.min + vec2(5.0, 2.0), galley, theme::ink());
    }
}

/// The video the camera records: a badge past its pinhole, red as it is, with a recorder's dot,
/// shown when `lit`, and the time it has been recording, as the air traffic's badges
pub(super) fn recording(
    painter: &egui::Painter,
    rect: Rect,
    projector: &Projector,
    pose: &Pose,
    recording: &dronerefly_model::Recording,
    playhead: f64,
    lit: bool,
) {
    let screen = |point: [f32; 3]| projector.point(point).map(|[x, y]| rect.min + vec2(x, y));
    let Some(center) = screen(pose.position) else {
        return;
    };
    // The far end of the pinhole, as the scene draws it: along the gimbal, else the nose
    let unit = projector.meters_per_point(pose.position) * MODEL_POINTS;
    let (pitch, heading) = pose
        .gimbal
        .map_or((pose.pitch, pose.yaw), |(pitch, heading, _)| {
            (pitch, heading)
        });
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
        let elapsed = dronerefly_flight_display::format::clock(playhead - recording.span.start);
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
