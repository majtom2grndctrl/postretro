// SH ray records in the build cache: digest-named chunks, the manifests that reference them, their price and eviction.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// IP guard (owner): a record is a memoised ray cast, (sample, fixed ray index,
// baseline geometry digest) → hit triangle. A chunk holds per sample its stable
// key and one 32-bit hit-triangle identity per fixed ray: never a patch or
// sample index, no per-sample list of hit samples, no per-sample light list,
// no per-light coefficient, and nothing that chooses or weights a ray. Nothing
// that writes PRL reads a record.
//
// Layout under the cache directory:
// - `ray-records/chunks/<digest>`: one chunk, named by the blake3 of its raw
//   encoding, in the entry format around a zstd frame. Never in any map's
//   spared set; aged by last reference.
// - `ray-records/refs/<manifest digest>`: the chunk digests a manifest
//   references, so the sweep knows them without reading the manifest.
// - `records/<map>/evicted-chunks`: chunks a sweep evicted that the map's
//   newest build referenced, for its Build Summary.

mod chunk;
mod eviction;
mod footprint;
mod manifest;

pub use chunk::{ChunkRead, ChunkRef, RayRecordChunk};
pub use footprint::{
    RAY_RECORD_BYTES, RayEvictionCost, RayRecordCeiling, RayRecordFootprint, RayRecordPrice,
    RayRecordVerdict,
};
pub use manifest::RayRecordManifest;

#[cfg(test)]
pub(super) use chunk::ChunkResidency;
pub(super) use chunk::chunk_dir;
pub(super) use eviction::append_evicted;
pub(super) use footprint::BuildState;
pub(super) use manifest::{read_refs, refs_dir};

/// Root of the ray-record tree under the cache directory.
const RAY_RECORDS_DIR: &str = "ray-records";

#[cfg(test)]
mod tests;
