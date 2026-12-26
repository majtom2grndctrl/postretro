// One mover posed at one pose as solid geometry: its brushes'
// half-spaces, and its sides cut where its other brushes cover them, met
// through the static tracer's own hit test with τ. Every posed trace of the
// channel meets a pose here: the bounce half's gather rays, the direct
// half's shadow segments and the bounce half's patch-direct segments.
// See: context/lib/build_pipeline.md §Compiler pipeline step 12 (Mover probe channel)

use std::sync::Arc;

use glam::{DVec3, Vec3};
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::mover_probe_channel::{Knot, effective_knots};
use postretro_level_format::texture_names::TextureNamesSection;

use crate::geometry::{
    FaceIdAssigner, FaceIndexRange, GeometryResult, SourceSideDigest, canonical_rotation,
    face_content_digest, narrow,
};
use crate::lightmap_bake::RAY_EPSILON;
use crate::map_data::MapKinematicMover;
use crate::mover_light_gate::{BOX_SLACK_M, MoverPoses, Pose, fold_pose_brushes};
use crate::mover_pose::PosedBrush;
use crate::partition::Aabb;
use crate::ray_traversal::{AtSky, ShadowSegment, TraceRay, triangle_points};

/// Where a ray first meets the pose.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PosedHit {
    /// Distance from the ray's lifted origin, as the static tracer measures
    /// its own hits.
    pub(crate) distance: f32,
    pub(crate) point: Vec3,
    /// The posed triangle hit, as its index-buffer offset in the solid's
    /// geometry; `None` when the lifted origin lies inside a posed brush,
    /// which reads black at distance 0.
    pub(crate) triangle: Option<u32>,
}

/// One posed side's triangles and their bounds for the ray prefilter.
struct PosedFace {
    bounds: Aabb,
    /// Index-buffer offsets of its triangles' first indices.
    first: u32,
    end: u32,
}

/// The posed mover as the static tracer would see it placed: its brushes as
/// half-spaces, for origins inside them, and its sides as a small geometry
/// of their own. The static scene's BVH is never rebuilt; a posed trace is
/// the static one plus this solid's answer, through the same hit test.
pub(crate) struct PosedSolid {
    pose: Pose,
    faces: Vec<PosedFace>,
    geometry: GeometryResult,
}

impl PosedSolid {
    /// `mover` at `pose`, one of its analysed poses, both of the movers that
    /// block light. Texture indices
    /// resolve against `texture_names` read-only: the geometry stage already
    /// appended every mover-only name, so nothing here can add one.
    pub(crate) fn new(
        mover: &MapKinematicMover,
        pose: &Pose,
        texture_names: &TextureNamesSection,
    ) -> Self {
        let pose = pose.clone();
        // `Pose` keeps the valid-bounds brushes in authored order.
        let authored: Vec<_> = mover
            .brush_volumes
            .iter()
            .filter(|brush| brush.aabb.is_valid())
            .collect();
        debug_assert_eq!(authored.len(), pose.brushes.len());
        let mut section = GeometrySection {
            vertices: Vec::new(),
            indices: Vec::new(),
            faces: Vec::new(),
        };
        let mut face_index_ranges = Vec::new();
        let mut face_ids = Vec::new();
        let mut assigner = FaceIdAssigner::default();
        for (index, (brush, posed)) in authored.iter().zip(&pose.brushes).enumerate() {
            let offset = posed.bounds.min - brush.aabb.min;
            for side in &brush.sides {
                if side.vertices.len() < 3 {
                    continue;
                }
                // The parts of the side no other brush of the mover covers,
                // as a static brush's faces are cut where brushes meet.
                let posed_side: Vec<DVec3> = side.vertices.iter().map(|v| *v + offset).collect();
                let source_side = SourceSideDigest::of_polygon(&posed_side);
                let mut pieces = vec![posed_side];
                for (other, covering) in pose.brushes.iter().enumerate() {
                    if other != index {
                        pieces = pieces
                            .into_iter()
                            .flat_map(|piece| subtract_brush(piece, side.normal, covering))
                            .collect();
                    }
                }
                let corners = push_side(
                    &mut section,
                    &mut face_index_ranges,
                    &pieces,
                    side.normal,
                    texture_index(texture_names, &side.texture),
                );
                face_ids.push(assigner.assign(face_content_digest(
                    source_side,
                    &corners,
                    &side.texture,
                )));
            }
        }
        let geometry = GeometryResult {
            geometry: section,
            texture_names: TextureNamesSection { names: Vec::new() },
            face_index_ranges,
            face_ids,
            // A see-through brush of the mover blocks no light, so none is posed.
            see_through: Vec::new(),
            sky: Default::default(),
        };
        let faces = face_bounds(&geometry);
        Self {
            pose,
            faces,
            geometry,
        }
    }

    pub(crate) fn pose(&self) -> &Pose {
        &self.pose
    }

    pub(crate) fn bounds(&self) -> &Aabb {
        &self.pose.bounds
    }

    /// The posed sides as geometry: what the bounce half's patches cover.
    pub(crate) fn geometry(&self) -> &GeometryResult {
        &self.geometry
    }

    /// Whether `point` lies inside a posed brush or on its surface, by the
    /// brushes' half-spaces alone, with no contact band: a ray lifted to
    /// there starts in solid. Every posed trace reads this one rule at its
    /// lifted origin.
    pub(crate) fn contains(&self, point: Vec3) -> bool {
        self.contains_by(point, 0.0)
    }

    /// Whether `point` lies inside one posed brush by at least `inset`
    /// metres on every one of that brush's planes: [`Self::contains`]'s
    /// half-space test with each plane moved `inset` inward. An inset of 0
    /// is the inside-brush rule itself.
    pub(crate) fn contains_by(&self, point: Vec3, inset: f64) -> bool {
        self.pose.contains_by(point.as_dvec3(), inset)
    }

    /// Whether the pose encloses the probe at `probe`: [`Self::contains_by`]
    /// at [`enclosure_inset`], so every lifted gather ray from the probe
    /// starts in solid and its depth is the dark tile. A terminus that
    /// encloses a probe stores no value state for it and reads the base; a
    /// mid pose stores the dark state its own trace gives (zero bounce, its
    /// traced q), except the first and last read pose of a run of enclosing
    /// poses, which store the adjoining clear pose's value
    /// ([`super::edge_copy`]). A probe on a face or less than the inset
    /// inside it is not enclosed: its rays keep the per-ray rule, and those
    /// whose lift escapes read past the face.
    ///
    /// The inset holds inside one brush. Where the mover's brushes touch, a
    /// probe within the inset of the seam is not enclosed even though each
    /// lifted ray may land in one brush or the other; it keeps the per-ray
    /// rule. So enclosure always implies every lifted ray starts in solid.
    pub(crate) fn encloses(&self, probe: Vec3) -> bool {
        self.pose.encloses(probe)
    }

    /// Whether the unbounded ray from `origin` along `dir` can come near
    /// the pose's bounds: a gather ray that cannot never meets the pose.
    pub(crate) fn may_meet_ray(&self, origin: Vec3, dir: Vec3) -> bool {
        let lifted = origin + dir * RAY_EPSILON;
        ray_may_touch_box(
            lifted.as_dvec3(),
            dir.as_dvec3(),
            f64::INFINITY,
            &self.pose.bounds,
        )
    }

    /// The pose's nearest hit along `dir` from `origin`, nearer than
    /// `nearest` (the static tracer's hit there, or infinity), as the static
    /// tracer finds its own: the origin lifted by [`RAY_EPSILON`], then the
    /// watertight hit test with τ over each posed side's triangles past
    /// `RAY_EPSILON`. A lifted origin inside a posed brush hits at distance 0
    /// and reads black: the inside-brush rule. A posed face flush with a
    /// static one ties and leaves the static hit.
    ///
    /// Of posed hits at exactly the same `f32` distance, the smaller stable
    /// triangle id wins, as in the static tracer, so the answer depends on
    /// neither face nor side order. Once a hit is kept, face boxes and
    /// triangles are tested up to the next `f32` past its distance, not to
    /// the distance itself: a tie can cross in `f64` just past the kept
    /// distance and still round to it.
    pub(crate) fn nearest_hit(&self, origin: Vec3, dir: Vec3, nearest: f32) -> Option<PosedHit> {
        let lifted = origin + dir * RAY_EPSILON;
        let (o, d) = (lifted.as_dvec3(), dir.as_dvec3());
        let reach = f64::from(nearest);
        if !ray_may_touch_box(o, d, reach, &self.pose.bounds) {
            return None;
        }
        if self.contains(lifted) {
            return Some(PosedHit {
                distance: 0.0,
                point: lifted,
                triangle: None,
            });
        }
        let ray = TraceRay::new(lifted, dir);
        let mut best: Option<(f32, u32)> = None;
        // Every crossing that rounds to the kept distance or nearer lies
        // before the next `f32` up; never past `nearest`, which stays strict.
        let bound = |best: Option<(f32, u32)>| best.map_or(nearest, |(kept, _)| kept.next_up());
        for face in &self.faces {
            if !ray_may_touch_box(o, d, f64::from(bound(best)), &face.bounds) {
                continue;
            }
            for triangle in (face.first..face.end).step_by(3) {
                let points = triangle_points(&self.geometry, triangle as usize);
                let Some(hit) = ray.hit(points, RAY_EPSILON, bound(best)) else {
                    continue;
                };
                let distance = hit.t as f32;
                let keeps = distance < nearest
                    && best.is_none_or(|(kept, holder)| {
                        distance < kept
                            || (distance == kept
                                && self.geometry.triangle_id(triangle)
                                    < self.geometry.triangle_id(holder))
                    });
                if keeps {
                    best = Some((distance, triangle));
                }
            }
        }
        best.map(|(distance, triangle)| PosedHit {
            distance,
            point: lifted + dir * distance,
            triangle: Some(triangle),
        })
    }

    /// Whether the shadow segment `from → to` meets the pose, as the static
    /// tracer's [`crate::ray_traversal::segment_clear`] meets the same
    /// brushes placed statically: [`ShadowSegment`] over the posed sides'
    /// triangles, so the same lift, far bound, hit test, τ and grazing-ray
    /// rule. A segment whose lifted start lies inside a posed brush starts
    /// in solid and is blocked: the inside-brush rule, as
    /// [`Self::nearest_hit`] reads such a ray at distance 0. The sky a sun's
    /// segment ends at is `world`'s, the static world the pose stands in: a
    /// mover shows none. A segment with that sky in its lift meets no pose.
    pub(crate) fn segment_blocked(
        &self,
        world: &GeometryResult,
        from: Vec3,
        to: Vec3,
        at_sky: AtSky,
    ) -> bool {
        let Some(segment) = ShadowSegment::traced(world, from, to, at_sky) else {
            return false;
        };
        let ray = segment.ray();
        let (o, d) = (ray.origin().as_dvec3(), ray.direction().as_dvec3());
        let reach = f64::from(segment.max_distance());
        if !ray_may_touch_box(o, d, reach, &self.pose.bounds) {
            return false;
        }
        if self.pose.contains_by(o, 0.0) {
            return true;
        }
        self.faces.iter().any(|face| {
            ray_may_touch_box(o, d, reach, &face.bounds)
                && (face.first..face.end).step_by(3).any(|triangle| {
                    segment.meets(triangle_points(&self.geometry, triangle as usize))
                })
        })
    }

    /// Fold what the pose occludes with: its bounds, each brush's bounds and
    /// planes (the inside test), and its sides' triangles (the hit test).
    /// Texture indices are not folded: they shade, never occlude.
    ///
    /// Order-free: the brushes fold as sets ([`fold_pose_brushes`]), since
    /// the inside test reads a brush's planes and the pose's brushes as
    /// sets; each side folds its stable id with its
    /// triangles' corners, in stable-id order ([`Self::faces_in_stable_order`]),
    /// since every posed hit breaks its ties by stable id. So writing a
    /// mover's sides or brushes in another order keeps the key wherever it
    /// keeps the posed geometry. Brushes that overlap cut each other's sides
    /// in brush order; the cut pieces fold as they are, so a reorder that
    /// moves a cut re-keys.
    pub(crate) fn fold_key(&self, hasher: &mut blake3::Hasher) {
        fold_pose_brushes(hasher, &self.pose);
        let geometry = &self.geometry;
        let faces = self.faces_in_stable_order();
        hasher.update(&(faces.len() as u64).to_le_bytes());
        for face in faces {
            let id = geometry.face_id(face);
            hasher.update(&id.geometry.to_le_bytes());
            hasher.update(&id.variant.to_le_bytes());
            let range = geometry.face_index_ranges[face];
            hasher.update(&range.index_count.to_le_bytes());
            let first = range.index_offset as usize;
            for &index in &geometry.geometry.indices[first..first + range.index_count as usize] {
                for component in geometry.geometry.vertices[index as usize].position {
                    hasher.update(&component.to_bits().to_le_bytes());
                }
            }
        }
    }

    /// The posed sides' face indices in stable-id order: the order every
    /// key over the pose's sides folds them in. Ids are distinct within one
    /// solid ([`FaceIdAssigner`] numbers equal content apart).
    pub(crate) fn faces_in_stable_order(&self) -> Vec<usize> {
        let geometry = &self.geometry;
        let mut faces: Vec<usize> = (0..geometry.face_index_ranges.len()).collect();
        faces.sort_unstable_by_key(|&face| geometry.face_id(face));
        faces
    }

    /// Heap bytes the solid's geometry and face bounds hold.
    pub(crate) fn heap_bytes(&self) -> u64 {
        let geometry = &self.geometry.geometry;
        (geometry.vertices.capacity() * size_of::<Vertex>()
            + geometry.indices.capacity() * size_of::<u32>()
            + geometry.faces.capacity() * size_of::<FaceMeta>()
            + self.geometry.face_index_ranges.capacity() * size_of::<FaceIndexRange>()
            + self.faces.capacity() * size_of::<PosedFace>()) as u64
    }
}

/// One analysed mover's solids, one per pose in path order: the first and
/// last are its termini.
pub(crate) struct PosedMover {
    pub(crate) mover_id: u32,
    pub(crate) solids: Vec<Arc<PosedSolid>>,
    /// The knots compose reads: each pose's travel fraction
    /// ([`crate::mover_light_gate::AnalysedMover::knots`]) through the
    /// mover's author ramp, poses the ramp squeezes out left out
    /// ([`effective_knots`]).
    pub(crate) read_knots: Vec<Knot>,
}

/// Every analysed mover posed at each of its poses as solids, ascending by
/// id: each pose built once and shared by every trace that meets it.
pub(crate) struct PosedMovers(Vec<PosedMover>);

impl PosedMovers {
    /// Each of `poses`' analysed movers, from its map mover's sides. An
    /// analysed mover with no map mover is an error.
    pub(crate) fn resolve(
        poses: &MoverPoses,
        movers: &[MapKinematicMover],
        texture_names: &TextureNamesSection,
    ) -> anyhow::Result<Self> {
        poses
            .analysed
            .iter()
            .map(|analysed| {
                let mover = movers
                    .iter()
                    .find(|mover| mover.mover_id == analysed.mover_id)
                    .ok_or_else(|| {
                        anyhow::anyhow!("analysed mover #{} is not a map mover", analysed.mover_id)
                    })?;
                Ok(PosedMover {
                    mover_id: analysed.mover_id,
                    solids: analysed
                        .poses
                        .iter()
                        .map(|pose| Arc::new(PosedSolid::new(mover, pose, texture_names)))
                        .collect(),
                    read_knots: effective_knots(
                        &analysed.knots,
                        mover.light_ramp_start,
                        mover.light_ramp_end,
                    ),
                })
            })
            .collect::<anyhow::Result<_>>()
            .map(Self)
    }

    pub(crate) fn movers(&self) -> &[PosedMover] {
        &self.0
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Heap bytes every posed mover holds: each solid with its `Arc`, its
    /// own copy of the pose and its geometry, and the mover's slots and
    /// read knots.
    pub(crate) fn heap_bytes(&self) -> u64 {
        let solid = |solid: &Arc<PosedSolid>| {
            (size_of::<PosedSolid>() + 2 * size_of::<usize>()) as u64
                + solid.pose().brush_heap_bytes()
                + solid.heap_bytes()
        };
        (self.0.capacity() * size_of::<PosedMover>()) as u64
            + self
                .0
                .iter()
                .map(|mover| {
                    (mover.solids.capacity() * size_of::<Arc<PosedSolid>>()
                        + mover.read_knots.capacity() * size_of::<Knot>())
                        as u64
                        + mover.solids.iter().map(solid).sum::<u64>()
                })
                .sum::<u64>()
    }
}

/// How deep inside one posed brush a probe must lie for the pose to enclose
/// it ([`PosedSolid::encloses`]): the gather's lift, [`RAY_EPSILON`] along
/// each ray's unit direction, plus the `f32` rounding of that lifted origin
/// at the probe's magnitude. Each component of `origin + dir · lift` rounds
/// by at most half an ulp, under `|x| · 2⁻²⁴`; the allowance takes twice
/// that on all three axes. So a probe this deep has every lifted gather ray
/// inside the brush, toward the nearest face included. The direct half's
/// segments lift twice, along the light's direction and then the segment's,
/// up to two lifts in all. An enclosed terminus traces none (it keeps
/// q = 255); an enclosed mid pose traces, and a segment whose second lift
/// escapes the brush may count clear.
pub(crate) fn enclosure_inset(probe: Vec3) -> f64 {
    let lift = f64::from(RAY_EPSILON);
    let magnitude = f64::from(probe.abs().max_element()) + lift;
    lift + 3.0_f64.sqrt() * magnitude * f64::from(f32::EPSILON)
}

/// Each posed side's triangle range, bounds and brush, in face order.
fn face_bounds(geometry: &GeometryResult) -> Vec<PosedFace> {
    geometry
        .face_index_ranges
        .iter()
        .map(|range| {
            let (first, end) = (range.index_offset, range.index_offset + range.index_count);
            let mut bounds = Aabb {
                min: DVec3::splat(f64::INFINITY),
                max: DVec3::splat(f64::NEG_INFINITY),
            };
            for &index in &geometry.geometry.indices[first as usize..end as usize] {
                let point = Vec3::from(geometry.geometry.vertices[index as usize].position);
                bounds.min = bounds.min.min(point.as_dvec3());
                bounds.max = bounds.max.max(point.as_dvec3());
            }
            PosedFace { bounds, first, end }
        })
        .filter(|face| face.first < face.end)
        .collect()
}

/// Slab test of the ray `o + t·d`, `0 ≤ t ≤ max`, against `bounds` grown by
/// the gate's box slack, which exceeds τ, so a triangle hit the tolerance
/// accepts is never cut.
fn ray_may_touch_box(o: DVec3, d: DVec3, max: f64, bounds: &Aabb) -> bool {
    let slack = DVec3::splat(BOX_SLACK_M);
    let (min_b, max_b) = (bounds.min - slack, bounds.max + slack);
    let (mut enter, mut exit) = (0.0_f64, max);
    for axis in 0..3 {
        if d[axis] == 0.0 {
            if o[axis] < min_b[axis] || o[axis] > max_b[axis] {
                return false;
            }
            continue;
        }
        let near = (min_b[axis] - o[axis]) / d[axis];
        let far = (max_b[axis] - o[axis]) / d[axis];
        enter = enter.max(near.min(far));
        exit = exit.min(near.max(far));
        if enter > exit {
            return false;
        }
    }
    true
}

fn texture_index(names: &TextureNamesSection, texture: &str) -> u32 {
    names
        .names
        .iter()
        .position(|name| name == texture)
        .map_or(u32::MAX, |index| index as u32)
}

/// How far a polygon vertex may sit off a covering brush's plane and still
/// lie on it.
const CUT_EPSILON_M: f64 = 1.0e-4;

/// The parts of convex `polygon` (front normal `normal`) outside convex
/// `brush`, as convex pieces: each plane of the brush splits off the part in
/// front of it, and the remainder inside every plane is dropped. A polygon
/// lying on a brush face that faces it is covered; one on a face turned its
/// own way is not.
fn subtract_brush(polygon: Vec<DVec3>, normal: DVec3, brush: &PosedBrush) -> Vec<Vec<DVec3>> {
    let mut inside = polygon;
    let mut pieces = Vec::new();
    for &(plane, distance) in &brush.planes {
        if inside
            .iter()
            .all(|v| (plane.dot(*v) - distance).abs() <= CUT_EPSILON_M)
        {
            if plane.dot(normal) > 0.0 {
                pieces.push(inside);
                return pieces;
            }
            continue;
        }
        let (front, back) =
            crate::geometry_utils::split_polygon(&inside, plane, distance, CUT_EPSILON_M);
        pieces.extend(front);
        match back {
            Some(back) => inside = back,
            None => return pieces,
        }
    }
    pieces
}

/// Append one posed side's surviving pieces as one face of fans, each wound
/// so its Newell normal is the side's outward normal: a ray from outside
/// reads the patch's front. A side every other brush covers has no
/// triangles, so no patch. Each piece's corners are emitted at `f32` in
/// canonical order and fanned from the first. Returns the face's corners as
/// its stable identity reads them: those emitted corners, pieces in
/// emission order.
fn push_side(
    section: &mut GeometrySection,
    ranges: &mut Vec<FaceIndexRange>,
    pieces: &[Vec<DVec3>],
    outward: DVec3,
    texture_index: u32,
) -> Vec<[f32; 3]> {
    let mut identity_corners = Vec::new();
    let index_offset = section.indices.len() as u32;
    let normal = outward.as_vec3().to_array();
    for piece in pieces {
        let mut points = piece.clone();
        let newell: DVec3 = (1..points.len() - 1)
            .map(|i| (points[i] - points[0]).cross(points[i + 1] - points[0]))
            .sum();
        if newell.dot(outward) < 0.0 {
            points.reverse();
        }
        let narrowed: Vec<[f32; 3]> = points.iter().copied().map(narrow).collect();
        let start = canonical_rotation(&narrowed);
        let canonical: Vec<[f32; 3]> = (0..narrowed.len())
            .map(|k| narrowed[(start + k) % narrowed.len()])
            .collect();
        identity_corners.extend_from_slice(&canonical);
        // Fanned from the canonical first corner, as extraction fans a
        // static face, so a fan ordinal names the same triangle whatever the
        // side's corner order.
        let base = section.vertices.len() as u32;
        for &position in &canonical {
            section.vertices.push(Vertex::new(
                position,
                [0.0, 0.0],
                normal,
                [1.0, 0.0, 0.0],
                true,
                [0.0, 0.0],
                0,
            ));
        }
        for i in 1..points.len() as u32 - 1 {
            section.indices.extend([base, base + i, base + i + 1]);
        }
    }
    ranges.push(FaceIndexRange {
        index_offset,
        index_count: section.indices.len() as u32 - index_offset,
    });
    section.faces.push(FaceMeta {
        leaf_index: 0,
        texture_index,
    });
    identity_corners
}

/// A convex brush bounded by `planes` (outward normal, distance), with the
/// sides a parsed brush carries: each plane's polygon clipped by the rest.
#[cfg(test)]
pub(crate) fn brush_with_sides(planes: &[(DVec3, f64)]) -> crate::map_data::BrushVolume {
    use crate::geometry_utils::{clip_winding_to_half_spaces, make_base_winding};
    use crate::map_data::{BrushPlane, BrushSide, BrushVolume, TextureProjection};

    let mut aabb = Aabb::empty();
    let sides: Vec<BrushSide> = planes
        .iter()
        .enumerate()
        .filter_map(|(index, &(normal, distance))| {
            let others: Vec<(DVec3, f64)> = planes
                .iter()
                .enumerate()
                .filter(|&(other, _)| other != index)
                .map(|(_, &(n, d))| (-n, -d))
                .collect();
            let vertices =
                clip_winding_to_half_spaces(make_base_winding(normal, distance), &others, 1.0e-9)?;
            Some(BrushSide {
                vertices,
                normal,
                distance,
                texture: String::new(),
                tex_projection: TextureProjection::default(),
            })
        })
        .collect();
    for vertex in sides.iter().flat_map(|side| &side.vertices) {
        aabb.expand_point(*vertex);
    }
    BrushVolume {
        planes: planes
            .iter()
            .map(|&(normal, distance)| BrushPlane { normal, distance })
            .collect(),
        sides,
        aabb,
    }
}

/// An axis-aligned box brush, sides included.
#[cfg(test)]
pub(crate) fn box_brush(min: DVec3, max: DVec3) -> crate::map_data::BrushVolume {
    brush_with_sides(&[
        (DVec3::X, max.x),
        (DVec3::NEG_X, -min.x),
        (DVec3::Y, max.y),
        (DVec3::NEG_Y, -min.y),
        (DVec3::Z, max.z),
        (DVec3::NEG_Z, -min.z),
    ])
}
