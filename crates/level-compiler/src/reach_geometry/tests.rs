// The changed set's early-exit queries against their collect-then-test
// oracles: each returns the same answer as before for random changed sets,
// segments, rays and boxes.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use bvh::aabb::Aabb;
use glam::Vec3;
use nalgebra::Point3;
use proptest::prelude::*;

use super::{ChangedTriangles, TriangleBox, extent};
use crate::geometry::{StableFaceId, StableTriangleId};
use crate::ray_traversal::{AtSky, BoundedRay, RAY_EPSILON, ShadowSegment, TraceRay};

// The oracles: each query as it read before the early exit, collecting every
// box the tree offers and testing the list.

const BOTH: [AtSky; 2] = [AtSky::Lit, AtSky::Blocked];

fn oracle_crosses_segment(
    changed: &ChangedTriangles,
    from: Vec3,
    to: Vec3,
    at_sky: AtSky,
) -> bool {
    if changed.boxes.is_empty() {
        return false;
    }
    let Some(segment) = ShadowSegment::whole(from, to) else {
        return false;
    };
    let ray = segment.ray();
    let meets = |query: BoundedRay| !changed.bvh.traverse(&query, &changed.boxes).is_empty();
    let in_lift = || meets(BoundedRay::new(ray.origin(), -ray.direction(), RAY_EPSILON));
    meets(ray.query(segment.max_distance())) || (at_sky == AtSky::Lit && in_lift())
}

fn oracle_crosses_front_segment(changed: &ChangedTriangles, from: Vec3, to: Vec3) -> bool {
    if changed.boxes.is_empty() {
        return false;
    }
    let delta = to - from;
    let length = delta.length();
    if length <= 0.0 {
        return false;
    }
    let query = TraceRay::new(from, delta / length).query(length);
    !changed.bvh.traverse(&query, &changed.boxes).is_empty()
}

fn oracle_meets_box(changed: &ChangedTriangles, query: &Aabb<f32, 3>) -> bool {
    !changed.boxes.is_empty() && !changed.bvh.traverse(query, &changed.boxes).is_empty()
}

fn oracle_crosses(changed: &ChangedTriangles, origin: Vec3, dir: Vec3, bound: f32) -> bool {
    if changed.boxes.is_empty() {
        return false;
    }
    let query = TraceRay::new(origin, dir).query(bound);
    !changed.bvh.traverse(&query, &changed.boxes).is_empty()
}

/// A coordinate from a small lattice or a uniform draw, so segment ends and
/// box faces often coincide and segments run along axes.
fn coord() -> impl Strategy<Value = f32> {
    prop_oneof![(-6i32..=6).prop_map(|v| v as f32), -8.0f32..8.0]
}

fn point() -> impl Strategy<Value = Vec3> {
    (coord(), coord(), coord()).prop_map(|(x, y, z)| Vec3::new(x, y, z))
}

fn direction() -> impl Strategy<Value = Vec3> {
    let lattice = || prop_oneof![Just(-1.0f32), Just(0.0f32), Just(1.0f32)];
    prop_oneof![
        (lattice(), lattice(), lattice()).prop_map(|(x, y, z)| Vec3::new(x, y, z)),
        (-1.0f32..1.0, -1.0f32..1.0, -1.0f32..1.0).prop_map(|(x, y, z)| Vec3::new(x, y, z)),
    ]
    .prop_filter("non-zero", |d| d.length() > 1e-3)
    .prop_map(Vec3::normalize)
}

/// A triangle box with a small extent, some flat on an axis.
fn triangle_box() -> impl Strategy<Value = ([f32; 3], [f32; 3])> {
    (point(), 0.0f32..1.5, 0.0f32..1.5, 0.0f32..1.5)
        .prop_map(|(min, dx, dy, dz)| (min.to_array(), (min + Vec3::new(dx, dy, dz)).to_array()))
}

type BoxSets = (
    Vec<([f32; 3], [f32; 3])>,
    Vec<([f32; 3], [f32; 3])>,
    Vec<([f32; 3], [f32; 3])>,
);

/// Boxes only the baseline holds, boxes both hold and boxes only the
/// current holds.
fn box_sets() -> impl Strategy<Value = BoxSets> {
    (
        prop::collection::vec(triangle_box(), 0..24),
        prop::collection::vec(triangle_box(), 0..8),
        prop::collection::vec(triangle_box(), 0..24),
    )
}

/// The change between a baseline and a current triangle set built from
/// `sets`, each triangle's id distinct.
fn changed_set((removed, kept, added): BoxSets) -> ChangedTriangles {
    let tri = |n: usize, (min, max): ([f32; 3], [f32; 3])| TriangleBox {
        id: StableTriangleId {
            face: StableFaceId {
                geometry: n as u128,
                variant: 0,
            },
            ordinal: 0,
        },
        offset: n as u32 * 3,
        min,
        max,
    };
    let removed = removed.into_iter().enumerate().map(|(i, b)| tri(i, b));
    let kept: Vec<TriangleBox> = kept
        .into_iter()
        .enumerate()
        .map(|(i, b)| tri(1_000 + i, b))
        .collect();
    let added = added
        .into_iter()
        .enumerate()
        .map(|(i, b)| tri(2_000 + i, b));
    let baseline: Vec<TriangleBox> = removed.chain(kept.iter().copied()).collect();
    let current: Vec<TriangleBox> = kept.iter().copied().chain(added).collect();
    ChangedTriangles::between(&baseline, &current, extent(&baseline).max(extent(&current)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    #[test]
    fn early_exit_segments_and_rays_equal_the_collecting_oracle(
        sets in box_sets(),
        from in point(),
        to in point(),
        dir in direction(),
        bound in prop_oneof![Just(f32::INFINITY), 0.0f32..20.0],
    ) {
        let changed = changed_set(sets);
        for at_sky in BOTH {
            prop_assert_eq!(
                changed.crosses_segment(from, to, at_sky),
                oracle_crosses_segment(&changed, from, to, at_sky)
            );
        }
        prop_assert_eq!(
            changed.crosses_front_segment(from, to),
            oracle_crosses_front_segment(&changed, from, to)
        );
        prop_assert_eq!(
            changed.crosses(from, dir, bound),
            oracle_crosses(&changed, from, dir, bound)
        );
    }

    #[test]
    fn early_exit_box_equals_the_collecting_oracle(
        sets in box_sets(),
        (min, max) in triangle_box(),
    ) {
        let changed = changed_set(sets);
        let query = Aabb::with_bounds(Point3::from(min), Point3::from(max));
        prop_assert_eq!(changed.meets_box(&query), oracle_meets_box(&changed, &query));
    }
}

/// An empty change and a one-box change, whose tree root is a leaf: the
/// root leaf is entered by its own box.
#[test]
fn empty_and_single_box_changes_answer_as_the_oracle() {
    let none = ChangedTriangles::between(&[], &[], 0.0);
    assert!(!none.crosses_segment(Vec3::ZERO, Vec3::X, AtSky::Lit));

    let one = TriangleBox {
        id: StableTriangleId {
            face: StableFaceId {
                geometry: 7,
                variant: 0,
            },
            ordinal: 0,
        },
        offset: 0,
        min: [1.0, -0.5, -0.5],
        max: [1.0, 0.5, 0.5],
    };
    let changed = ChangedTriangles::between(&[], &[one], extent(&[one]));
    assert_eq!(changed.bvh.nodes.len(), 1, "a one-box tree is a root leaf");
    for (from, to) in [
        (Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0)),
        (Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0)),
        (Vec3::new(0.0, 3.0, 0.0), Vec3::new(2.0, 3.0, 0.0)),
    ] {
        for at_sky in BOTH {
            assert_eq!(
                changed.crosses_segment(from, to, at_sky),
                oracle_crosses_segment(&changed, from, to, at_sky)
            );
        }
    }
    assert!(changed.crosses_segment(Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0), AtSky::Blocked));
}

/// A sun's receiver can stand within the lift of a sky face, which then
/// decides its answer, so an edit to that face must be seen. No other light's
/// can: its trace starts past it.
#[test]
fn a_changed_face_in_the_lift_reaches_a_suns_segment_alone() {
    let sheet = TriangleBox {
        id: StableTriangleId {
            face: StableFaceId {
                geometry: 7,
                variant: 1,
            },
            ordinal: 0,
        },
        offset: 0,
        min: [-1.0, 4.0, -1.0],
        max: [1.0, 4.0, 1.0],
    };
    let changed = ChangedTriangles::between(&[], &[sheet], extent(&[sheet]));
    let crosses = |gap: f32, at_sky| {
        let from = Vec3::new(0.0, 4.0 - gap, 0.0);
        changed.crosses_segment(from, from + Vec3::Y * 10.0, at_sky)
    };
    // Nearer than the lift less the box's pad, so the lifted start is past it.
    assert_eq!(BOTH.map(|at_sky| crosses(2.0e-4, at_sky)), [true, false]);
    assert_eq!(BOTH.map(|at_sky| crosses(0.5, at_sky)), [true, true]);
}
