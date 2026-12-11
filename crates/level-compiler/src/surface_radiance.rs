// Bake-only surface radiance cache: patches on static faces that the SH probe gather reads.
// See: context/lib/build_pipeline.md §Compiler pipeline

mod bake_time;
mod bounce;
mod emitter_warnings;
mod gather;
mod layer;
mod layer_diff;
mod layer_entry;
mod layer_set;
mod light_reach;
mod patches;
mod ray_record;
mod reach;
mod stage;
mod sum;
mod volume;
mod working_set;
mod world_key;

pub(crate) use bounce::{
    BOUNCE_RAYS_PER_PATCH, DEFAULT_BOUNCE_FILL, LATER_BOUNCE_COUNT, cosine_directions,
    is_valid_bounce_fill, patch_frame,
};
#[cfg(test)]
pub(crate) use bounce::{add_later_bounces, add_later_bounces_keeping};
pub(crate) use emitter_warnings::warn_bounce_only_emitters;
pub(crate) use gather::{PatchGather, PatchLookup};
pub(crate) use layer::shade_patch_side;
#[cfg(test)]
pub(crate) use layer::{
    LayerKeys, LightDigest, SH_PATCH_LAYER_STAGE_ID, SH_PATCH_LAYER_STAGE_VERSION, SparseLayer,
    shade_light_layer, test_layer_key,
};
pub(crate) use layer_diff::{LayerOutcome, PatchDirectLocality, WholeReason};
pub(crate) use layer_set::LayerPlan;
#[cfg(test)]
pub(crate) use patches::{PATCH_SIZE_M, patch_seed_id};
pub(crate) use patches::{Patch, PatchCountExceeded, PatchSet, Side};
pub(crate) use ray_record::{RayRecordLocality, RecordOutcome, truncated_triangle_id};
#[cfg(test)]
pub(crate) use ray_record::{SH_RAY_CHUNK_STAGE_ID, SH_RAY_CHUNK_STAGE_VERSION};
pub(crate) use reach::PatchReachIndex;
#[cfg(test)]
pub(crate) use reach::REACH_INDEX_BYTES_PER_PATCH;
#[cfg(test)]
pub(crate) use stage::MoverBounceOutcome;
#[cfg(test)]
pub(crate) use stage::bake_sh_base;
#[cfg(test)]
pub(crate) use stage::stage_events;
pub(crate) use stage::{ShBase, ShBaseCache, bake_sh_base_with_movers};
pub(crate) use sum::PatchRadiance;
pub(crate) use volume::SH_BASE_VOLUME_STAGE_VERSION;
#[cfg(test)]
pub(crate) use volume::{SH_BASE_VOLUME_STAGE_ID, volume_key};
pub(crate) use working_set::{
    DirectWindow, ShBaseHandoff, ShBaseWorkingSetProjection, plan_sh_base, ray_record_price,
};
pub(crate) use world_key::{PatchIdentity, patch_identity, patch_identity_order};

#[cfg(test)]
mod bounce_tests;
#[cfg(test)]
mod chunk_memo_tests;
#[cfg(test)]
mod cost_tests;
#[cfg(test)]
mod determinism_tests;
#[cfg(test)]
mod layer_cache_tests;
#[cfg(test)]
mod layer_cap_tests;
#[cfg(test)]
mod layer_geometry_key_tests;
#[cfg(test)]
mod patch_direct_diff_tests;
#[cfg(test)]
mod pipeline_tests;
#[cfg(test)]
mod ray_record_chain_tests;
#[cfg(test)]
mod ray_record_test_fixtures;
#[cfg(test)]
mod ray_record_tests;
#[cfg(test)]
mod resolve_once_tests;
#[cfg(test)]
mod test_scene;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod volume_cache_tests;
#[cfg(test)]
mod working_set_tests;
