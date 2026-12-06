// One SH bake's ray records: its manifest key, the baseline it diffs against, and the manifest it leaves.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// The manifest is written under the full key of what its records answer
// for (the triangle set, the probe grid and validity, whether the later
// bounces traced, the ray constants and the tracer epoch), so a revert or a
// light-only edit finds its own manifest and re-traces nothing. On a miss
// the nearest manifest filed under the map's identity and the ray constants
// is the baseline. Each bucket's chunk is read one at a time, inside the
// work item that needs it, and serves only at this build's key width and
// ray count.

mod baseline;
mod keys;

use std::sync::{Mutex, OnceLock};

use super::buckets::Bucket;
use super::chunk_memo::ChunkMemo;
use super::locality::{RayCounts, RayRecordLocality, RecordOutcome};
use super::manifest_body::ManifestBody;
use super::record::{PATCH_KEY_BYTES, PROBE_KEY_BYTES, PatchRays, ProbeRays};
use super::resolve::TriangleResolver;
use super::retrace::{ChangedTriangles, RetraceReason};
use crate::cache::{
    ChunkRef, EntryIdentity, RayEvictionCost, RayRecordChunk, RayRecordManifest, StageCache,
};
use crate::geometry::GeometryResult;
use crate::reach_geometry::{ChangedShare, DenseSignal, TriangleBox, bakes_whole};
use crate::sh_bake::{ProbeGridLayout, RaytracingCtx, validity_diff};
use baseline::{BaselineRecords, baseline_of, baseline_raw_bound};
#[cfg(test)]
pub(crate) use keys::SH_RAY_RECORDS_STAGE_VERSION;
use keys::{current_geometry, manifest_input};
pub(crate) use keys::{manifest_identity, manifest_key, write_past_ceiling_manifest};

/// A chunk's records as one work item reads them.
pub(crate) enum ChunkState {
    Served(RayRecordChunk),
    /// No record to read: why its rays trace.
    Unusable(RetraceReason),
}

impl ChunkState {
    /// The records `key` holds in this chunk, or why it traces.
    pub(super) fn records(&self, key: &[u8]) -> Result<&[u32], RetraceReason> {
        match self {
            Self::Served(chunk) => lookup(chunk, key).ok_or(RetraceReason::NewSample),
            Self::Unusable(reason) => Err(*reason),
        }
    }
}

/// `key`'s records in `chunk`, whose samples sort by key.
pub(super) fn lookup<'c>(chunk: &'c RayRecordChunk, key: &[u8]) -> Option<&'c [u32]> {
    let (mut low, mut high) = (0, chunk.sample_count());
    while low < high {
        let mid = (low + high) / 2;
        let (at, records) = chunk.sample(mid);
        match at.cmp(key) {
            std::cmp::Ordering::Less => low = mid + 1,
            std::cmp::Ordering::Greater => high = mid,
            std::cmp::Ordering::Equal => return Some(records),
        }
    }
    None
}

/// One build's SH ray records, from the baseline read to the manifest write.
pub(crate) struct RecordSession<'a> {
    pub(super) cache: &'a StageCache,
    pub(super) geometry: &'a GeometryResult,
    input: [u8; 32],
    identity: EntryIdentity,
    exact: bool,
    pub(super) patch_records: bool,
    probe_spacing: f32,
    digest: [u8; 32],
    probe_box: ([i32; 3], [u32; 3]),
    /// This build's triangles, index order; kept for the manifest's body.
    current: Vec<TriangleBox>,
    pub(super) resolver: TriangleResolver,
    pub(super) changed: ChangedTriangles,
    baseline: BaselineRecords,
    pub(super) patch_plan: Vec<Bucket>,
    pub(super) probe_plan: Vec<Bucket>,
    /// The chunk each patch bucket's records live in this build, once its
    /// first later bounce has run: written, carried, or `None` (no write).
    pub(super) patch_refs: Vec<OnceLock<Option<ChunkRef>>>,
    pub(super) probe_refs: Vec<OnceLock<Option<ChunkRef>>>,
    pub(super) patch_rays: PatchRays,
    pub(super) probe_rays: ProbeRays,
    /// The ray-chunk memo this build's passes read and write.
    pub(crate) memo: ChunkMemo<'a>,
    pub(super) tally: Mutex<Tally>,
    #[cfg(test)]
    _held: Vec<crate::live_bytes::Held>,
}

/// What every work item adds to the build's counts.
#[derive(Default)]
pub(super) struct Tally {
    pub(super) patch: RayCounts,
    pub(super) probe: RayCounts,
    pub(super) chunks_written: u64,
    pub(super) chunks_carried: u64,
    /// Baseline chunks read, and those a sweep had evicted.
    pub(super) baseline_chunks_read: u64,
    pub(super) baseline_chunks_evicted: u64,
    #[cfg(test)]
    pub(super) traced: Vec<(super::locality::SampleKind, u32, u32, RetraceReason)>,
}

impl<'a> RecordSession<'a> {
    /// Open the build's records over the current geometry and probe grid,
    /// with `patch_plan` and `probe_plan` bucketing its samples, and find
    /// its baseline: this build's own manifest when its key is cached, else
    /// the nearest filed under the map's identity, read no larger than a
    /// baseline of twice this build's counts. `patch_records` is whether
    /// this build traces later bounces.
    pub(crate) fn open(
        cache: &'a StageCache,
        ctx: &RaytracingCtx<'a>,
        layout: &ProbeGridLayout,
        probe_spacing: f32,
        patch_records: bool,
        patch_plan: Vec<Bucket>,
        probe_plan: Vec<Bucket>,
    ) -> Self {
        let geometry = ctx.geometry;
        let tracer_epoch = crate::ray_traversal::TRACER_EPOCH;
        let (current, digest) = current_geometry(geometry);
        let input = manifest_input(&digest, layout, probe_spacing, patch_records, tracer_epoch);
        let key = manifest_key(&input);
        let identity = manifest_identity(cache, tracer_epoch);
        let faces = geometry.face_index_ranges.len() as u64;
        let buckets = (patch_plan.len() + probe_plan.len()) as u64;
        let max_raw = baseline_raw_bound(
            faces,
            current.len() as u64,
            layout.total_probes() as u64,
            buckets,
        );
        let (manifest, exact) = match cache.get_manifest(&key, &identity) {
            Some(manifest) => (Some(manifest), true),
            None => (
                cache
                    .find_baseline_manifest_within(
                        &identity,
                        RayRecordManifest::payload_bytes(
                            2 * buckets + 64,
                            max_raw.saturating_mul(2),
                        )
                        .unwrap_or(u64::MAX),
                    )
                    .map(|baseline| baseline.value),
                false,
            ),
        };
        #[cfg(test)]
        let _manifest = manifest
            .as_ref()
            .map(|m| crate::live_bytes::hold("ray-record session", m.body.len() as u64));
        let body = manifest
            .as_ref()
            .and_then(|manifest| ManifestBody::decode(&manifest.body, max_raw))
            .filter(|body| {
                body.patch_buckets.len() + body.probe_bricks.len()
                    == manifest.as_ref().map_or(0, |m| m.chunks.len())
            });
        if manifest.is_some() && body.is_none() {
            log::warn!(
                "[cache] sh_ray_records baseline manifest does not decode; SH rays trace whole"
            );
        }
        let (mut baseline, changed) = match (manifest, body) {
            (Some(manifest), Some(body)) => baseline_of(manifest, body, &current, digest),
            _ => (
                BaselineRecords::default(),
                ChangedTriangles::between(&[], &[], 0.0),
            ),
        };
        // Past the dense-change threshold every ray traces, as cold, and the
        // build writes every chunk anew: the next build's baseline is whole.
        if let Some(share) = bakes_whole(
            cache,
            DenseSignal::RayRecordMap,
            ChangedShare::of(&changed, baseline.triangles),
        )
        .filter(|_| baseline.present)
        {
            baseline = BaselineRecords {
                present: true,
                dense: Some(share),
                ..BaselineRecords::default()
            };
        }
        // The probes whose validity changed: valid now, invalid or absent in
        // the baseline's grid at this spacing.
        let valid_before = std::mem::take(&mut baseline.valid_probes);
        baseline.gained_probes = validity_diff(
            valid_before.into_iter().map(|coord| (coord, true)),
            layout.probe_set(),
        )
        .gained;
        let resolver = TriangleResolver::new(&current);
        let refs = |n: usize| (0..n).map(|_| OnceLock::new()).collect::<Vec<_>>();
        #[cfg(test)]
        let _held = vec![
            crate::live_bytes::hold_vec("ray-record session", &current),
            crate::live_bytes::hold(
                "ray-record session",
                super::resolve::resolver_bytes(current.len() as u64).unwrap_or(0),
            ),
            crate::live_bytes::hold(
                "ray-record session",
                changed_bytes(changed.added() as u64 + changed.removed() as u64),
            ),
            crate::live_bytes::hold_vec("ray-record session", &baseline.faces),
            crate::live_bytes::hold_vec("ray-record session", &baseline.gained_probes),
            crate::live_bytes::hold_vec("ray-record session", &baseline.patch_chunks),
            crate::live_bytes::hold_vec("ray-record session", &baseline.probe_chunks),
            crate::live_bytes::hold(
                "ray-record session",
                super::buckets::plan_bytes(
                    patch_plan.iter().map(|b| b.members.len() as u64).sum(),
                    patch_plan.len() as u64,
                )
                .unwrap_or(0)
                    + super::buckets::plan_bytes(
                        probe_plan.iter().map(|b| b.members.len() as u64).sum(),
                        probe_plan.len() as u64,
                    )
                    .unwrap_or(0),
            ),
        ];
        Self {
            cache,
            geometry,
            input,
            identity,
            exact,
            patch_records,
            probe_spacing,
            digest,
            probe_box: (layout.lattice_min, layout.dims),
            current,
            resolver,
            changed,
            baseline,
            patch_refs: refs(patch_plan.len()),
            probe_refs: refs(probe_plan.len()),
            memo: ChunkMemo::new(cache, patch_plan.len(), probe_plan.len()),
            patch_plan,
            probe_plan,
            patch_rays: PatchRays::new(),
            probe_rays: ProbeRays::new(),
            tally: Mutex::new(Tally::default()),
            #[cfg(test)]
            _held,
        }
    }

    /// The key input of the manifest this build writes, which the gathered
    /// volume lists.
    pub(crate) fn manifest_input(&self) -> [u8; 32] {
        self.input
    }

    /// Patch work items: one per patch bucket.
    pub(crate) fn patch_items(&self) -> usize {
        self.patch_plan.len()
    }

    /// Probe work items: one per probe brick.
    pub(crate) fn probe_items(&self) -> usize {
        self.probe_plan.len()
    }

    /// The probe spacing this build gathers at.
    pub(super) fn probe_spacing(&self) -> f32 {
        self.probe_spacing
    }

    /// Patch bucket `item`'s members, patch indices ascending.
    pub(crate) fn patch_members(&self, item: usize) -> &[u32] {
        &self.patch_plan[item].members
    }

    /// Patch bucket `item`'s world cell.
    pub(crate) fn patch_coord(&self, item: usize) -> [i32; 3] {
        self.patch_plan[item].coord
    }

    /// Probe brick `item`'s members, probe indices ascending.
    pub(crate) fn probe_members(&self, item: usize) -> &[u32] {
        &self.probe_plan[item].members
    }

    /// Probe brick `item`'s brick coordinate.
    pub(crate) fn probe_coord(&self, item: usize) -> [i32; 3] {
        self.probe_plan[item].coord
    }

    /// Rays per patch and per probe.
    pub(crate) fn rays_per_sample(&self) -> (usize, usize) {
        (self.patch_rays.per_patch(), self.probe_rays.per_probe())
    }

    /// Whether `chunk` holds samples of this build's key width and ray
    /// count for its kind: only then can its records index this build's
    /// rays.
    pub(super) fn fits_rays(&self, probes: bool, chunk: &RayRecordChunk) -> bool {
        let (key, rays) = if probes {
            (PROBE_KEY_BYTES, self.probe_rays.per_probe())
        } else {
            (PATCH_KEY_BYTES, self.patch_rays.per_patch())
        };
        chunk.key_width() as usize == key && chunk.rays_per_sample() as usize == rays
    }

    /// A new chunk of this build's records.
    pub(super) fn new_chunk(&self, key_width: usize, rays: usize) -> RayRecordChunk {
        RayRecordChunk::new(self.digest, key_width as u32, rays as u32)
    }

    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, Tally> {
        self.tally
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Write the build's manifest (unless its own manifest served and every
    /// chunk it references is unchanged), note what eviction cost, and
    /// return the build's counts with the key input of every ray-chunk memo
    /// entry it used.
    pub(crate) fn finish(self, layout: &ProbeGridLayout) -> (RayRecordLocality, Vec<[u8; 32]>) {
        let Self {
            cache,
            input,
            identity,
            exact,
            patch_records,
            probe_spacing,
            digest,
            probe_box,
            mut current,
            resolver,
            changed,
            baseline,
            patch_plan,
            probe_plan,
            patch_refs,
            probe_refs,
            memo,
            tally,
            ..
        } = self;
        let (chunk_memo, memo_inputs) = memo.finish();
        drop(resolver);
        let changed_triangles = (changed.added() + changed.removed()) as u64;
        let changed_faces = changed.added_faces().to_vec();
        drop(changed);
        let tally = tally
            .into_inner()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let collect = |plan: &[Bucket], refs: Vec<OnceLock<Option<ChunkRef>>>| {
            plan.iter()
                .zip(refs)
                .filter_map(|(bucket, cell)| cell.into_inner().flatten().map(|r| (bucket.coord, r)))
                .collect::<Vec<_>>()
        };
        let patch_chunks = if patch_records {
            collect(&patch_plan, patch_refs)
        } else {
            Vec::new()
        };
        let probe_chunks = collect(&probe_plan, probe_refs);
        drop(patch_plan);
        drop(probe_plan);
        let unchanged =
            exact && patch_chunks == baseline.patch_chunks && probe_chunks == baseline.probe_chunks;
        if !unchanged {
            current.sort_unstable_by_key(|triangle| triangle.id);
            for triangle in &mut current {
                triangle.offset = 0;
            }
            let body = ManifestBody {
                past_ceiling: false,
                patch_records,
                geometry: digest,
                probe_spacing,
                probe_box,
                triangles: current,
                valid_probes: layout
                    .probe_set()
                    .filter(|&(_, valid)| valid)
                    .map(|(coord, _)| coord)
                    .collect(),
                patch_buckets: patch_chunks.iter().map(|&(coord, _)| coord).collect(),
                probe_bricks: probe_chunks.iter().map(|&(coord, _)| coord).collect(),
            };
            let encoded = body.encode();
            drop(body);
            cache.put_manifest(
                &manifest_key(&input),
                &identity,
                &RayRecordManifest {
                    chunks: patch_chunks
                        .iter()
                        .chain(&probe_chunks)
                        .map(|&(_, chunk)| chunk)
                        .collect(),
                    body: encoded,
                },
            );
        }
        let eviction = RayEvictionCost {
            evicted_chunks: tally.baseline_chunks_evicted,
            referenced_chunks: tally.baseline_chunks_read,
            evicted_rays: tally.patch.traced_for(RetraceReason::Evicted)
                + tally.probe.traced_for(RetraceReason::Evicted),
            retrace_rays: tally.patch.retrace_set() + tally.probe.retrace_set(),
        };
        if baseline.present {
            cache.note_ray_eviction_cost(eviction);
        }
        let locality = RayRecordLocality {
            outcome: RecordOutcome::Recorded {
                exact,
                baseline: baseline.present,
            },
            dense: baseline.dense,
            patch: tally.patch,
            probe: tally.probe,
            changed_triangles,
            changed_faces,
            chunks_written: tally.chunks_written,
            chunks_carried: tally.chunks_carried,
            eviction,
            chunks: chunk_memo,
            #[cfg(test)]
            traced: {
                let mut traced = tally.traced;
                traced.sort_unstable();
                traced
            },
        };
        (locality, memo_inputs)
    }
}

/// Host bytes a [`ChangedTriangles`] over `boxes` changed triangles holds,
/// with the id sets its build takes over both geometries priced apart.
pub(crate) fn changed_bytes(boxes: u64) -> u64 {
    // A padded box and its tree's share of nodes (at most two per shape).
    boxes.saturating_mul(32 + 2 * 64)
}
