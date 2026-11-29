// The re-trace test: which recorded rays an edit can reach, and re-evaluating the rest.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality) · §Ray traversal

use std::collections::HashSet;

use bvh::aabb::{Aabb, Bounded, IntersectsAabb};
use bvh::bounding_hierarchy::BHShape;
use bvh::bvh::Bvh;
use glam::Vec3;
use nalgebra::Point3;

use super::record::{RayRecord, TriangleBox};
use super::resolve::{Resolution, TriangleResolver};
use crate::geometry::StableTriangleId;
use crate::ray_traversal::{TraceRay, box_pad, pad_box};
use crate::sh_bake::{Hit, RaytracingCtx, lifted_origin, rehit};

/// Why a ray re-traces instead of re-evaluating its record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum RetraceReason {
    /// Its sample is new: a patch whose face geometry or cell the baseline
    /// lacks, or a probe at a position the baseline lacks.
    NewSample,
    /// Its probe was invalid in the baseline and traced nothing.
    ValidityChanged,
    /// No current triangle folds to its record: the hit triangle is gone.
    TriangleGone,
    /// Several current triangles fold to its record.
    Ambiguous,
    /// Its record resolves to a triangle the baseline lacks: a truncated id
    /// that a new triangle happens to share.
    ResolvedToChanged,
    /// The resolved triangle no longer accepts the ray.
    NotRehit,
    /// Its segment, from the lifted origin to the recorded hit (to infinity
    /// for a miss), meets the padded box of a changed triangle.
    Crossing,
}

impl RetraceReason {
    pub(crate) const ALL: [Self; 7] = [
        Self::NewSample,
        Self::ValidityChanged,
        Self::TriangleGone,
        Self::Ambiguous,
        Self::ResolvedToChanged,
        Self::NotRehit,
        Self::Crossing,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::NewSample => "new or changed sample",
            Self::ValidityChanged => "probe validity changed",
            Self::TriangleGone => "recorded triangle gone",
            Self::Ambiguous => "truncated id ambiguous",
            Self::ResolvedToChanged => "resolved to a changed triangle",
            Self::NotRehit => "resolved triangle not re-hit",
            Self::Crossing => "segment crosses changed geometry",
        }
    }
}

/// The triangles an edit changed: every triangle of the baseline or the
/// current geometry whose [`StableTriangleId`] the other lacks, each box
/// padded as the bake tree pads its boxes. A triangle that keeps its id
/// keeps its corners in canonical order, so the set difference is the whole
/// change.
pub(crate) struct ChangedTriangles {
    boxes: Vec<PaddedBox>,
    bvh: Bvh<f32, 3>,
    /// Index-buffer offsets of the current triangles the baseline lacks,
    /// ascending.
    added: Vec<u32>,
    removed: usize,
    pad: f32,
    /// The union of every changed triangle's padded box.
    region: Option<Aabb<f32, 3>>,
}

impl ChangedTriangles {
    /// The change from `baseline` to `current`. The pad is the bake tree's
    /// (τ plus one `f32` ulp of the extent, `ray_traversal::box_pad`), at the
    /// larger of the two geometries' extents.
    pub(crate) fn between(baseline: &[TriangleBox], current: &[TriangleBox], extent: f32) -> Self {
        let old: HashSet<StableTriangleId> = baseline.iter().map(|t| t.id).collect();
        let new: HashSet<StableTriangleId> = current.iter().map(|t| t.id).collect();
        let pad = box_pad(extent);
        let removed: Vec<&TriangleBox> = baseline.iter().filter(|t| !new.contains(&t.id)).collect();
        let added: Vec<&TriangleBox> = current.iter().filter(|t| !old.contains(&t.id)).collect();
        let mut boxes: Vec<PaddedBox> = removed
            .iter()
            .chain(&added)
            .map(|t| {
                let (min, max) = pad_box(t.min, t.max, pad);
                PaddedBox {
                    min,
                    max,
                    node_index: 0,
                }
            })
            .collect();
        let bvh = Bvh::build(&mut boxes);
        let region = boxes.iter().map(Bounded::aabb).reduce(|a, b| a.join(&b));
        Self {
            boxes,
            bvh,
            added: {
                let mut offsets: Vec<u32> = added.iter().map(|t| t.offset).collect();
                offsets.sort_unstable();
                offsets
            },
            removed: removed.len(),
            pad,
            region,
        }
    }

    pub(crate) fn added(&self) -> usize {
        self.added.len()
    }

    pub(crate) fn removed(&self) -> usize {
        self.removed
    }

    pub(crate) fn pad(&self) -> f32 {
        self.pad
    }

    /// Whether the current triangle at index-buffer offset `triangle` is one
    /// the baseline lacks.
    pub(crate) fn is_added(&self, triangle: u32) -> bool {
        self.added.binary_search(&triangle).is_ok()
    }

    /// Whether the traced ray from `origin` (already lifted) along `dir`
    /// meets, at or before `bound`, the one box around every changed
    /// triangle: the coarse edit box research's crossing count used, for
    /// comparison with [`Self::crosses`]. False when nothing changed.
    pub(crate) fn crosses_region(&self, origin: Vec3, dir: Vec3, bound: f32) -> bool {
        self.region.as_ref().is_some_and(|region| {
            TraceRay::new(origin, dir)
                .query(bound)
                .intersects_aabb(region)
        })
    }

    /// Whether the traced ray from `origin` (already lifted) along `dir`
    /// can meet a changed triangle at or before `bound`: the traversal's own
    /// box query, bounded there, accepts a changed triangle's padded box.
    /// The query keeps every box a hit at `bound` or nearer lies in, tied
    /// hits included, so a ray this rejects keeps its recorded answer.
    pub(crate) fn crosses(&self, origin: Vec3, dir: Vec3, bound: f32) -> bool {
        if self.boxes.is_empty() {
            return false;
        }
        let query = TraceRay::new(origin, dir).query(bound);
        !self.bvh.traverse(&query, &self.boxes).is_empty()
    }
}

/// A recorded ray's answer re-evaluated in the current geometry, before the
/// crossing test: the hit the record names, re-intersected, or why it
/// cannot be. `origin` and `dir` are the ray as enumerated (before the lift).
pub(crate) fn reevaluate(
    ctx: &RaytracingCtx<'_>,
    resolver: &TriangleResolver,
    changed: &ChangedTriangles,
    record: RayRecord,
    origin: Vec3,
    dir: Vec3,
) -> Result<Option<Hit>, RetraceReason> {
    match resolver.resolve(record) {
        Resolution::Miss => Ok(None),
        Resolution::Gone => Err(RetraceReason::TriangleGone),
        Resolution::Ambiguous => Err(RetraceReason::Ambiguous),
        Resolution::Triangle(triangle) => {
            if changed.is_added(triangle) {
                return Err(RetraceReason::ResolvedToChanged);
            }
            rehit(ctx, origin, dir, triangle)
                .map(Some)
                .ok_or(RetraceReason::NotRehit)
        }
    }
}

/// Whether `answer`, re-evaluated for the ray from `origin` along `dir`,
/// crosses changed geometry on its way: the segment to the hit, or to
/// infinity for a miss.
pub(crate) fn crosses_changed(
    changed: &ChangedTriangles,
    answer: Option<&Hit>,
    origin: Vec3,
    dir: Vec3,
) -> bool {
    let bound = answer.map_or(f32::INFINITY, |hit| hit.distance);
    changed.crosses(lifted_origin(origin, dir), dir, bound)
}

/// The whole verdict for one recorded ray: its re-evaluated answer, or why
/// it re-traces. The measurement driver runs its two halves apart to time
/// them; this is their composition.
#[cfg(test)]
pub(crate) fn judge(
    ctx: &RaytracingCtx<'_>,
    resolver: &TriangleResolver,
    changed: &ChangedTriangles,
    record: RayRecord,
    origin: Vec3,
    dir: Vec3,
) -> Result<Option<Hit>, RetraceReason> {
    let answer = reevaluate(ctx, resolver, changed, record, origin, dir)?;
    if crosses_changed(changed, answer.as_ref(), origin, dir) {
        return Err(RetraceReason::Crossing);
    }
    Ok(answer)
}

/// A changed triangle's padded box, as a shape the box tree holds.
struct PaddedBox {
    min: [f32; 3],
    max: [f32; 3],
    node_index: usize,
}

impl Bounded<f32, 3> for PaddedBox {
    fn aabb(&self) -> Aabb<f32, 3> {
        Aabb::with_bounds(
            Point3::new(self.min[0], self.min[1], self.min[2]),
            Point3::new(self.max[0], self.max[1], self.max[2]),
        )
    }
}

impl BHShape<f32, 3> for PaddedBox {
    fn set_bh_node_index(&mut self, index: usize) {
        self.node_index = index;
    }

    fn bh_node_index(&self) -> usize {
        self.node_index
    }
}
