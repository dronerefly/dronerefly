//! The photos taken over the scene: pinholes the scene draws near, marks on the track drawn
//! here from far; which of them the track shows, and the one a click picks.

use std::ops::Range;

use dronerefly_scene::globe::Globe;
use dronerefly_scene::{OrbitCamera, Photos, Shot, Track, TrackShown};
use egui::{Color32, Pos2, Rect, Stroke};

use super::look;

use crate::theme;

/// The points on the screen between photos from which they are pinholes: nearer each other,
/// marks on the track, where pinholes would pile up
const PINHOLES_APART: f32 = 40.0;
/// Meters between two photos under which they are taken from the same place, as a burst: their
/// pinholes are one
const SAME_PLACE: f32 = 1.0;
/// How far from a photo a click still picks it, in points
const PICK_DISTANCE: f32 = 8.0;
/// The marks' radius, in points, and the last photo's
const MARK: f32 = 3.0;
const LAST_MARK: f32 = 4.5;

/// The photos the track shows, as it is drawn: their indices
pub(super) fn shown(shots: &[Shot], shown: TrackShown) -> Range<usize> {
    let until = |t: f64| shots.partition_point(|shot| shot.t <= t);
    match shown {
        TrackShown::All => 0..shots.len(),
        TrackShown::Until(t) => 0..until(t),
        TrackShown::Trail { now, seconds } => {
            shots.partition_point(|shot| shot.t < now - seconds)..until(now)
        }
        TrackShown::Hidden => 0..0,
    }
}

/// Whether the photos shown are pinholes at a scale, in meters per point: when they are far
/// enough apart on the screen, by the median of the ways between one and the next
pub(super) fn pinholes(shots: &[Shot], range: &Range<usize>, meters_per_point: f32) -> bool {
    let shown = shots.get(range.clone()).unwrap_or_default();
    let mut ways: Vec<f32> = shown
        .windows(2)
        .map(|pair| {
            dronerefly_scene::math::length(dronerefly_scene::math::sub(
                pair[1].position,
                pair[0].position,
            ))
        })
        .filter(|&way| way >= SAME_PLACE)
        .collect();
    if ways.is_empty() {
        return true;
    }
    let middle = ways.len() / 2;
    let (_, median, _) = ways.select_nth_unstable_by(middle, f32::total_cmp);
    *median / meters_per_point.max(1e-6) >= PINHOLES_APART
}

/// The last photo taken at a time, among those shown
pub(super) fn last(shots: &[Shot], range: &Range<usize>, t: f64) -> Option<usize> {
    let taken = shots.partition_point(|shot| shot.t <= t);
    taken.checked_sub(1).filter(|index| range.contains(index))
}

/// Where each photo shown is on the screen, with its index
fn on_screen<'a>(
    camera: &'a OrbitCamera,
    globe: &'a Globe,
    track: &'a Track,
    photos: &'a Photos,
    rect: Rect,
) -> impl Iterator<Item = (usize, Pos2)> + 'a {
    let size = [rect.width(), rect.height()];
    let placed = globe.local.place(&track.origin);
    photos.shown.clone().filter_map(move |index| {
        let shot = photos.shots.get(index)?;
        let [x, y] = globe.project(camera, placed.apply(shot.position), size)?;
        Some((index, rect.min + egui::vec2(x, y)))
    })
}

/// The photos as marks on the track, from far: the last one taken larger, ringed
pub(super) fn marks(
    painter: &egui::Painter,
    camera: &OrbitCamera,
    globe: &Globe,
    track: &Track,
    photos: &Photos,
    rect: Rect,
) {
    // In the pinholes' color, faint but for the last one, ringed dark to stand out on the track
    let [r, g, b, _] = look::PHOTO;
    let color = Color32::from_rgb(r, g, b);
    let ring = Stroke::new(1.0, theme::DARK.sunken);
    let mut last = None;
    for (index, at) in on_screen(camera, globe, track, photos, rect) {
        if photos.last == Some(index) {
            last = Some(at);
        } else {
            painter.circle(at, MARK, color.gamma_multiply(0.7), ring);
        }
    }
    if let Some(at) = last {
        painter.circle(at, LAST_MARK, color, Stroke::new(1.5, theme::DARK.sunken));
    }
}

/// The photo nearest a point of the screen, within reach of a click: its time
pub(super) fn pick(
    camera: &OrbitCamera,
    globe: &Globe,
    track: &Track,
    photos: &Photos,
    rect: Rect,
    pointer: Pos2,
) -> Option<f64> {
    on_screen(camera, globe, track, photos, rect)
        .map(|(index, at)| (index, at.distance(pointer)))
        .filter(|&(_, d)| d <= PICK_DISTANCE)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .and_then(|(index, _)| Some(photos.shots.get(index)?.t))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shots(times: &[f64]) -> Vec<Shot> {
        times
            .iter()
            .map(|&t| Shot {
                t,
                position: [0.0; 3],
                pitch: 0.0,
                heading: 0.0,
                attitude: [0.0; 3],
            })
            .collect()
    }

    #[test]
    fn the_photos_shown_follow_the_track() {
        let shots = shots(&[10.0, 20.0, 30.0, 40.0]);
        assert_eq!(shown(&shots, TrackShown::All), 0..4);
        assert_eq!(shown(&shots, TrackShown::Until(20.0)), 0..2);
        assert_eq!(shown(&shots, TrackShown::Until(5.0)), 0..0);
        let trail = TrackShown::Trail {
            now: 35.0,
            seconds: 10.0,
        };
        assert_eq!(shown(&shots, trail), 2..3);
        assert_eq!(shown(&shots, TrackShown::Hidden), 0..0);
    }

    #[test]
    fn the_photos_are_pinholes_when_far_enough_apart_on_the_screen() {
        let mut shots = shots(&[10.0, 20.0, 30.0, 40.0]);
        for (i, shot) in shots.iter_mut().enumerate() {
            shot.position = [i as f32 * 20.0, 0.0, 0.0];
        }
        assert!(pinholes(&shots, &(0..4), 0.5));
        assert!(!pinholes(&shots, &(0..4), 2.0));
        // Taken from one place, as a burst: one pinhole
        let burst = super::tests::shots(&[1.0, 2.0, 3.0]);
        assert!(pinholes(&burst, &(0..3), 100.0));
    }

    #[test]
    fn the_last_photo_is_the_last_taken_among_those_shown() {
        let shots = shots(&[10.0, 20.0, 30.0]);
        assert_eq!(last(&shots, &(0..3), 25.0), Some(1));
        assert_eq!(last(&shots, &(0..3), 5.0), None);
        assert_eq!(last(&shots, &(2..3), 25.0), None);
    }
}
