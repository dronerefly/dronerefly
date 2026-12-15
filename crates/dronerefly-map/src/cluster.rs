//! Places of the world that would cover each other on a view, as clusters: what a map of many
//! markers shows as one, with how many it stands for, until the view is near enough to tell
//! them apart. A function over places, which draws nothing: its host makes a symbol of each
//! cluster, and asks again as the view zooms.

use std::collections::HashMap;

/// Places that stand near each other, as one
#[derive(Debug, Clone, PartialEq)]
pub struct Cluster {
    /// Its middle on the world's square: the mean of its places
    pub at: [f64; 2],
    /// Its places, by their indices, in their order
    pub members: Vec<usize>,
}

/// The radius of a cluster on the world's square, for markers `points` points apart on a view
/// where a point covers `world_per_point` of the square
/// ([`crate::Projector::world_per_point`]): how near each other places are one cluster. By
/// zoom levels, each twice the one before: the clusters stay as they are while the view zooms
/// within a level, and change all at once from a level to the next, rather than one here and
/// one there all along.
pub fn radius(world_per_point: f64, points: f32) -> f64 {
    let asked = world_per_point * f64::from(points);
    if asked.is_finite() && asked > 0.0 {
        2f64.powf(asked.log2().round())
    } else {
        0.0
    }
}

/// The clusters of places of the world's square: each place, in its turn, takes with it those
/// not yet taken within `radius` of it, across the antimeridian too. The clusters are in the
/// order of their first places; a place alone is a cluster of one, and a place that is not a
/// number is in none. The same places and the same radius give the same clusters, wherever
/// the view is.
pub fn clusters(places: &[[f64; 2]], radius: f64) -> Vec<Cluster> {
    let radius = if radius.is_finite() {
        radius.max(0.0)
    } else {
        0.0
    };
    // A grid of cells as wide as the radius, around the world: the places near one are in
    // its cell and those around it
    let side = radius.clamp(1e-9, 1.0);
    let columns = (1.0 / side).floor().max(1.0) as i64;
    let cell = |[x, y]: [f64; 2]| {
        let column = ((x.rem_euclid(1.0)) / side).floor() as i64;
        (column.min(columns - 1), (y / side).floor() as i64)
    };
    let there = |place: &[f64; 2]| place[0].is_finite() && place[1].is_finite();
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (index, place) in places.iter().enumerate().filter(|(_, place)| there(place)) {
        grid.entry(cell(*place)).or_default().push(index);
    }
    // East of a place, the shorter way around the world
    let east = |from: f64, to: f64| {
        let way = (to - from).rem_euclid(1.0);
        if way > 0.5 {
            way - 1.0
        } else {
            way
        }
    };
    let mut taken = vec![false; places.len()];
    let mut clusters = Vec::new();
    for (index, &[x, y]) in places.iter().enumerate() {
        if taken[index] || !there(&[x, y]) {
            continue;
        }
        taken[index] = true;
        let mut members = vec![index];
        let (column, row) = cell([x, y]);
        for dy in -1..=1 {
            for dx in -1..=1 {
                let near = ((column + dx).rem_euclid(columns), row + dy);
                for &other in grid.get(&near).into_iter().flatten() {
                    let [ox, oy] = places[other];
                    if !taken[other] && east(x, ox).hypot(oy - y) <= radius {
                        taken[other] = true;
                        members.push(other);
                    }
                }
            }
        }
        members.sort_unstable();
        // Their mean, from the first: on its side of the antimeridian
        let count = members.len() as f64;
        let (mut sum_east, mut sum_y) = (0.0, 0.0);
        for &member in &members {
            sum_east += east(x, places[member][0]);
            sum_y += places[member][1];
        }
        clusters.push(Cluster {
            at: [(x + sum_east / count).rem_euclid(1.0), sum_y / count],
            members,
        });
    }
    clusters
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members(clusters: &[Cluster]) -> Vec<Vec<usize>> {
        let members = clusters.iter().map(|cluster| cluster.members.clone());
        members.collect()
    }

    #[test]
    fn places_near_each_other_are_one_cluster_at_their_middle() {
        let places = [[0.50, 0.50], [0.70, 0.20], [0.51, 0.50], [0.50, 0.52]];
        let found = clusters(&places, 0.03);
        assert_eq!(members(&found), [vec![0, 2, 3], vec![1]]);
        let [x, y] = found[0].at;
        assert!((x - 1.51 / 3.0).abs() < 1e-12 && (y - 1.52 / 3.0).abs() < 1e-12);
        assert_eq!(found[1].at, [0.70, 0.20]);
        // Nearer the view, they are apart
        let alone = clusters(&places, 0.005);
        assert_eq!(members(&alone), [vec![0], vec![1], vec![2], vec![3]]);
        // From far, all of them are one
        assert_eq!(members(&clusters(&places, 0.5)), [vec![0, 1, 2, 3]]);
        assert_eq!(members(&clusters(&places, 4.0)), [vec![0, 1, 2, 3]]);
        assert!(clusters(&[], 0.1).is_empty());
    }

    #[test]
    fn a_place_takes_those_near_it_not_those_near_them() {
        // In a row, each within reach of the next only: the first takes the second, and the
        // third is alone
        let row = [[0.10, 0.5], [0.18, 0.5], [0.26, 0.5]];
        assert_eq!(members(&clusters(&row, 0.1)), [vec![0, 1], vec![2]]);
        // Whatever their order: the first given takes
        let row = [[0.18, 0.5], [0.26, 0.5], [0.10, 0.5]];
        assert_eq!(members(&clusters(&row, 0.1)), [vec![0, 1, 2]]);
        // At the radius itself, taken
        let edge = [[0.25, 0.5], [0.5, 0.5]];
        assert_eq!(members(&clusters(&edge, 0.25)), [vec![0, 1]]);
        assert_eq!(members(&clusters(&edge, 0.2499)), [vec![0], vec![1]]);
    }

    #[test]
    fn places_on_both_sides_of_the_antimeridian_are_one_cluster() {
        let places = [[0.999, 0.4], [0.003, 0.4], [0.5, 0.4]];
        let found = clusters(&places, 0.01);
        assert_eq!(members(&found), [vec![0, 1], vec![2]]);
        // Their middle, just east of it, on the square
        let [x, y] = found[0].at;
        assert!((x - 0.001).abs() < 1e-12 && y == 0.4, "{x}");
        // And from a place just east of it
        let places = [[0.003, 0.4], [0.995, 0.4]];
        let found = clusters(&places, 0.01);
        assert_eq!(members(&found), [vec![0, 1]]);
        assert!((found[0].at[0] - 0.999).abs() < 1e-12);
    }

    #[test]
    fn places_at_the_same_place_are_always_one_cluster() {
        let places = [[0.3, 0.3], [0.3, 0.3], [0.3, 0.3 + 1e-7]];
        assert_eq!(members(&clusters(&places, 0.0)), [vec![0, 1], vec![2]]);
        // A radius that is none, or not a number: as none
        assert_eq!(members(&clusters(&places, -1.0)), [vec![0, 1], vec![2]]);
        assert_eq!(members(&clusters(&places, f64::NAN)), [vec![0, 1], vec![2]]);
        // A place that is not a number is in no cluster
        let places = [
            [0.3, 0.3],
            [f64::NAN, 0.3],
            [0.3, f64::INFINITY],
            [0.3, 0.3],
        ];
        assert_eq!(members(&clusters(&places, 0.1)), [vec![0, 3]]);
    }

    #[test]
    fn many_places_are_clustered_as_they_would_be_one_by_one() {
        // A thousand places spread over a part of the world, by a fixed sequence
        let mut seed = 12345u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let places: Vec<[f64; 2]> = (0..1000)
            .map(|_| [0.9 + next() * 0.2, next() * 0.2])
            .collect();
        let radius = 0.01;
        let found = clusters(&places, radius);
        // Each place in one cluster, and one only
        let mut seen = vec![0; places.len()];
        for cluster in &found {
            for &member in &cluster.members {
                seen[member] += 1;
            }
            // Within reach of its first place, around the world
            let [x, y] = places[cluster.members[0]];
            for &member in &cluster.members {
                let [ox, oy] = places[member];
                let way = (ox - x).rem_euclid(1.0);
                let way = way.min(1.0 - way);
                assert!(way.hypot(oy - y) <= radius);
            }
        }
        assert!(seen.iter().all(|&count| count == 1));
        // No first place within reach of an earlier one: it would have been taken
        for (index, cluster) in found.iter().enumerate() {
            let [x, y] = places[cluster.members[0]];
            for earlier in &found[..index] {
                let [ox, oy] = places[earlier.members[0]];
                let way = (ox - x).rem_euclid(1.0);
                let way = way.min(1.0 - way);
                assert!(way.hypot(oy - y) > radius);
            }
        }
        assert!(found.len() > 100 && found.len() < 1000, "{}", found.len());
    }

    #[test]
    fn the_radius_of_a_cluster_goes_by_zoom_levels() {
        // 40 points apart where they cover a part of the world that is a level's own
        let level = 2f64.powi(-15);
        let per_point = level / 40.0;
        assert_eq!(radius(per_point, 40.0), level);
        // The same while the view zooms a little, in or out
        assert_eq!(radius(1.3 * per_point, 40.0), level);
        assert_eq!(radius(0.75 * per_point, 40.0), level);
        // Twice it a level farther, half a level nearer
        assert_eq!(radius(2.0 * per_point, 40.0), 2.0 * level);
        assert_eq!(radius(1.5 * per_point, 40.0), 2.0 * level);
        assert_eq!(radius(0.5 * per_point, 40.0), level / 2.0);
        // Never far from what was asked: between 0.7 and 1.42 times it
        for step in 0..200 {
            let per_point = 1e-7 * 1.05f64.powi(step);
            let ratio = radius(per_point, 40.0) / (per_point * 40.0);
            assert!((0.70..1.42).contains(&ratio), "{ratio}");
        }
        // Nothing asked: no radius
        assert_eq!(radius(0.0, 40.0), 0.0);
        assert_eq!(radius(per_point, 0.0), 0.0);
        assert_eq!(radius(f64::NAN, 40.0), 0.0);
    }
}
