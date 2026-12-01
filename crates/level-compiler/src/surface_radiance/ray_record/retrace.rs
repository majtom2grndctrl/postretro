// The re-trace test: which recorded rays an edit can reach, and why a ray traces fresh.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality) · §Ray traversal

use glam::Vec3;

use super::record::RayRecord;
use super::resolve::{TriangleResolver, reevaluate};
pub(crate) use crate::reach_geometry::ChangedTriangles;
use crate::sh_bake::{Hit, RaytracingCtx, lifted_origin};

/// Why a ray traces fresh instead of re-evaluating its record. The first
/// three are the edit's re-trace set; the rest are rays the baseline holds
/// no usable record for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum RetraceReason {
    /// Its sample is new or changed: a patch on geometry the baseline
    /// lacks, or a probe the baseline did not hold at this spacing.
    NewSample,
    /// Its probe was invalid in the baseline and traced nothing.
    ValidityChanged,
    /// Its recorded segment, from the lifted origin to the recorded hit (to
    /// infinity for a miss), meets the padded box of a changed triangle, old
    /// or new.
    Crossing,
    /// The baseline traced no such ray: no baseline, a past-ceiling
    /// baseline, a baseline whose later bounces were zero, or a chunk it
    /// never wrote.
    Unrecorded,
    /// Its chunk was evicted by a cache sweep while the map referenced it.
    Evicted,
    /// Its chunk was missing, torn, or disagreed with its reference, or
    /// held another key width or ray count than this build's rays.
    ChunkLost,
    /// The edit's changed set passed the dense-change threshold, so the
    /// build traced every ray whole, as cold, rather than judge records.
    DenseChange,
}

impl RetraceReason {
    pub(crate) const ALL: [Self; 7] = [
        Self::NewSample,
        Self::ValidityChanged,
        Self::Crossing,
        Self::Unrecorded,
        Self::Evicted,
        Self::ChunkLost,
        Self::DenseChange,
    ];

    /// Whether the ray belongs to the edit's re-trace set: the work the
    /// edit itself cost. A dense edit's whole trace is its cost, so its
    /// rays read whole there.
    pub(crate) fn in_retrace_set(self) -> bool {
        matches!(
            self,
            Self::NewSample | Self::ValidityChanged | Self::Crossing | Self::DenseChange
        )
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::NewSample => "new or changed samples",
            Self::ValidityChanged => "probe validity changed",
            Self::Crossing => "segment crosses changed geometry",
            Self::Unrecorded => "no baseline record",
            Self::Evicted => "evicted chunks",
            Self::ChunkLost => "missing or corrupt chunks",
            Self::DenseChange => "the dense-change threshold",
        }
    }
}

/// The verdict for one recorded ray: its answer re-evaluated in the current
/// geometry, or [`RetraceReason::Crossing`] when the edit can reach it.
/// `origin` and `dir` are the ray as enumerated (before the lift). A record
/// that resolves to no accepting triangle names a removed one, which its
/// recorded segment ends on, so it crosses changed geometry too.
pub(crate) fn judge(
    ctx: &RaytracingCtx<'_>,
    resolver: &TriangleResolver,
    changed: &ChangedTriangles,
    record: RayRecord,
    origin: Vec3,
    dir: Vec3,
) -> Result<Option<Hit>, RetraceReason> {
    let answer =
        reevaluate(ctx, resolver, record, origin, dir).map_err(|_| RetraceReason::Crossing)?;
    let bound = answer.as_ref().map_or(f32::INFINITY, |hit| hit.distance);
    if changed.crosses(lifted_origin(origin, dir), dir, bound) {
        return Err(RetraceReason::Crossing);
    }
    Ok(answer)
}
