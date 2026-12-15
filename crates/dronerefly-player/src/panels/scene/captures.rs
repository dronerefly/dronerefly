//! What the camera took, over the scene: the photos, pinholes near and marks on the track
//! from far, which the scene draws. Which of them the track shows, which of the two they are,
//! and the one a click picks.

use std::ops::Range;

use dronerefly_flight_map::{Photos, Shot};
use dronerefly_map::{LineShown, ModelLayer, Projector, SymbolLayer};

/// The points on the screen between photos from which they are pinholes: nearer each other,
/// marks on the track, where pinholes would pile up
const PINHOLES_APART: f32 = 40.0;
/// Meters between two photos under which they are taken from the same place, as a burst: their
/// pinholes are one
const SAME_PLACE: f32 = 1.0;
/// How far from a photo's pinhole a click still picks it, in points
const PICK_DISTANCE: f32 = 8.0;
/// How far from the edge of a photo's mark a click still picks it, in points: as far from
/// its middle as from a pinhole
const MARK_REACH: f32 = 4.5;

/// The photos the track shows, as it is drawn: their indices
pub(super) fn shown(shots: &[Shot], shown: LineShown) -> Range<usize> {
    let until = |t: f64| shots.partition_point(|shot| shot.t <= t);
    match shown {
        LineShown::All => 0..shots.len(),
        LineShown::Until(t) => 0..until(t),
        LineShown::Trail { until: now, span } => {
            shots.partition_point(|shot| shot.t < now - span)..until(now)
        }
        LineShown::Hidden => 0..0,
    }
}

/// Whether the photos shown are pinholes at a scale, in meters per point: when they are far
/// enough apart on the screen, by the median of the ways between one and the next
pub(super) fn pinholes(shots: &[Shot], range: &Range<usize>, meters_per_point: f32) -> bool {
    let shown = shots.get(range.clone()).unwrap_or_default();
    let mut ways: Vec<f32> = shown
        .windows(2)
        .map(|pair| {
            dronerefly_map::math::length(dronerefly_map::math::sub(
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

/// The photo nearest a point of the view, within reach of a click, as the scene draws them:
/// by their pinholes, else by their marks, `scale` pixels a point. Its time.
pub(super) fn pick(
    projector: &Projector,
    photos: &Photos,
    (pinholes, marks): (Option<&ModelLayer>, Option<&SymbolLayer>),
    scale: f32,
    at: [f32; 2],
) -> Option<f64> {
    let shot = match (pinholes, marks) {
        (Some(pinholes), _) => photos.of_pinhole(pinholes.under(projector, at, PICK_DISTANCE)?),
        (None, Some(marks)) => photos.of_mark(marks.under(projector, scale, at, MARK_REACH)?),
        (None, None) => None,
    }?;
    Some(photos.shots.get(shot)?.t)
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
                floor: 0.0,
                pitch: 0.0,
                heading: 0.0,
                attitude: [0.0; 3],
            })
            .collect()
    }

    #[test]
    fn the_photos_shown_follow_the_track() {
        let shots = shots(&[10.0, 20.0, 30.0, 40.0]);
        assert_eq!(shown(&shots, LineShown::All), 0..4);
        assert_eq!(shown(&shots, LineShown::Until(20.0)), 0..2);
        assert_eq!(shown(&shots, LineShown::Until(5.0)), 0..0);
        let trail = LineShown::Trail {
            until: 35.0,
            span: 10.0,
        };
        assert_eq!(shown(&shots, trail), 2..3);
        assert_eq!(shown(&shots, LineShown::Hidden), 0..0);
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
    fn a_click_picks_the_photo_of_the_pinhole_or_the_mark_it_is_on() {
        use dronerefly_map::camera::OrbitCamera;
        use dronerefly_map::geo::Local;
        use dronerefly_map::globe::Globe;
        use dronerefly_map::{Disc, Model, ModelLook, ModelSize, Symbol};

        // Four photos 100 m apart to the east, the last three shown, the third the last taken
        let mut shots = shots(&[10.0, 20.0, 30.0, 40.0]);
        for (i, shot) in shots.iter_mut().enumerate() {
            shot.position = [i as f32 * 100.0, 0.0, 0.0];
        }
        let photos = Photos {
            shots: shots.into(),
            shown: 1..4,
            last: Some(2),
        };
        // Seen straight down from 1 km, 800 by 600 points
        let local = Local::new(45.0, 6.0);
        let globe = Globe {
            local,
            transition: 0.0,
            at: [0.0; 2],
        };
        let camera = OrbitCamera::top([0.0; 3], 1000.0);
        let projector = Projector::new(camera, globe, [800.0, 600.0]);
        let on_view = |index: usize| projector.point(photos.shots[index].position).unwrap();
        // As pinholes, each in its turn
        let pinholes = ModelLayer {
            origin: local,
            models: (photos.shown.clone())
                .map(|index| Model {
                    position: photos.shots[index].position,
                    size: ModelSize::Pixels(10.0),
                    look: ModelLook::Solid,
                    over: true,
                    stem: None,
                    parts: Vec::new(),
                })
                .collect(),
        };
        let by_pinholes = |at| pick(&projector, &photos, (Some(&pinholes), None), 2.0, at);
        assert_eq!(by_pinholes(on_view(1)), Some(20.0));
        assert_eq!(by_pinholes(on_view(2)), Some(30.0));
        let [x, y] = on_view(3);
        assert_eq!(by_pinholes([x + 7.0, y]), Some(40.0));
        assert_eq!(by_pinholes([x + 9.0, y]), None);
        // The first photo isn't shown
        assert_eq!(by_pinholes(on_view(0)), None);
        // As marks, the last one taken after the others: discs of 3 points and a ring of 1
        let marks = SymbolLayer {
            origin: local,
            symbols: (photos.marked())
                .map(|index| Symbol {
                    position: photos.shots[index].position,
                    icon: Disc {
                        radius: 6.0,
                        color: [255; 4],
                        ring_width: 2.0,
                        ring: [0, 0, 0, 255],
                    },
                })
                .collect(),
        };
        let by_marks = |at| pick(&projector, &photos, (None, Some(&marks)), 2.0, at);
        assert_eq!(by_marks(on_view(1)), Some(20.0));
        assert_eq!(by_marks(on_view(2)), Some(30.0));
        assert_eq!(by_marks([x + 7.9, y]), Some(40.0));
        assert_eq!(by_marks([x + 8.1, y]), None);
        // Neither drawn: none picked
        assert_eq!(pick(&projector, &photos, (None, None), 2.0, [x, y]), None);
    }

    #[test]
    fn the_last_photo_is_the_last_taken_among_those_shown() {
        let shots = shots(&[10.0, 20.0, 30.0]);
        assert_eq!(last(&shots, &(0..3), 25.0), Some(1));
        assert_eq!(last(&shots, &(0..3), 5.0), None);
        assert_eq!(last(&shots, &(2..3), 25.0), None);
    }
}
