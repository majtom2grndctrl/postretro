// The re-trace test: which recorded rays an edit can reach, and re-evaluating the rest.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality) · §Ray traversal

use glam::Vec3;

use super::record::RayRecord;
pub(crate) use crate::reach_geometry::ChangedTriangles;
use super::resolve::{Resolution, TriangleResolver};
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

