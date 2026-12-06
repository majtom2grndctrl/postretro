// What the SH base stage hands on: id 34, its depth tiles, and the mover bounce outcome.
// See: context/lib/build_pipeline.md §Compiler pipeline

use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use super::super::layer_diff::PatchDirectLocality;
use super::super::ray_record::RayRecordLocality;
#[cfg(test)]
use crate::mover_probe_channel::MoverBounceStates;
#[cfg(test)]
use crate::mover_probe_channel::PosedBounce;
use crate::mover_probe_channel::{
    BounceBlocks, MoverBounceBake, MoverBounceRefusal, MoverBounceRequest, MoverPoseBounces,
    PoseLookup, SkipCounts,
};
use crate::sh_bake::ProbeDepthTiles;

/// What the SH base stage hands on: id 34 and, from the same gather, the
/// probe depth tiles (id 59).
#[derive(Debug, PartialEq)]
pub(crate) struct ShBase {
    pub(crate) section: OctahedralShVolumeSection,
    pub(crate) depth_tiles: ProbeDepthTiles,
}

/// What the mover probe channel's bounce bake hands on beside id 34.
#[derive(Default)]
pub(crate) struct MoverBounceOutcome {
    /// Id 57's bounce and depth blocks, every mover finished into them.
    pub(crate) blocks: BounceBlocks,
    /// Each finished mover with mid poses and what its skips kept.
    pub(crate) skips: Vec<(u32, SkipCounts)>,
    /// The movers' depth passed the tile range, or their blocks the payload
    /// cap: the build fails by this name. The bake stopped at the mover
    /// that passed it.
    pub(crate) refused: Option<MoverBounceRefusal>,
    /// One per production job, in request order: the posed bounces each
    /// pose holds, served or baked.
    pub(crate) pose_bounces: Vec<MoverPoseBounces>,
    /// Id 34's bake time: this build's own when it baked id 34, else the
    /// time recorded under its volume key, else `None`.
    pub(crate) sh_base_bake_time: Option<std::time::Duration>,
    /// Id 34's patch-direct layers: per layer, hit, diffed or shaded whole,
    /// with the patches and samples it traced and copied. A volume hit
    /// reports every layer hit. The stage logs it; the build's progress
    /// and the Build Summary's cost causes read it.
    pub(crate) patch_direct: PatchDirectLocality,
    /// Id 34's later-bounce and gather rays against their records: re-traced
    /// by reason, re-evaluated, chunks written and carried. A volume hit
    /// traces none. The stage logs it; the Build Summary's cost causes read
    /// it.
    pub(crate) ray_records: RayRecordLocality,
    /// Each pose's re-bake, when the request keeps them: the full re-bake.
    #[cfg(test)]
    pub(crate) poses: Vec<PosedBounce>,
    /// Each finished mover's reduced states before its skips, when the
    /// request keeps them.
    #[cfg(test)]
    pub(crate) reduced: Vec<MoverBounceStates>,
}

/// The bake's outcome as the stage hands it on.
pub(super) fn outcome(
    lookup: &PoseLookup<'_, '_>,
    movers: &MoverBounceRequest,
    baked: MoverBounceBake,
    sh_base_bake_time: Option<std::time::Duration>,
    patch_direct: PatchDirectLocality,
    ray_records: RayRecordLocality,
) -> MoverBounceOutcome {
    MoverBounceOutcome {
        patch_direct,
        ray_records,
        blocks: baked.blocks,
        skips: baked.skips,
        refused: baked.refused,
        pose_bounces: lookup.pose_bounces(movers),
        sh_base_bake_time,
        #[cfg(test)]
        poses: baked.poses,
        #[cfg(test)]
        reduced: baked.reduced,
    }
}
