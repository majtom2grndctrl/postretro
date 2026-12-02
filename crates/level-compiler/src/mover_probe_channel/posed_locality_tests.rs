// The tracer locality pin on the posed closest-hit loop: a posed answer
// depends only on posed triangles whose padded boxes meet its segment, ties
// included, through any renumbering of the mover's brushes and sides.
// See: context/lib/build_pipeline.md §Ray traversal (Answer contract)

use std::collections::HashMap;

use bvh::aabb::{Aabb, IntersectsAabb};
use glam::{DVec3, Vec3};
use nalgebra::Point3;

use super::posed_solid::{PosedSolid, brush_with_sides};
use super::tests::solid;
use crate::geometry::{GeometryResult, StableTriangleId};
use crate::lightmap_bake::RAY_EPSILON;
use crate::map_data::BrushVolume;
use crate::ray_traversal::{TraceRay, box_pad, pad_box, triangle_points};

/// A posed answer as the bounce memo reuses it: the triangle by stable
/// identity (none for the inside-brush rule), and the distance and point
/// bit for bit.
#[derive(Debug, PartialEq, Eq)]
struct Answer {
    triangle: Option<StableTriangleId>,
    distance: u32,
    point: [u32; 3],
}

fn answer(solid: &PosedSolid, distance: f32, point: Vec3, triangle: Option<u32>) -> Answer {
    Answer {
        triangle: triangle.map(|t| solid.geometry().triangle_id(t)),
        distance: distance.to_bits(),
        point: point.to_array().map(f32::to_bits),
    }
}

/// The posed tracer's answer for the ray from `origin` along `dir`, nearer
/// than `nearest`.
fn traced(solid: &PosedSolid, ray: &Ray) -> Option<Answer> {
    solid
        .nearest_hit(ray.origin, ray.dir, ray.nearest)
        .map(|hit| answer(solid, hit.distance, hit.point, hit.triangle))
}

/// The brute-force reference: the same lift and inside-brush rule, then
/// every posed triangle through the shipped hit test, no box prefilter, and
/// the least `(f32 distance, stable triangle id)` nearer than `nearest`.
fn brute_force(solid: &PosedSolid, ray: &Ray) -> Option<Answer> {
    let lifted = ray.origin + ray.dir * RAY_EPSILON;
    if solid.contains(lifted) {
        return Some(answer(solid, 0.0, lifted, None));
    }
    let geometry = solid.geometry();
    let trace = TraceRay::new(lifted, ray.dir);
    (0..geometry.geometry.indices.len() as u32)
        .step_by(3)
        .filter_map(|tri| {
            let hit = trace.hit(
                triangle_points(geometry, tri as usize),
                RAY_EPSILON,
                ray.nearest,
            )?;
            let distance = hit.t as f32;
            (distance < ray.nearest).then_some((distance, geometry.triangle_id(tri), tri))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(distance, _, tri)| answer(solid, distance, lifted + ray.dir * distance, Some(tri)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RayKind {
    Random,
    /// Along the bisector onto a convex edge, where both faces' planes
    /// cross at one distance.
    Edge,
    /// Down onto a top face along its fan diagonal, where its two triangles
    /// tie.
    Diagonal,
}

struct Ray {
    origin: Vec3,
    dir: Vec3,
    nearest: f32,
    kind: RayKind,
}

/// A unit box brush at integer corner `at`. Unit boxes on the integer
/// lattice that do not touch never cut each other's sides, whatever the
/// order of their brushes or planes, so a renumber or a distractor changes
/// no other side's polygon. `renumbered` lists its planes, and so its
/// sides, in reverse, and starts each side's polygon at another corner.
fn unit_box(at: [i32; 3], renumbered: bool) -> BrushVolume {
    let min = DVec3::new(f64::from(at[0]), f64::from(at[1]), f64::from(at[2]));
    let max = min + DVec3::ONE;
    let mut planes = vec![
        (DVec3::X, max.x),
        (DVec3::NEG_X, -min.x),
        (DVec3::Y, max.y),
        (DVec3::NEG_Y, -min.y),
        (DVec3::Z, max.z),
        (DVec3::NEG_Z, -min.z),
    ];
    if renumbered {
        planes.reverse();
    }
    let mut brush = brush_with_sides(&planes);
    if renumbered {
        for (k, side) in brush.sides.iter_mut().enumerate() {
            let turn = (k + 1) % side.vertices.len();
            side.vertices.rotate_left(turn);
        }
    }
    brush
}

/// The mover's own two brushes.
const CORE: [[i32; 3]; 2] = [[0, 0, 0], [2, 0, 0]];

/// Boxes an edit adds or removes, clear of the core and of each other.
const DISTRACTORS: [[i32; 3]; 8] = [
    [4, 0, 0],
    [4, 0, 2],
    [0, 3, 0],
    [2, 3, 2],
    [0, 0, 3],
    [2, -3, 0],
    [0, 0, -3],
    [-3, 0, 0],
];

fn mover(boxes: &[[i32; 3]], renumbered: bool) -> PosedSolid {
    let mut brushes: Vec<BrushVolume> = boxes.iter().map(|&at| unit_box(at, renumbered)).collect();
    if renumbered {
        brushes.reverse();
    }
    solid(brushes)
}

fn inside_a_distractor(point: Vec3) -> bool {
    DISTRACTORS.iter().any(|at| {
        let min = Vec3::new(at[0] as f32, at[1] as f32, at[2] as f32) - Vec3::splat(0.01);
        point.cmpge(min).all() && point.cmple(min + Vec3::splat(1.02)).all()
    })
}

/// xorshift64: deterministic, no dependency.
struct XorShift(u64);

impl XorShift {
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    fn index(&mut self, len: usize) -> usize {
        ((self.unit() * len as f32) as usize).min(len - 1)
    }

    fn unit_vec(&mut self) -> Vec3 {
        loop {
            let v = Vec3::new(
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
            );
            let len = v.length();
            if len > 0.1 && len <= 1.0 {
                return v / len;
            }
        }
    }
}

fn rays() -> Vec<Ray> {
    let mut rng = XorShift(0xA076_1D64_78BD_642F);
    let mut rays = Vec::new();
    while rays.len() < 400 {
        let origin = Vec3::new(
            rng.range(-1.5, 4.0),
            rng.range(-1.5, 2.5),
            rng.range(-1.5, 2.5),
        );
        if inside_a_distractor(origin) {
            continue;
        }
        let nearest = if rays.len() % 2 == 0 {
            f32::INFINITY
        } else {
            rng.range(0.5, 6.0)
        };
        rays.push(Ray {
            origin,
            dir: rng.unit_vec(),
            nearest,
            kind: RayKind::Random,
        });
    }
    // Onto each core box's edge along x = at.x + 1, y = 1.
    let bisector = Vec3::new(-1.0, -1.0, 0.0).normalize();
    for at in CORE {
        for _ in 0..12 {
            let target = Vec3::new(at[0] as f32 + 1.0, 1.0, rng.range(0.1, 0.9));
            rays.push(Ray {
                origin: target - bisector * rng.range(0.3, 0.9),
                dir: bisector,
                nearest: f32::INFINITY,
                kind: RayKind::Edge,
            });
        }
    }
    // Down onto each core box's top along its fan diagonal, from its
    // canonical first corner (x, 1, 0) to (x + 1, 1, 1).
    for at in CORE {
        for _ in 0..12 {
            let s = rng.range(0.05, 0.95);
            rays.push(Ray {
                origin: Vec3::new(at[0] as f32 + s, 1.0 + rng.range(0.3, 1.2), s),
                dir: Vec3::NEG_Y,
                nearest: f32::INFINITY,
                kind: RayKind::Diagonal,
            });
        }
    }
    rays
}

/// Every ray's posed answer, after checking it against the brute-force
/// reference.
fn trace_all(solid: &PosedSolid, rays: &[Ray]) -> Vec<Option<Answer>> {
    rays.iter()
        .map(|ray| {
            let answer = traced(solid, ray);
            assert_eq!(
                answer,
                brute_force(solid, ray),
                "ray {} along {} nearer than {}: posed loop against brute force",
                ray.origin,
                ray.dir,
                ray.nearest
            );
            answer
        })
        .collect()
}

fn triangles(geometry: &GeometryResult) -> HashMap<StableTriangleId, [Vec3; 3]> {
    (0..geometry.geometry.indices.len() as u32)
        .step_by(3)
        .map(|tri| {
            (
                geometry.triangle_id(tri),
                triangle_points(geometry, tri as usize),
            )
        })
        .collect()
}

/// Whether the segment from `origin` to `bound` meets the padded box of
/// the triangle `corners`, as the bake traversal's box query reads it.
fn meets(origin: Vec3, dir: Vec3, bound: f32, corners: [Vec3; 3], pad: f32) -> bool {
    let min = corners[0].min(corners[1]).min(corners[2]).to_array();
    let max = corners[0].max(corners[1]).max(corners[2]).to_array();
    let (min, max) = pad_box(min, max, pad);
    TraceRay::new(origin, dir)
        .query(bound)
        .intersects_aabb(&Aabb::with_bounds(
            Point3::new(min[0], min[1], min[2]),
            Point3::new(max[0], max[1], max[2]),
        ))
}

/// How many posed triangles the ray crosses at exactly its answer's
/// distance.
fn tied_at(solid: &PosedSolid, ray: &Ray, answer: &Answer) -> usize {
    let geometry = solid.geometry();
    let trace = TraceRay::new(ray.origin + ray.dir * RAY_EPSILON, ray.dir);
    (0..geometry.geometry.indices.len())
        .step_by(3)
        .filter(|&tri| {
            trace
                .hit(triangle_points(geometry, tri), RAY_EPSILON, ray.nearest)
                .is_some_and(|hit| (hit.t as f32).to_bits() == answer.distance)
        })
        .count()
}

// R5: the tracer locality pin on `PosedSolid::nearest_hit`, which the mover
// bounce memo's gather and later-bounce rays read. Variants of one mover
// keep its two core brushes and add a different subset of eight distractor
// brushes, each in its own brush order, half with every side renumbered, so
// each edit also renumbers every other triangle. For every ray and every pair of variants whose difference holds
// no posed triangle whose padded box meets the first variant's segment (to
// its hit, or to `nearest` on a miss), the answers are equal: triangle by
// stable id, distance and point bit for bit. Edge and fan-diagonal rays tie
// exactly. The loop equals its brute-force reference throughout. No ray
// starts inside a distractor: whether the lifted origin lies inside a posed
// brush is the inside-brush rule, a solid test the pose's memo keys whole,
// not a triangle answer.
#[test]
fn posed_nearest_hit_depends_only_on_triangles_whose_padded_boxes_meet_the_segment() {
    let mut rng = XorShift(0x1405_7B7E_F767_814F);
    let rays = rays();
    let mut masks: Vec<Vec<bool>> = vec![vec![false; 8], vec![true; 8]];
    for _ in 0..4 {
        masks.push((0..8).map(|_| rng.unit() < 0.5).collect());
    }
    let variants: Vec<PosedSolid> = masks
        .iter()
        .enumerate()
        .map(|(k, mask)| {
            let mut boxes = CORE.to_vec();
            boxes.extend(
                DISTRACTORS
                    .iter()
                    .zip(mask)
                    .filter(|(_, kept)| **kept)
                    .map(|(at, _)| *at),
            );
            // Each edit also renumbers every other side: brushes shuffled,
            // and every other variant's planes and polygons renumbered.
            for i in (1..boxes.len()).rev() {
                boxes.swap(i, rng.index(i + 1));
            }
            mover(&boxes, k % 2 == 1)
        })
        .collect();
    let pad = box_pad(8.0);
    let answers: Vec<Vec<Option<Answer>>> = variants.iter().map(|v| trace_all(v, &rays)).collect();
    let sets: Vec<HashMap<StableTriangleId, [Vec3; 3]>> =
        variants.iter().map(|v| triangles(v.geometry())).collect();

    let mut ties = 0;
    for (ray, answer) in rays.iter().zip(&answers[1]) {
        if ray.kind != RayKind::Random {
            let answer = answer
                .as_ref()
                .expect("an edge or diagonal ray meets the core");
            if tied_at(&variants[1], ray, answer) >= 2 {
                ties += 1;
            }
        }
    }

    let (mut compared, mut skipped) = (0, 0);
    for (i, from) in sets.iter().enumerate() {
        for (j, to) in sets.iter().enumerate() {
            if i == j {
                continue;
            }
            let difference: Vec<[Vec3; 3]> = from
                .iter()
                .filter(|(id, _)| !to.contains_key(id))
                .chain(to.iter().filter(|(id, _)| !from.contains_key(id)))
                .map(|(_, corners)| *corners)
                .collect();
            for (r, ray) in rays.iter().enumerate() {
                let bound = answers[i][r]
                    .as_ref()
                    .map_or(ray.nearest, |a| f32::from_bits(a.distance));
                let lifted = ray.origin + ray.dir * RAY_EPSILON;
                if difference
                    .iter()
                    .any(|&corners| meets(lifted, ray.dir, bound, corners, pad))
                {
                    skipped += 1;
                    continue;
                }
                assert_eq!(
                    answers[j][r], answers[i][r],
                    "ray {} along {}: variant {j} against {i}, no changed triangle on the segment",
                    ray.origin, ray.dir
                );
                compared += 1;
            }
        }
    }
    assert!(ties >= 40, "{ties} edge or diagonal rays tie");
    assert!(
        compared > 5_000 && skipped > 300,
        "{compared} compared, {skipped} skipped"
    );
}

// R5: renumbering a mover, its brushes listed in reverse, each brush's
// planes and so its sides in reverse, and each side's polygon started at
// another corner, never changes a posed answer, exact ties at equal `f32`
// distance included: every ray names the same stable triangle at the same
// distance and point, with and without the distractors, and the loop equals
// its brute-force reference in both numberings.
#[test]
fn posed_nearest_hit_answers_survive_a_full_renumber_ties_included() {
    let rays = rays();
    let mut everything = CORE.to_vec();
    everything.extend(DISTRACTORS);
    for boxes in [&CORE[..], &everything[..]] {
        let first = mover(boxes, false);
        let renumbered = mover(boxes, true);
        assert_ne!(
            first.geometry().face_ids,
            renumbered.geometry().face_ids,
            "the renumber moves sides to other face indices"
        );
        let before = trace_all(&first, &rays);
        let after = trace_all(&renumbered, &rays);
        let mut ties = 0;
        for ((ray, a), b) in rays.iter().zip(&before).zip(&after) {
            assert_eq!(b, a, "ray {} along {}: renumbered", ray.origin, ray.dir);
            if let Some(a) = a
                && a.triangle.is_some()
                && tied_at(&first, ray, a) >= 2
            {
                ties += 1;
            }
        }
        assert!(ties >= 40, "{ties} rays tie");
    }
}
