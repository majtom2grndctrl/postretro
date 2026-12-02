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

use std::sync::{Mutex, OnceLock};

use super::buckets::Bucket;
use super::locality::{RayCounts, RayRecordLocality, RecordOutcome};
use super::manifest_body::ManifestBody;
use super::record::{
    PATCH_KEY_BYTES, PROBE_KEY_BYTES, PatchRays, ProbeRays, geometry_digest, ray_constants_digest,
};
use super::resolve::TriangleResolver;
use super::retrace::{ChangedTriangles, RetraceReason};
use crate::cache::{
    CacheKey, ChunkRead, ChunkRef, EntryIdentity, RayEvictionCost, RayRecordChunk,
    RayRecordManifest, StageCache,
};
use crate::geometry::GeometryResult;
use crate::reach_geometry::{
    ChangedShare, DenseSignal, TriangleBox, bakes_whole, extent, triangle_boxes,
};
use crate::sh_bake::{ProbeGridLayout, ProbeLatticeCoord, RaytracingCtx, validity_diff};

/// Build-cache stage id of the SH ray-record manifest.
pub(crate) const SH_RAY_RECORDS_STAGE_ID: &str = "sh_ray_records";
/// Epoch of the manifest, its body and its chunks' layout; bump when any
/// changes, or when what a record answers for does.
/// 1: per-bucket chunks under a manifest naming its triangles, probes and
/// buckets.
/// 2: the identity and key fold the ray-constant digest.
pub(crate) const SH_RAY_RECORDS_STAGE_VERSION: u32 = 2;

/// The identity every manifest of this map files under: its nearest
/// baseline is the build before it, recorded under the same fixed rays
/// ([`ray_constants_digest`]). A manifest from other rays files elsewhere
/// and is never found, so a direction-table change re-traces cold.
pub(crate) fn manifest_identity(cache: &StageCache, tracer_epoch: u32) -> EntryIdentity {
    let mut stable = cache.map_identity().to_vec();
    stable.push(0);
    stable.extend_from_slice(&ray_constants_digest());
    EntryIdentity::new(
        SH_RAY_RECORDS_STAGE_ID,
        SH_RAY_RECORDS_STAGE_VERSION,
        tracer_epoch,
        &stable,
    )
}

/// The cache key of the manifest whose key input is `input`.
pub(crate) fn manifest_key(input: &[u8; 32]) -> CacheKey {
    CacheKey::new(SH_RAY_RECORDS_STAGE_ID, SH_RAY_RECORDS_STAGE_VERSION, input)
}

/// What a manifest's records answer for: the triangle set's digest, the
/// probe grid (spacing, lattice box, every probe's validity), whether the
/// later bounces traced, the fixed rays and every constant that places one
/// ([`ray_constants_digest`], the bucket shape among them) and the tracer
/// epoch.
fn manifest_input(
    geometry: &[u8; 32],
    layout: &ProbeGridLayout,
    probe_spacing: f32,
    patch_records: bool,
    tracer_epoch: u32,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sh ray records\0");
    hasher.update(geometry);
    hasher.update(&probe_spacing.to_bits().to_le_bytes());
    for c in layout.lattice_min {
        hasher.update(&c.to_le_bytes());
    }
    for d in layout.dims {
        hasher.update(&d.to_le_bytes());
    }
    hasher.update(&(layout.validity.len() as u64).to_le_bytes());
    hasher.update(&layout.validity);
    hasher.update(&[u8::from(patch_records)]);
    hasher.update(&ray_constants_digest());
    hasher.update(&tracer_epoch.to_le_bytes());
    *hasher.finalize().as_bytes()
}

/// The key input of the manifest a build past its ceiling writes: it holds
/// no chunk, so it never stands for a full manifest's content.
fn past_ceiling_input(
    geometry: &[u8; 32],
    layout: &ProbeGridLayout,
    probe_spacing: f32,
) -> [u8; 32] {
    let full = manifest_input(
        geometry,
        layout,
        probe_spacing,
        false,
        crate::ray_traversal::TRACER_EPOCH,
    );
    let mut hasher = blake3::Hasher::new();
    hasher.update(&full);
    hasher.update(b"past the ray-record ceiling");
    *hasher.finalize().as_bytes()
}

/// The digest of `geometry`'s triangle set, and its triangles.
fn current_geometry(geometry: &GeometryResult) -> (Vec<TriangleBox>, [u8; 32]) {
    let triangles = triangle_boxes(geometry);
    let ids: Vec<_> = triangles.iter().map(|t| t.id).collect();
    #[cfg(test)]
    let _ids = crate::live_bytes::hold_vec("ray-record session", &ids);
    let digest = geometry_digest(&ids);
    (triangles, digest)
}

/// Write the manifest of a build priced past its ceiling: no chunk, so the
/// first build back under the ceiling finds a baseline with no record and
/// traces whole, as the pin RW-11 expects. Returns its key input, which the
/// gathered volume lists.
pub(crate) fn write_past_ceiling_manifest(
    cache: &StageCache,
    geometry: &GeometryResult,
    layout: &ProbeGridLayout,
    probe_spacing: f32,
) -> [u8; 32] {
    let (_, digest) = current_geometry(geometry);
    let input = past_ceiling_input(&digest, layout, probe_spacing);
    let identity = manifest_identity(cache, crate::ray_traversal::TRACER_EPOCH);
    cache.put_manifest(
        &manifest_key(&input),
        &identity,
        &RayRecordManifest {
            chunks: Vec::new(),
            body: ManifestBody::past_ceiling().encode(),
        },
    );
    input
}

/// A chunk's records as one work item reads them.
pub(super) enum ChunkState {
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

/// The baseline a build's records diff against.
#[derive(Default)]
struct BaselineRecords {
    /// Whether any manifest served.
    present: bool,
    /// Set when the changed set passed the dense-change threshold: the
    /// build reads no record and traces every ray, as cold, under
    /// [`RetraceReason::DenseChange`].
    dense: Option<ChangedShare>,
    /// Triangles its geometry held: the baseline side of the changed set's
    /// share.
    triangles: usize,
    /// Whether its patch buckets hold records.
    patch_records: bool,
    /// Its faces' geometry identities, ascending.
    faces: Vec<u128>,
    probe_spacing: Option<f32>,
    /// Its probe grid's lattice box, as `(min, dims)`.
    probe_box: ([i32; 3], [u32; 3]),
    /// Its valid probes, ascending, until the open diffs them against this
    /// build's grid.
    valid_probes: Vec<ProbeLatticeCoord>,
    /// Probes valid now that the baseline held invalid or not at all
    /// ([`validity_diff`]'s gained set), ascending: their rays trace.
    gained_probes: Vec<ProbeLatticeCoord>,
    patch_chunks: Vec<([i32; 3], ChunkRef)>,
    probe_chunks: Vec<([i32; 3], ChunkRef)>,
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

    /// Whether the baseline holds patch records at all.
    pub(super) fn baseline_has_patch_records(&self) -> bool {
        self.baseline.present && self.baseline.patch_records
    }

    /// Why a ray traces when the baseline holds no record of its kind at
    /// all: past the dense-change threshold, or none recorded.
    pub(super) fn missing_reason(&self) -> RetraceReason {
        if self.baseline.dense.is_some() {
            RetraceReason::DenseChange
        } else {
            RetraceReason::Unrecorded
        }
    }

    /// Whether the baseline held a face of this geometry identity.
    pub(super) fn baseline_face(&self, face_geometry: u128) -> bool {
        self.baseline.faces.binary_search(&face_geometry).is_ok()
    }

    /// Why a valid probe at `coord` has no baseline record, or `None` when
    /// its brick's chunk should hold one.
    pub(super) fn probe_baseline_gap(&self, coord: ProbeLatticeCoord) -> Option<RetraceReason> {
        let baseline = &self.baseline;
        if !baseline.present || baseline.probe_spacing.is_none() {
            return Some(self.missing_reason());
        }
        if baseline.probe_spacing.map(f32::to_bits) != Some(self.probe_spacing.to_bits()) {
            return Some(RetraceReason::NewSample);
        }
        if baseline.gained_probes.binary_search(&coord).is_err() {
            return None;
        }
        let (min, dims) = baseline.probe_box;
        let inside = (0..3).all(|axis| {
            let offset = i64::from(coord.0[axis]) - i64::from(min[axis]);
            (0..i64::from(dims[axis])).contains(&offset)
        });
        Some(if inside {
            RetraceReason::ValidityChanged
        } else {
            RetraceReason::NewSample
        })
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

    /// Read the baseline's chunk for the patch bucket or probe brick at
    /// `coord`, once, in the work item that needs it. A chunk of another key
    /// width or ray count is lost: its rays trace.
    pub(super) fn read_baseline_chunk(&self, probes: bool, coord: [i32; 3]) -> ChunkState {
        let chunks = if probes {
            &self.baseline.probe_chunks
        } else {
            &self.baseline.patch_chunks
        };
        let Ok(at) = chunks.binary_search_by(|(c, _)| c.cmp(&coord)) else {
            return ChunkState::Unusable(RetraceReason::Unrecorded);
        };
        let read = self.cache.read_chunk(&chunks[at].1);
        let mut tally = self.lock();
        tally.baseline_chunks_read += 1;
        match read {
            ChunkRead::Served(chunk) if self.fits_rays(probes, &chunk) => ChunkState::Served(chunk),
            ChunkRead::Evicted => {
                tally.baseline_chunks_evicted += 1;
                ChunkState::Unusable(RetraceReason::Evicted)
            }
            ChunkRead::Served(_)
            | ChunkRead::Missing
            | ChunkRead::Mismatch
            | ChunkRead::Corrupt => ChunkState::Unusable(RetraceReason::ChunkLost),
        }
    }

    /// The baseline chunk of the bucket or brick at `coord`, carried as it
    /// is, when the build traced no ray of it.
    pub(super) fn baseline_ref(&self, probes: bool, coord: [i32; 3]) -> Option<ChunkRef> {
        let chunks = if probes {
            &self.baseline.probe_chunks
        } else {
            &self.baseline.patch_chunks
        };
        chunks
            .binary_search_by(|(c, _)| c.cmp(&coord))
            .ok()
            .map(|at| chunks[at].1)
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
    /// return the build's counts.
    pub(crate) fn finish(self, layout: &ProbeGridLayout) -> RayRecordLocality {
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
            tally,
            ..
        } = self;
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
        RayRecordLocality {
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
            #[cfg(test)]
            traced: {
                let mut traced = tally.traced;
                traced.sort_unstable();
                traced
            },
        }
    }
}

/// The baseline `manifest` with its decoded `body`, and the change from its
/// triangles to `current`.
fn baseline_of(
    manifest: RayRecordManifest,
    body: ManifestBody,
    current: &[TriangleBox],
    digest: [u8; 32],
) -> (BaselineRecords, ChangedTriangles) {
    if body.past_ceiling {
        return (
            BaselineRecords {
                present: true,
                ..BaselineRecords::default()
            },
            ChangedTriangles::between(&[], &[], 0.0),
        );
    }
    let triangles = body.triangles.len();
    let changed = if body.geometry == digest {
        ChangedTriangles::between(&[], &[], 0.0)
    } else {
        ChangedTriangles::between(
            &body.triangles,
            current,
            extent(&body.triangles).max(extent(current)),
        )
    };
    let mut faces: Vec<u128> = body.triangles.iter().map(|t| t.id.face.geometry).collect();
    drop(body.triangles);
    faces.sort_unstable();
    faces.dedup();
    let patches = body.patch_buckets.len();
    let (patch_refs, probe_refs) = manifest.chunks.split_at(patches);
    let pair = |coords: Vec<[i32; 3]>, refs: &[ChunkRef]| {
        let mut pairs: Vec<([i32; 3], ChunkRef)> =
            coords.into_iter().zip(refs.iter().copied()).collect();
        pairs.sort_unstable_by_key(|pair| pair.0);
        pairs.dedup_by(|a, b| a.0 == b.0);
        pairs
    };
    (
        BaselineRecords {
            present: true,
            dense: None,
            triangles,
            patch_records: body.patch_records,
            faces,
            probe_spacing: Some(body.probe_spacing),
            probe_box: body.probe_box,
            valid_probes: body.valid_probes,
            gained_probes: Vec::new(),
            patch_chunks: pair(body.patch_buckets, patch_refs),
            probe_chunks: pair(body.probe_bricks, probe_refs),
        },
        changed,
    )
}

/// The raw body of the largest baseline a build reads: twice this build's
/// faces, triangles, probes and buckets, plus 64 of each.
fn baseline_raw_bound(faces: u64, triangles: u64, probes: u64, buckets: u64) -> u64 {
    let twice = |n: u64| n.saturating_mul(2).saturating_add(64);
    ManifestBody::raw_bytes(
        twice(faces),
        twice(triangles),
        twice(probes),
        twice(buckets),
    )
    .unwrap_or(u64::MAX)
}

/// Host bytes a [`ChangedTriangles`] over `boxes` changed triangles holds,
/// with the id sets its build takes over both geometries priced apart.
pub(crate) fn changed_bytes(boxes: u64) -> u64 {
    // A padded box and its tree's share of nodes (at most two per shape).
    boxes.saturating_mul(32 + 2 * 64)
}
