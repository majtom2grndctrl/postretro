// Reflection-probe capture fill: a kept brush's covering side, read where CSG removed it against an excluded brush.
// See: context/lib/resource_management.md §5.2 (Exclusion)

use glam::{DVec3, Vec3};

use super::capture_bounds::outside_by;
use super::capture_brushes::BrushFaces;
use super::capture_exclusion::CONTACT_TOLERANCE_M;
use super::hit::{SceneTracer, SurfaceHit, SurfacePoint};
use crate::brush_identity::StableSideId;
use crate::geometry::{GeometryResult, brush_side_texel_uv};
use crate::map_data::{BrushSide, BrushVolume};

/// How far outside an excluded hull, off its planes, a covering side may be
/// crossed and still fill, and how far along the ray before the hull's
/// entry; also the plane-match and in-polygon slack. Brush CSG cuts a kept
/// face within its contact epsilon of the excluded brush, measured off the
/// brush's planes, so a side crossed that close is one the excluded brush
/// removed, at any ray angle. A kept front face nearer than the crossing
/// hides it, so a grazing ray's fill never reaches past what it would read.
pub(in crate::reflection_probes) const FILL_TOLERANCE_M: f64 = CONTACT_TOLERANCE_M;
/// Normals within this cosine of each other are one plane's.
const COPLANAR_MIN_COS: f64 = 1.0 - 1.0e-4;

/// A kept brush an excluded one touches, with each side's surviving
/// coplanar post-cut faces.
#[derive(Debug, Clone)]
pub(super) struct KeptCandidate {
    pub brush: u32,
    /// Parallel to the brush's `sides`.
    sides: Vec<CoveringSide>,
}

#[derive(Debug, Clone, Default)]
struct CoveringSide {
    /// Surviving post-cut faces of the brush on this side's plane, ascending.
    faces: Vec<u32>,
    /// The side's texture in the level's texture table.
    texture_index: Option<u32>,
}

/// A ray that crossed an excluded hull reads a kept brush's covering side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Fill {
    /// From the ray origin to the fill point, on the covering side's plane.
    pub distance: f32,
    /// The covering side (`BrushVolume::sides` of `brush`) whose material
    /// and texture projection the fill reads.
    pub brush: u32,
    pub side: u32,
    pub texture_index: u32,
    /// The nearest point to the fill on the pooled surviving faces, whose
    /// lightmap, animated block, texel density, SH and sdf light it reads.
    /// Its `distance` is the fill's.
    pub lit: SurfaceHit,
    /// The covering side whose crossing set `distance`, as (brush, side of
    /// `BrushVolume::sides`): the nearest crossing, ties to the smaller
    /// [`StableSideId`]. Often the shading side itself.
    pub distance_side: (u32, u32),
}

impl KeptCandidate {
    /// One candidate per brush of `kept` (sorted), each side matched to the
    /// post-cut faces of that brush lying on its plane.
    pub(super) fn build(
        volumes: &[BrushVolume],
        brush_faces: &BrushFaces,
        geometry: &GeometryResult,
        kept: &[u32],
    ) -> Vec<Self> {
        let names = &geometry.texture_names.names;
        kept.iter()
            .map(|&brush| {
                let brush_sides = &volumes[brush as usize].sides;
                let mut sides: Vec<CoveringSide> = brush_sides
                    .iter()
                    .map(|side| CoveringSide {
                        faces: Vec::new(),
                        texture_index: names
                            .iter()
                            .position(|name| *name == side.texture)
                            .map(|i| i as u32),
                    })
                    .collect();
                // The brush's faces arrive ascending, so each side's do.
                for &face in brush_faces.of(brush) {
                    let Some((normal, distance)) = face_plane(geometry, face as usize) else {
                        continue;
                    };
                    for (side, covering) in brush_sides.iter().zip(&mut sides) {
                        if side.normal.dot(normal) >= COPLANAR_MIN_COS
                            && (side.distance - distance).abs() <= FILL_TOLERANCE_M
                        {
                            covering.faces.push(face);
                        }
                    }
                }
                Self { brush, sides }
            })
            .collect()
    }
}

/// Where the ray `(origin, unit direction)`, past its `entry` distance into
/// the excluded `hull`, first crosses into one of the `slots` candidates
/// through a side whose polygon holds the crossing, at a point inside the
/// hull or touching it ([`FILL_TOLERANCE_M`]). Every candidate side on that
/// crossing's plane pools its surviving faces, so a brush that lost the
/// coplanar dedupe never decides; the fill reads the nearest point on them,
/// ties to the smallest stable face id. `None` when no side is crossed, or the
/// first crossed has no surviving face: the exit decides instead. It runs
/// per excluded hull per capture ray, so it allocates nothing.
pub(super) fn find_fill(
    tracer: &SceneTracer<'_>,
    volumes: &[BrushVolume],
    candidates: &[KeptCandidate],
    slots: &[usize],
    ray: (DVec3, DVec3),
    excluded: (&BrushVolume, f64),
) -> Option<Fill> {
    let sides = |slot: usize| {
        volumes[candidates[slot].brush as usize]
            .sides
            .iter()
            .enumerate()
            .map(move |(index, side)| (slot, index, side))
    };
    // The nearest crossing names its side: at one distance, the smaller
    // stable side id, so the name never follows brush or side order.
    let mut nearest: Option<(f64, usize, usize)> = None;
    for (slot, index, side) in slots.iter().flat_map(|&slot| sides(slot)) {
        let Some(t) = crossing(side, ray, excluded) else {
            continue;
        };
        let replaces =
            nearest.is_none_or(|(best, best_slot, best_index)| match t.total_cmp(&best) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Greater => false,
                std::cmp::Ordering::Equal => {
                    let id = |slot: usize, index: usize| {
                        StableSideId::of(&volumes[candidates[slot].brush as usize].sides[index])
                    };
                    id(slot, index) < id(best_slot, best_index)
                }
            });
        if replaces {
            nearest = Some((t, slot, index));
        }
    }
    let (first, first_slot, first_index) = nearest?;
    let (origin, direction) = ray;
    let point = origin + direction * first;
    // Every crossed side on the first crossing's plane pools its faces. A
    // face belongs to one brush's one side, so none is visited twice.
    let mut best: Option<Nearest> = None;
    for (slot, index, side) in slots.iter().flat_map(|&slot| sides(slot)) {
        // The plane first, so sides off it skip the polygon test.
        if (side.normal.dot(point) - side.distance).abs() > FILL_TOLERANCE_M
            || crossing(side, ray, excluded).is_none()
        {
            continue;
        }
        for &face in &candidates[slot].sides[index].faces {
            nearest_on_face(tracer, face, point, (slot, index), &mut best);
        }
    }
    let Nearest {
        hit: lit,
        slot,
        side: index,
        ..
    } = best?;
    let candidate = &candidates[slot];
    // Known capture-only approximation: the material comes from the covering
    // side, but `lit.face` (which supplies the emissive volume factor) may
    // belong to a different coplanar kept brush. The runtime draws no face
    // here, so only the reflection capture can differ.
    let texture_index = candidate.sides[index]
        .texture_index
        .unwrap_or_else(|| tracer.geometry().geometry.faces[lit.face as usize].texture_index);
    let distance = first as f32;
    Some(Fill {
        distance,
        brush: candidate.brush,
        side: index as u32,
        texture_index,
        lit: SurfaceHit { distance, ..lit },
        distance_side: (candidates[first_slot].brush, first_index as u32),
    })
}

/// The fill a primary ray's record names, rebuilt without a trace: the
/// distance from `distance_side`'s plane crossing, the lit point the
/// closest point to the crossing on the recorded `lit` triangle (an
/// index-buffer offset; [`find_fill`] picks the nearest point across the
/// pooled faces, and the recorded triangle is that winner), and the material
/// and projection from `shading_side`. The same arithmetic as [`find_fill`],
/// so a fill a trace found rebuilds equal.
/// `None` when either side is no kept candidate's, the ray does not head
/// into the distance side, or the shading side pooled no face holding the
/// lit triangle.
pub(super) fn fill_of_record(
    tracer: &SceneTracer<'_>,
    volumes: &[BrushVolume],
    candidates: &[KeptCandidate],
    (origin, direction): (DVec3, DVec3),
    distance_side: (u32, u32),
    shading_side: (u32, u32),
    lit: u32,
) -> Option<Fill> {
    let slot_of = |brush: u32| candidates.binary_search_by_key(&brush, |c| c.brush).ok();
    slot_of(distance_side.0)?;
    let shading_slot = slot_of(shading_side.0)?;
    let side = volumes[distance_side.0 as usize]
        .sides
        .get(distance_side.1 as usize)?;
    let first = plane_crossing(side, (origin, direction))?;
    let covering = candidates[shading_slot]
        .sides
        .get(shading_side.1 as usize)?;
    let geometry = tracer.geometry();
    let face = geometry.face_of_triangle(lit) as u32;
    // The shading side pooled the lit face.
    if !covering.faces.contains(&face) {
        return None;
    }
    let section = &geometry.geometry;
    let at = lit as usize;
    let corners = [
        section.indices[at],
        section.indices[at + 1],
        section.indices[at + 2],
    ];
    let [a, b, c] = corners.map(|i| Vec3::from(section.vertices[i as usize].position).as_dvec3());
    let (_, barycentric) = closest_point_on_triangle(origin + direction * first, a, b, c);
    let texture_index = covering
        .texture_index
        .unwrap_or_else(|| section.faces[face as usize].texture_index);
    let distance = first as f32;
    Some(Fill {
        distance,
        brush: shading_side.0,
        side: shading_side.1,
        texture_index,
        lit: SurfaceHit {
            distance,
            face,
            triangle: corners,
            barycentric: barycentric.map(|w| w as f32),
        },
        distance_side,
    })
}

/// Where the ray `(origin, unit direction)` crosses `side`'s plane heading
/// into its brush; `None` heading out or along it.
fn plane_crossing(side: &BrushSide, (origin, direction): (DVec3, DVec3)) -> Option<f64> {
    let rate = side.normal.dot(direction);
    (rate < 0.0).then(|| (side.distance - side.normal.dot(origin)) / rate)
}

/// Where the ray crosses into `side`'s brush through `side`: no earlier
/// than [`FILL_TOLERANCE_M`] before the ray's `entry` into the excluded
/// `hull`, at a point within that tolerance of the hull, inside the side's
/// polygon. `None` when the ray heads out through the side or crosses it
/// elsewhere.
fn crossing(
    side: &BrushSide,
    (origin, direction): (DVec3, DVec3),
    (hull, entry): (&BrushVolume, f64),
) -> Option<f64> {
    let t = plane_crossing(side, (origin, direction))?;
    let point = origin + direction * t;
    let touches = t >= entry - FILL_TOLERANCE_M && outside_by(hull, point) <= FILL_TOLERANCE_M;
    (touches && polygon_holds(side, point)).then_some(t)
}

/// The surface a fill reads, facing a ray of unit `direction` from
/// `origin`: the lit face point's lighting attributes and position, so SH
/// and sdf light are evaluated on the kept surface, never inside the
/// excluded hull; the covering side's material at the fill point's UV.
pub(crate) fn fill_surface(
    tracer: &SceneTracer<'_>,
    volumes: &[BrushVolume],
    fill: &Fill,
    origin: Vec3,
    direction: Vec3,
) -> SurfacePoint {
    let side = &volumes[fill.brush as usize].sides[fill.side as usize];
    let point = origin.as_dvec3() + direction.as_dvec3() * f64::from(fill.distance);
    let mut surface = tracer.surface_at(&fill.lit, tracer.position_on(&fill.lit), direction);
    surface.uv = brush_side_texel_uv(point, side.normal, &side.tex_projection);
    surface.texture_index = fill.texture_index;
    surface
}

/// The pooled face point nearest a fill so far: its squared distance, the
/// hit on its triangle, and the candidate slot and side that pooled it.
struct Nearest {
    squared: f64,
    hit: SurfaceHit,
    slot: usize,
    side: usize,
}

/// Fold the point of `face` nearest `point` into `best`. A nearer point
/// replaces it, and an equally near one only from a face of smaller stable
/// id, so the result never depends on the order faces are visited or
/// numbered: ties go to the smallest stable face id, and within a face to
/// its first triangle in canonical fan order.
fn nearest_on_face(
    tracer: &SceneTracer<'_>,
    face: u32,
    point: DVec3,
    (slot, side): (usize, usize),
    best: &mut Option<Nearest>,
) {
    let geometry = &tracer.geometry().geometry;
    let range = tracer.geometry().face_index_ranges[face as usize];
    let start = range.index_offset as usize;
    let (triangles, _) =
        geometry.indices[start..start + range.index_count as usize].as_chunks::<3>();
    for &corners in triangles {
        let [a, b, c] =
            corners.map(|i| Vec3::from(geometry.vertices[i as usize].position).as_dvec3());
        let (nearest, barycentric) = closest_point_on_triangle(point, a, b, c);
        let squared = nearest.distance_squared(point);
        let replaces = best.as_ref().is_none_or(|best| {
            squared < best.squared
                || (squared == best.squared
                    && face != best.hit.face
                    && tracer.geometry().face_id(face as usize)
                        < tracer.geometry().face_id(best.hit.face as usize))
        });
        if replaces {
            *best = Some(Nearest {
                squared,
                hit: SurfaceHit {
                    distance: 0.0,
                    face,
                    triangle: corners,
                    barycentric: barycentric.map(|w| w as f32),
                },
                slot,
                side,
            });
        }
    }
}

/// The point of triangle `abc` nearest `p`, with its barycentrics
/// (Ericson, Real-Time Collision Detection §5.1.5).
fn closest_point_on_triangle(p: DVec3, a: DVec3, b: DVec3, c: DVec3) -> (DVec3, [f64; 3]) {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denom, vc * denom);
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

/// Whether `point`, on or near `side`'s plane, lies inside its convex
/// polygon within [`FILL_TOLERANCE_M`], whichever way it winds.
fn polygon_holds(side: &BrushSide, point: DVec3) -> bool {
    let vertices = &side.vertices;
    if vertices.len() < 3 {
        return false;
    }
    let centroid = vertices.iter().copied().sum::<DVec3>() / vertices.len() as f64;
    vertices.iter().enumerate().all(|(i, &a)| {
        let b = vertices[(i + 1) % vertices.len()];
        let edge = b - a;
        let mut inward = side.normal.cross(edge);
        let length = inward.length();
        if length < 1e-12 {
            return true;
        }
        inward /= length;
        if inward.dot(centroid - a) < 0.0 {
            inward = -inward;
        }
        inward.dot(point - a) >= -FILL_TOLERANCE_M
    })
}

/// The unit normal and plane distance of `face`, from its first
/// non-degenerate triangle.
fn face_plane(geometry: &GeometryResult, face: usize) -> Option<(DVec3, f64)> {
    let range = geometry.face_index_ranges[face];
    let start = range.index_offset as usize;
    let section = &geometry.geometry;
    section.indices[start..start + range.index_count as usize]
        .as_chunks::<3>()
        .0
        .iter()
        .find_map(|tri| {
            let [a, b, c] =
                tri.map(|i| Vec3::from(section.vertices[i as usize].position).as_dvec3());
            let normal = (b - a).cross(c - a).try_normalize()?;
            Some((normal, normal.dot(a)))
        })
}

#[cfg(test)]
#[path = "capture_fill_tie_tests.rs"]
mod tie_tests;
