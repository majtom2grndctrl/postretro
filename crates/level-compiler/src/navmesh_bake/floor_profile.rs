// The drawn floor along a line between two grid columns: where a body's feet
// are on the way, so a hull is tested against the space the body really fills.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::DVec3;

use super::{STEP_EPS, Triangle};
use crate::map_data::NavParams;

/// A stretch of line shorter than this holds no floor of its own.
const MIN_STRETCH_M: f64 = 1.0e-7;

/// One straight run of floor under a line: its ends, at the height of the feet.
pub(super) type FloorRun = [DVec3; 2];

/// The part of a line over one triangle, by distance along it, with the
/// triangle's height at each end.
struct Slice {
    start: f64,
    end: f64,
    heights: [f64; 2],
}

impl Slice {
    fn height(&self, along: f64) -> f64 {
        let part = (along - self.start) / (self.end - self.start);
        self.heights[0] + (self.heights[1] - self.heights[0]) * part
    }
}

/// The lowest and highest a body's feet can be on the way from `from` to `to`:
/// up to a step over the lower end, and as far past both ends as the ground at
/// each, carried on until the two meet, dips or peaks between them. `rises` is
/// how much the ground at each end climbs over the whole way, 0 on the level.
pub(super) fn heights_between(
    [from, to]: [DVec3; 2],
    rises: [f64; 2],
    params: &NavParams,
) -> [f64; 2] {
    let slack = f64::from(STEP_EPS);
    let dip = (from.y + rises[0].min(0.0)).max(to.y - rises[1].max(0.0));
    let peak = (from.y + rises[0].max(0.0)).min(to.y - rises[1].min(0.0));
    let lowest = from.y.min(to.y) - slack;
    let highest = from.y.max(to.y).max(lowest + f64::from(params.step_height)) + 2.0 * slack;
    [lowest.min(dip - slack), highest.max(peak + 2.0 * slack)]
}

/// The floor a body walks from `from` to `to`, whose heights are where it
/// stands at each: the highest drawn surface within `heights` along the way. A
/// step shows as two level runs, not one slope. Over a gap in the floor the run
/// goes straight across.
pub(super) fn floor_between<'t>(
    triangles: impl Iterator<Item = &'t Triangle>,
    from: DVec3,
    to: DVec3,
    [lowest, highest]: [f64; 2],
) -> Vec<FloorRun> {
    let flat = DVec3::new(to.x - from.x, 0.0, to.z - from.z);
    let length = flat.length();
    if length <= MIN_STRETCH_M {
        return Vec::new();
    }
    let along = flat / length;

    let slices: Vec<Slice> = triangles
        .filter_map(|triangle| slice(triangle, from, along, length))
        .collect();
    let mut breaks: Vec<f64> = slices
        .iter()
        .flat_map(|slice| [slice.start, slice.end])
        .chain([0.0, length])
        .collect();
    breaks.sort_by(f64::total_cmp);

    breaks
        .windows(2)
        .map(|pair| (pair[0], pair[1]))
        .filter(|(start, end)| end - start > MIN_STRETCH_M)
        .map(|(start, end)| {
            let middle = (start + end) * 0.5;
            let floor = slices
                .iter()
                .filter(|slice| slice.start < middle && middle < slice.end)
                .filter(|slice| (lowest..=highest).contains(&slice.height(middle)))
                .max_by(|a, b| a.height(middle).total_cmp(&b.height(middle)));
            [start, end].map(|at| {
                let height = match floor {
                    Some(slice) => slice.height(at),
                    None => from.y + (to.y - from.y) * (at / length),
                };
                let point = from + along * at;
                DVec3::new(point.x, height, point.z)
            })
        })
        .collect()
}

/// The part of the line over `triangle`. `None` when the line misses it, or it
/// faces down or sideways and so holds nobody up.
fn slice(triangle: &Triangle, from: DVec3, along: DVec3, length: f64) -> Option<Slice> {
    let [a, b, c] = [triangle.a, triangle.b, triangle.c].map(|vertex| vertex.as_dvec3() - from);
    // Twice the footprint's area, positive when the triangle faces up.
    let area = (b - a).cross(c - a).y;
    if area <= f64::EPSILON {
        return None;
    }

    // Each corner's weight at the line's start, and its change per metre along.
    let weights = [(b, c), (c, a), (a, b)].map(|(one, other)| {
        let edge = other - one;
        let weight = edge.z * -one.x - edge.x * -one.z;
        let rate = edge.z * along.x - edge.x * along.z;
        (weight / area, rate / area)
    });
    let (mut start, mut end) = (0.0_f64, length);
    for (weight, rate) in weights {
        if rate.abs() <= f64::EPSILON {
            if weight < 0.0 {
                return None;
            }
        } else if rate > 0.0 {
            start = start.max(-weight / rate);
        } else {
            end = end.min(-weight / rate);
        }
    }
    if end - start <= MIN_STRETCH_M {
        return None;
    }
    let height = |at: f64| {
        from.y
            + [a, b, c]
                .iter()
                .zip(weights)
                .map(|(corner, (weight, rate))| corner.y * (weight + rate * at))
                .sum::<f64>()
    };
    Some(Slice {
        start,
        end,
        heights: [height(start), height(end)],
    })
}

#[cfg(test)]
mod tests {
    use super::super::collect_triangles;
    use super::super::tests::{floor_quad, geo_from_triangles};
    use super::*;

    fn runs(quads: &[[[[f32; 3]; 3]; 2]], from: [f64; 3], to: [f64; 3]) -> Vec<FloorRun> {
        let triangles = collect_triangles(&geo_from_triangles(&quads.concat()));
        let (from, to) = (from.into(), to.into());
        let heights = heights_between([from, to], [0.0; 2], &NavParams::default());
        floor_between(triangles.iter(), from, to, heights)
    }

    /// The runs' heights at `x`, for lines along +X.
    fn heights_at(runs: &[FloorRun], x: f64) -> Vec<f64> {
        runs.iter()
            .filter(|[start, end]| start.x <= x && x <= end.x)
            .map(|[start, end]| start.y + (end.y - start.y) * (x - start.x) / (end.x - start.x))
            .collect()
    }

    fn assert_height(runs: &[FloorRun], x: f64, expected: f64) {
        let heights = heights_at(runs, x);
        assert!(!heights.is_empty(), "no floor at {x}: {runs:?}");
        for height in heights {
            assert!((height - expected).abs() < 1.0e-5, "{height} at {x}");
        }
    }

    #[test]
    fn a_step_is_two_level_runs_with_the_riser_where_it_is_drawn() {
        let quads = [
            floor_quad(0.0, 0.0, 1.1, 1.0, 0.0),
            floor_quad(1.1, 0.0, 2.0, 1.0, 0.4),
        ];
        let up = runs(&quads, [0.9, 0.0, 0.3], [1.2, 0.4, 0.3]);
        assert_height(&up, 1.05, 0.0);
        assert_height(&up, 1.15, 0.4);

        let down = runs(&quads, [1.2, 0.4, 0.3], [0.9, 0.0, 0.3]);
        let flipped: Vec<FloorRun> = down.iter().map(|&[a, b]| [b, a]).collect();
        assert_height(&flipped, 1.05, 0.0);
        assert_height(&flipped, 1.15, 0.4);
    }

    #[test]
    fn a_gap_is_crossed_straight_and_a_floor_out_of_reach_is_not_the_floor() {
        let quads = [
            floor_quad(0.0, 0.0, 1.0, 1.0, 0.0),
            floor_quad(1.2, 0.0, 2.0, 1.0, 0.2),
            // A cellar under the gap, and a gallery over everything.
            floor_quad(0.0, 0.0, 2.0, 1.0, -3.0),
            floor_quad(0.0, 0.0, 2.0, 1.0, 3.0),
        ];
        let runs = runs(&quads, [0.9, 0.0, 0.3], [1.3, 0.2, 0.3]);
        assert_height(&runs, 0.95, 0.0);
        assert_height(&runs, 1.1, 0.1);
        assert_height(&runs, 1.25, 0.2);
    }

    // A peak a metre up, met from cells whose centres stand half that high: no
    // step reaches it, but the ramps do. The same ground upside down is a dip.
    #[test]
    fn steep_ground_peaks_and_dips_past_both_ends() {
        let ramp = |x0: f32, y0: f32, x1: f32, y1: f32| {
            [
                [[x0, y0, 0.0], [x1, y1, 1.0], [x1, y1, 0.0]],
                [[x0, y0, 0.0], [x0, y0, 1.0], [x1, y1, 1.0]],
            ]
        };
        for (sign, params) in [1.0_f32, -1.0].map(|sign| (sign, NavParams::default())) {
            let quads = [
                ramp(0.0, 0.0, 1.0, sign * 2.0),
                ramp(1.0, sign * 2.0, 2.0, 0.0),
            ];
            let triangles = collect_triangles(&geo_from_triangles(&quads.concat()));
            let height = f64::from(sign);
            let (from, to) = (DVec3::new(0.5, height, 0.3), DVec3::new(1.5, height, 0.3));
            let heights = heights_between([from, to], [2.0 * height, -2.0 * height], &params);
            let runs = floor_between(triangles.iter(), from, to, heights);
            assert_height(&runs, 0.75, 1.5 * height);
            assert_height(&runs, 1.0, 2.0 * height);
            assert_height(&runs, 1.25, 1.5 * height);
        }
    }

    #[test]
    fn a_curb_between_two_level_ends_is_floor() {
        let quads = [
            floor_quad(0.0, 0.0, 2.0, 1.0, 0.0),
            floor_quad(1.0, 0.0, 1.1, 1.0, 0.3),
        ];
        let runs = runs(&quads, [0.9, 0.0, 0.3], [1.2, 0.0, 0.3]);
        assert_height(&runs, 1.05, 0.3);
        assert_height(&runs, 1.15, 0.0);
    }
}
