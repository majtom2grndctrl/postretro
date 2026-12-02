// The tracer locality pin on the SH closest-hit loop: an answer depends only
// on triangles whose padded boxes meet its segment, ties included, through
// any renumbering.
// See: context/lib/build_pipeline.md §Ray traversal (Answer contract)

use std::collections::HashMap;

use bvh::aabb::{Aabb, IntersectsAabb};
use glam::{DVec3, Vec3};
use nalgebra::Point3;

use super::RaytracingCtx;
use super::test_fixtures::{XorShift, extracted, floor_face, polygon_face};
use super::trace::{Hit, closest_hit, closest_hit_brute_force};
use crate::bvh_build::build_bvh;
use crate::geometry::{GeometryResult, StableTriangleId};
use crate::map_data::Face;
use crate::ray_traversal::{RAY_EPSILON, TraceRay, box_pad, pad_box, triangle_points};

/// A closest-hit answer as a warm build reuses it: the triangle by stable
/// identity, and the distance, point and normal bit for bit.
#[derive(Debug, PartialEq, Eq)]
struct Answer {
    triangle: StableTriangleId,
    distance: u32,
    point: [u32; 3],
    normal: [u32; 3],
    texture: String,
}

fn answer(geometry: &GeometryResult, hit: Option<Hit>) -> Option<Answer> {
    hit.map(|hit| Answer {
        triangle: geometry.triangle_id(hit.triangle),
        distance: hit.distance.to_bits(),
        point: hit.point.to_array().map(f32::to_bits),
        normal: hit.normal.to_array().map(f32::to_bits),
        texture: geometry.texture_names.names[hit.texture_index as usize].clone(),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RayKind {
    /// From anywhere in the room, any direction.
    Random,
    /// Onto a coincident pair, which ties at every distance: the `rust` and
    /// `moss` plates, some along their fan diagonal, where a plate's own two
    /// triangles tie too, or the `twin` pair.
    Tie,
    /// Along the bisector onto the step's convex edge, where both step
    /// faces' planes cross at one distance.
    Edge,
}

struct Ray {
    origin: Vec3,
    dir: Vec3,
    kind: RayKind,
}

fn quad(corners: [[f64; 3]; 4], texture: &str) -> Face {
    polygon_face(corners.into_iter().map(DVec3::from).collect(), texture)
}

/// What every variant keeps: a closed 10 × 4 × 8 m room; two coincident
/// plates, `rust` and `moss`, over `x, z ∈ [2, 4]` at `y = 1` (RW-5); two
/// coincident `twin` plates over `x ∈ [7, 9]`, `z ∈ [5.5, 7.5]` at
/// `y = 0.5`, one a whole side and one a fragment of a larger side; and a
/// step at `x ∈ [6, 7]`, `z ∈ [3, 5]`, whose riser and tread meet at a
/// convex edge along `x = 6, y = 2`. The twins and the step's two faces each
/// share a texture, so the BVH's primitive order, which sorts by texture
/// first, does not fix which of them a tie visits first: their cells and
/// index offsets do, and a renumber moves both.
fn core_faces() -> Vec<Face> {
    let twin = floor_face(0.5, [7.0, 9.0], [5.5, 7.5], "twin");
    let mut fragment = twin.clone();
    fragment.source_side = floor_face(0.5, [6.5, 9.5], [5.0, 8.0], "twin").source_side;
    let (x, y, z) = (10.0, 4.0, 8.0);
    vec![
        quad(
            [[0.0, 0.0, 0.0], [0.0, 0.0, z], [x, 0.0, z], [x, 0.0, 0.0]],
            "floor",
        ),
        quad(
            [[0.0, y, 0.0], [x, y, 0.0], [x, y, z], [0.0, y, z]],
            "ceiling",
        ),
        quad(
            [[0.0, 0.0, 0.0], [0.0, y, 0.0], [0.0, y, z], [0.0, 0.0, z]],
            "wall",
        ),
        quad([[x, 0.0, 0.0], [x, 0.0, z], [x, y, z], [x, y, 0.0]], "wall"),
        quad(
            [[0.0, 0.0, 0.0], [x, 0.0, 0.0], [x, y, 0.0], [0.0, y, 0.0]],
            "wall",
        ),
        quad([[0.0, 0.0, z], [0.0, y, z], [x, y, z], [x, 0.0, z]], "wall"),
        floor_face(1.0, [2.0, 4.0], [2.0, 4.0], "rust"),
        floor_face(1.0, [2.0, 4.0], [2.0, 4.0], "moss"),
        quad(
            [
                [6.0, 0.0, 3.0],
                [6.0, 0.0, 5.0],
                [6.0, 2.0, 5.0],
                [6.0, 2.0, 3.0],
            ],
            "step",
        ),
        floor_face(2.0, [6.0, 7.0], [3.0, 5.0], "step"),
        twin,
        fragment,
    ]
}

/// Small triangles scattered through the room and around it, outside its
/// walls: what an edit adds or removes.
fn distractor_faces(rng: &mut XorShift) -> Vec<Face> {
    (0..48)
        .map(|k| {
            let centre = if k % 2 == 0 {
                Vec3::new(
                    rng.range(0.5, 9.5),
                    rng.range(0.3, 3.7),
                    rng.range(0.5, 7.5),
                )
            } else {
                loop {
                    let p = Vec3::new(
                        rng.range(-8.0, 18.0),
                        rng.range(-6.0, 10.0),
                        rng.range(-8.0, 16.0),
                    );
                    let inside = p.cmpgt(Vec3::splat(-1.0)).all()
                        && p.cmplt(Vec3::new(11.0, 5.0, 9.0)).all();
                    if !inside {
                        break p;
                    }
                }
            };
            let size = rng.range(0.1, 0.8);
            loop {
                let corners: Vec<Vec3> = (0..3).map(|_| centre + rng.unit_vec() * size).collect();
                let cross = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
                if cross.length() > 0.05 * size * size {
                    break polygon_face(
                        corners.into_iter().map(Vec3::as_dvec3).collect(),
                        "distractor",
                    );
                }
            }
        })
        .collect()
}

/// Rays onto a coincident pair.
const TIE_RAYS: usize = 72;

fn rays(rng: &mut XorShift) -> Vec<Ray> {
    let mut rays = Vec::new();
    for _ in 0..500 {
        rays.push(Ray {
            origin: Vec3::new(
                rng.range(0.5, 9.5),
                rng.range(0.3, 3.7),
                rng.range(0.5, 7.5),
            ),
            dir: rng.unit_vec(),
            kind: RayKind::Random,
        });
    }
    for k in 0..TIE_RAYS {
        // Two in three onto the plates, every third of those along their
        // fan diagonal, (2, 1, 2) → (4, 1, 4); the rest onto the twins.
        let target = if k % 3 == 2 {
            Vec3::new(rng.range(7.05, 8.95), 0.5, rng.range(5.55, 7.2))
        } else if k % 6 == 0 {
            let s = rng.range(2.05, 3.95);
            Vec3::new(s, 1.0, s)
        } else {
            Vec3::new(rng.range(2.05, 3.95), 1.0, rng.range(2.05, 3.95))
        };
        let dir = if k % 2 == 0 {
            Vec3::NEG_Y
        } else {
            Vec3::new(rng.range(-0.4, 0.4), -1.0, rng.range(-0.4, 0.4)).normalize()
        };
        rays.push(Ray {
            // Short enough that no wall or step comes first.
            origin: target - dir * rng.range(0.4, 1.5),
            dir,
            kind: RayKind::Tie,
        });
    }
    let bisector = Vec3::new(1.0, -1.0, 0.0).normalize();
    for _ in 0..24 {
        let target = Vec3::new(6.0, 2.0, rng.range(3.1, 4.9));
        rays.push(Ray {
            origin: target - bisector * rng.range(0.5, 1.8),
            dir: bisector,
            kind: RayKind::Edge,
        });
    }
    rays
}

/// `faces` extracted into three cells, round robin.
fn build(faces: &[Face]) -> GeometryResult {
    let mut leaves = vec![Vec::new(); 3];
    for index in 0..faces.len() {
        leaves[index % 3].push(index);
    }
    extracted(faces, leaves)
}

/// The same faces renumbered every way a re-save or an edit elsewhere can
/// renumber them: face order shuffled, each polygon's corners rotated, and
/// five cells in place of three, listed in reverse.
fn build_renumbered(faces: &[Face], rng: &mut XorShift) -> GeometryResult {
    let mut shuffled: Vec<Face> = faces.to_vec();
    for i in (1..shuffled.len()).rev() {
        shuffled.swap(i, rng.index(i + 1));
    }
    for face in &mut shuffled {
        let turn = rng.index(face.vertices.len());
        face.vertices.rotate_left(turn);
    }
    let mut leaves = vec![Vec::new(); 5];
    for index in 0..shuffled.len() {
        leaves[(index * 7) % 5].push(index);
    }
    leaves.reverse();
    extracted(&shuffled, leaves)
}

/// Every ray's answer in `geometry`, traced through the padded bake tree,
/// after checking it against the brute-force reference.
fn trace_all(geometry: &GeometryResult, rays: &[Ray]) -> Vec<Option<Answer>> {
    let (bvh, primitives, _) = build_bvh(geometry).expect("bvh");
    let ctx = RaytracingCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry,
    };
    rays.iter()
        .map(|ray| {
            let traced = answer(
                geometry,
                closest_hit(&ctx, ray.origin, ray.dir, f32::INFINITY),
            );
            let reference = answer(
                geometry,
                closest_hit_brute_force(&ctx, ray.origin, ray.dir, f32::INFINITY),
            );
            assert_eq!(
                traced, reference,
                "ray {} along {}: traversal against brute force",
                ray.origin, ray.dir
            );
            traced
        })
        .collect()
}

/// Every triangle of `geometry` by stable id, with its corners.
fn triangles(geometry: &GeometryResult) -> HashMap<StableTriangleId, [Vec3; 3]> {
    let indices = geometry.geometry.indices.len() as u32;
    (0..indices)
        .step_by(3)
        .map(|tri| {
            (
                geometry.triangle_id(tri),
                triangle_points(geometry, tri as usize),
            )
        })
        .collect()
}

/// The largest coordinate magnitude of `geometry`: the extent the bake
/// tree's pad reads.
fn extent(geometry: &GeometryResult) -> f32 {
    geometry
        .geometry
        .vertices
        .iter()
        .flat_map(|v| v.position)
        .fold(0.0f32, |extent, c| extent.max(c.abs()))
}

/// Whether the ray's segment, from `origin` to `bound`, meets the padded box
/// of the triangle `corners`, as the traversal's own box query reads it,
/// prune slack included: the test the ray-record re-trace applies to a
/// changed triangle.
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

/// How many triangles of `geometry` the ray crosses at exactly its answer's
/// `f32` distance: more than one is a tie the answer had to break.
fn tied_at(geometry: &GeometryResult, ray: &Ray, answer: &Answer) -> usize {
    let trace = TraceRay::new(ray.origin, ray.dir);
    let indices = geometry.geometry.indices.len();
    (0..indices)
        .step_by(3)
        .filter(|&tri| {
            trace
                .hit(triangle_points(geometry, tri), RAY_EPSILON, f32::INFINITY)
                .is_some_and(|hit| (hit.t as f32).to_bits() == answer.distance)
        })
        .count()
}

// R5: the tracer locality pin, on the SH closest-hit loop the ray records
// re-evaluate. Six variants of one scene keep its core and add a different
// subset of 48 distractor triangles; every other variant is also renumbered
// (`build_renumbered`), so an edit renumbers every other triangle. For every
// ray and every pair of variants whose difference holds no triangle whose
// padded box meets the first variant's segment (to its hit, or unbounded on
// a miss), the two answers are equal: triangle by stable id, distance, point
// and normal bit for bit. Rays onto the coincident pairs and along a plate's
// fan diagonal tie exactly, so the pin covers the tie-break. The traversal
// equals its brute-force reference on every ray of every variant.
#[test]
fn closest_hit_answers_depend_only_on_triangles_whose_padded_boxes_meet_the_segment() {
    let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
    let core = core_faces();
    let distractors = distractor_faces(&mut rng);
    let rays = rays(&mut rng);

    let mut masks: Vec<Vec<bool>> = vec![vec![false; 48], vec![true; 48]];
    for _ in 0..4 {
        masks.push((0..48).map(|_| rng.unit() < 0.5).collect());
    }
    let variants: Vec<GeometryResult> = masks
        .iter()
        .enumerate()
        .map(|(k, mask)| {
            let mut faces = core.clone();
            faces.extend(
                distractors
                    .iter()
                    .zip(mask)
                    .filter(|(_, kept)| **kept)
                    .map(|(face, _)| face.clone()),
            );
            // Every other edit also renumbers every other triangle.
            if k % 2 == 1 {
                build_renumbered(&faces, &mut rng)
            } else {
                build(&faces)
            }
        })
        .collect();
    let pad = box_pad(variants.iter().map(extent).fold(0.0, f32::max));
    let answers: Vec<Vec<Option<Answer>>> = variants.iter().map(|v| trace_all(v, &rays)).collect();
    let sets: Vec<HashMap<StableTriangleId, [Vec3; 3]>> = variants.iter().map(triangles).collect();

    let mut ties = 0;
    for (ray, answer) in rays.iter().zip(&answers[0]) {
        if ray.kind == RayKind::Tie {
            let answer = answer.as_ref().expect("a tie ray meets the plates");
            assert!(
                tied_at(&variants[0], ray, answer) >= 2,
                "ray {} along {} ties the coincident plates",
                ray.origin,
                ray.dir
            );
            ties += 1;
        }
    }

    let (mut compared, mut compared_ties, mut skipped) = (0, 0, 0);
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
                    .map_or(f32::INFINITY, |a| f32::from_bits(a.distance));
                if difference
                    .iter()
                    .any(|&corners| meets(ray.origin, ray.dir, bound, corners, pad))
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
                if ray.kind != RayKind::Random {
                    compared_ties += 1;
                }
            }
        }
    }
    assert_eq!(ties, TIE_RAYS);
    assert!(
        compared > 10_000 && compared_ties > 1_500 && skipped > 500,
        "{compared} compared ({compared_ties} on tie or edge rays), {skipped} skipped"
    );
}

// R5: a full renumber, face order shuffled, every polygon's corners rotated,
// cells renumbered and the BVH rebuilt over the new primitive order, never
// changes an answer, exact ties at equal `f32` distance included: with and
// without the distractors, every ray names the same stable triangle at the
// same distance, point and normal, and the traversal equals its brute-force
// reference in both numberings.
#[test]
fn closest_hit_answers_survive_a_full_renumber_ties_included() {
    let mut rng = XorShift(0xD1B5_4A32_D192_ED03);
    let core = core_faces();
    let distractors = distractor_faces(&mut rng);
    let rays = rays(&mut rng);
    let mut everything = core.clone();
    everything.extend(distractors);

    for faces in [&core, &everything] {
        let first = build(faces);
        let renumbered = build_renumbered(faces, &mut rng);
        assert_ne!(
            first.face_ids, renumbered.face_ids,
            "the renumber moves faces to other indices"
        );
        let before = trace_all(&first, &rays);
        let after = trace_all(&renumbered, &rays);
        let mut ties = 0;
        for ((ray, a), b) in rays.iter().zip(&before).zip(&after) {
            assert_eq!(b, a, "ray {} along {}: renumbered", ray.origin, ray.dir);
            if let Some(a) = a
                && tied_at(&first, ray, a) >= 2
            {
                ties += 1;
            }
        }
        assert!(ties >= TIE_RAYS, "{ties} rays tie");
    }
}
