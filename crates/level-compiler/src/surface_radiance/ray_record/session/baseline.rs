// The baseline a build's ray records diff against: its manifest, and the chunks read or carried.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use super::super::manifest_body::ManifestBody;
use super::super::retrace::{ChangedTriangles, RetraceReason};
use super::{ChunkState, RecordSession};
use crate::cache::{ChunkRead, ChunkRef, RayRecordManifest};
use crate::reach_geometry::{ChangedShare, TriangleBox, extent};
use crate::sh_bake::ProbeLatticeCoord;

/// The baseline a build's records diff against.
#[derive(Default)]
pub(super) struct BaselineRecords {
    /// Whether any manifest served.
    pub(super) present: bool,
    /// Set when the changed set passed the dense-change threshold: the
    /// build reads no record and traces every ray, as cold, under
    /// [`RetraceReason::DenseChange`].
    pub(super) dense: Option<ChangedShare>,
    /// Triangles its geometry held: the baseline side of the changed set's
    /// share.
    pub(super) triangles: usize,
    /// Whether its patch buckets hold records.
    pub(super) patch_records: bool,
    /// Its faces' geometry identities, ascending.
    pub(super) faces: Vec<u128>,
    pub(super) probe_spacing: Option<f32>,
    /// Its probe grid's lattice box, as `(min, dims)`.
    pub(super) probe_box: ([i32; 3], [u32; 3]),
    /// Its valid probes, ascending, until the open diffs them against this
    /// build's grid.
    pub(super) valid_probes: Vec<ProbeLatticeCoord>,
    /// Probes valid now that the baseline held invalid or not at all
    /// ([`validity_diff`]'s gained set), ascending: their rays trace.
    pub(super) gained_probes: Vec<ProbeLatticeCoord>,
    pub(super) patch_chunks: Vec<([i32; 3], ChunkRef)>,
    pub(super) probe_chunks: Vec<([i32; 3], ChunkRef)>,
}

impl RecordSession<'_> {
    /// Whether the baseline holds patch records at all.
    pub(in super::super) fn baseline_has_patch_records(&self) -> bool {
        self.baseline.present && self.baseline.patch_records
    }

    /// Why a ray traces when the baseline holds no record of its kind at
    /// all: past the dense-change threshold, or none recorded.
    pub(in super::super) fn missing_reason(&self) -> RetraceReason {
        if self.baseline.dense.is_some() {
            RetraceReason::DenseChange
        } else {
            RetraceReason::Unrecorded
        }
    }

    /// Whether the baseline held a face of this geometry identity.
    pub(in super::super) fn baseline_face(&self, face_geometry: u128) -> bool {
        self.baseline.faces.binary_search(&face_geometry).is_ok()
    }

    /// Why a valid probe at `coord` has no baseline record, or `None` when
    /// its brick's chunk should hold one.
    pub(in super::super) fn probe_baseline_gap(
        &self,
        coord: ProbeLatticeCoord,
    ) -> Option<RetraceReason> {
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

    /// Read the baseline's chunk for the patch bucket or probe brick at
    /// `coord`, once, in the work item that needs it. A chunk of another key
    /// width or ray count is lost: its rays trace.
    pub(in super::super) fn read_baseline_chunk(
        &self,
        probes: bool,
        coord: [i32; 3],
    ) -> ChunkState {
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
    pub(in super::super) fn baseline_ref(&self, probes: bool, coord: [i32; 3]) -> Option<ChunkRef> {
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
}

/// The baseline `manifest` with its decoded `body`, and the change from its
/// triangles to `current`.
pub(super) fn baseline_of(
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
pub(super) fn baseline_raw_bound(faces: u64, triangles: u64, probes: u64, buckets: u64) -> u64 {
    let twice = |n: u64| n.saturating_mul(2).saturating_add(64);
    ManifestBody::raw_bytes(
        twice(faces),
        twice(triangles),
        twice(probes),
        twice(buckets),
    )
    .unwrap_or(u64::MAX)
}
