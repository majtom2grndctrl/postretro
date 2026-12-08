// SH ray records: each fixed later-bounce and gather ray's hit triangle, streamed per chunk, and the re-trace test.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality) · §Ray traversal
//
// IP guard (owner): a record is a memoised ray cast, (sample, fixed ray
// index, baseline geometry digest) → hit triangle, 4 B per ray. It never
// stores a patch or sample index, no per-sample array of hit samples and no
// per-sample light list, and carries no per-light coefficient. Ray
// directions stay the cold bake's fixed sets, never chosen or weighted by a
// record. Nothing that writes PRL reads one.

mod buckets;
mod chunk_memo;
mod items;
mod locality;
mod manifest_body;
mod price;
mod probe_gather;
mod record;
mod resolve;
mod resolved;
mod retrace;
mod session;
mod stage_records;

pub(crate) use buckets::{largest_patch_bucket, plan_bytes};
pub(crate) use chunk_memo::{
    BucketKey, BucketKeys, ChunkPass, FaceSources, decode_patch, encode_patch, memo_bounce_bytes,
    memo_gather_bytes, used_list_bytes,
};
pub(crate) use items::BucketRecords;
pub(crate) use locality::{RayRecordLocality, RecordOutcome};
pub(crate) use price::{RecordCounts, session_bytes};
pub(crate) use probe_gather::{gather_recorded_probes, gathered_bytes};
pub(crate) use resolved::{ResolvedPatchRays, ResolvedRay, resolved_patch_bytes};
pub(crate) use session::RecordSession;
pub(crate) use stage_records::{StageRecords, VolumeListing, mark_listed_manifest};
// Reflection-probe records fold triangles the same way.
pub(crate) use record::truncated_triangle_id;

#[cfg(test)]
pub(crate) use buckets::{patch_bucket, probe_brick};
#[cfg(test)]
pub(crate) use chunk_memo::{MEMO_KIND, SH_RAY_CHUNK_STAGE_ID, SH_RAY_CHUNK_STAGE_VERSION};
#[cfg(test)]
pub(crate) use locality::{RayCounts, SampleKind};
#[cfg(debug_assertions)]
pub(crate) use record::PatchRays;
#[cfg(test)]
pub(crate) use record::ProbeSampleKey;
#[cfg(test)]
pub(crate) use record::{
    PATCH_KEY_BYTES, PROBE_KEY_BYTES, PatchSampleKey, RayRecord,
};
#[cfg(test)]
pub(crate) use resolved::RESOLVED_KIND;
#[cfg(test)]
pub(crate) use retrace::RetraceReason;
#[cfg(test)]
pub(crate) use session::manifest_identity;

#[cfg(test)]
mod ceiling_tests;
#[cfg(test)]
mod resolved_tests;
#[cfg(test)]
mod shape_tests;
#[cfg(test)]
mod tests;
