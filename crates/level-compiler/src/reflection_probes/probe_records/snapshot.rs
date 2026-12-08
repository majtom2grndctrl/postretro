// Reflection-probe geometry snapshots: each build's static triangles by stable identity, and the change since the build a record set was traced in.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Changed triangles, Reflection-probe locality)
//
// A snapshot holds geometry only: each triangle's stable id and exact box,
// the shape of SH's baseline triangles. No lighting, texture or per-light
// value.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::cache::{CacheKey, ProbePart, StageCache};
use crate::geometry::{GeometryResult, StableFaceId, StableTriangleId};
use crate::reach_geometry::{ChangedShare, ChangedTriangles, TriangleBox, extent, triangle_boxes};
use crate::reflection_probes::probe_cache::Fold;
use crate::reflection_probes::probe_reach::TriangleSet;
use crate::reflection_probes::{STAGE_ID, STAGE_VERSION};

use super::record::triangle_fold;

/// Snapshot magic, ahead of the triangle count.
const MAGIC: &[u8; 4] = b"RPG1";
/// Bytes one triangle takes: its face's geometry part and variant, its fan
/// ordinal, then its box.
pub(in crate::reflection_probes) const TRIANGLE_BYTES: usize = 16 + 8 + 4 + 24;
const HEADER_BYTES: usize = 4 + 8;

/// A 30-bit triangle fold's owner: one triangle, or several (`None`).
type FoldTable<T> = HashMap<u32, Option<T>>;

fn fold_table<T: Copy>(entries: impl IntoIterator<Item = (u32, T)>) -> FoldTable<T> {
    let mut table: FoldTable<T> = HashMap::new();
    for (fold, value) in entries {
        table
            .entry(fold)
            .and_modify(|owner| *owner = None)
            .or_insert(Some(value));
    }
    table
}

/// This build's static triangles: sorted by stable id, the stamp a record
/// set traced now carries, and the lookups a record resolves through.
pub(in crate::reflection_probes) struct CurrentGeometry {
    set: TriangleSet,
    by_id: HashMap<StableTriangleId, u32>,
    by_fold: FoldTable<u32>,
}

impl CurrentGeometry {
    pub(in crate::reflection_probes) fn of(geometry: &GeometryResult) -> Self {
        let mut boxes = triangle_boxes(geometry);
        boxes.sort_unstable_by_key(|t| t.id);
        let by_id = boxes.iter().map(|t| (t.id, t.offset)).collect();
        let by_fold = fold_table(boxes.iter().map(|t| (triangle_fold(t.id), t.offset)));
        Self {
            set: TriangleSet::of_sorted(boxes),
            by_id,
            by_fold,
        }
    }

    /// The digest of the static triangle set: `G`.
    pub(in crate::reflection_probes) fn stamp(&self) -> [u8; 32] {
        self.set.stamp()
    }

    /// The static triangles, which a clipped probe's scopes are cut from.
    pub(in crate::reflection_probes) fn set(&self) -> &TriangleSet {
        &self.set
    }

    pub(in crate::reflection_probes) fn triangles(&self) -> usize {
        self.set.boxes().len()
    }

    /// The current triangle a fold names, by index-buffer offset; `None`
    /// when none or several do.
    pub(in crate::reflection_probes) fn offset_of_fold(&self, fold: u32) -> Option<u32> {
        self.by_fold.get(&fold).copied().flatten()
    }

    fn offset_of_id(&self, id: StableTriangleId) -> Option<u32> {
        self.by_id.get(&id).copied()
    }
}

/// What changed between a record set's geometry and this build's.
pub(in crate::reflection_probes) struct StampDiff {
    pub(in crate::reflection_probes) changed: ChangedTriangles,
    /// The changed triangles over the snapshot's and the added ones: the
    /// dense-change signal's share for a full-reach probe. A clipped probe
    /// counts its reach box alone (`probe_reach::reach_share`).
    pub(in crate::reflection_probes) share: ChangedShare,
    /// The snapshot's triangles by fold.
    by_fold: FoldTable<StableTriangleId>,
    /// The snapshot's triangles, which a clipped probe's scopes at the
    /// stamp are cut from.
    pub(in crate::reflection_probes) baseline: TriangleSet,
}

/// How a record set's stamp stands against this build's geometry.
#[derive(Clone)]
pub(in crate::reflection_probes) enum Stamp {
    /// Traced against this build's geometry: nothing changed.
    Current,
    /// Traced against an earlier geometry, whose snapshot read back.
    Since(Arc<StampDiff>),
    /// Its snapshot is missing, corrupt or oversized: the records are
    /// unusable.
    Lost,
}

impl Stamp {
    /// The current triangle a record's fold names, through the snapshot of
    /// the geometry it was recorded in; `None` when none or several did, or
    /// the one it named is gone.
    pub(in crate::reflection_probes) fn resolve(
        &self,
        current: &CurrentGeometry,
        fold: u32,
    ) -> Option<u32> {
        match self {
            Self::Current => current.offset_of_fold(fold),
            Self::Since(diff) => current.offset_of_id(diff.by_fold.get(&fold).copied().flatten()?),
            Self::Lost => None,
        }
    }

    /// The triangles changed since the stamp; none when it is current.
    pub(in crate::reflection_probes) fn changed(&self) -> Option<&ChangedTriangles> {
        match self {
            Self::Since(diff) => Some(&diff.changed),
            Self::Current | Self::Lost => None,
        }
    }

    /// The static triangles the records were traced against; `None` when
    /// their snapshot is lost.
    pub(in crate::reflection_probes) fn triangles<'a>(
        &'a self,
        current: &'a CurrentGeometry,
    ) -> Option<&'a TriangleSet> {
        match self {
            Self::Current => Some(current.set()),
            Self::Since(diff) => Some(&diff.baseline),
            Self::Lost => None,
        }
    }
}

/// The key a snapshot of the geometry `stamp` is filed under.
fn snapshot_key(stamp: &[u8; 32]) -> CacheKey {
    let mut fold = Fold::new("geometry snapshot");
    fold.digest(stamp);
    CacheKey::new(STAGE_ID, STAGE_VERSION, &fold.finish())
}

fn encode(boxes: &[TriangleBox]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_BYTES + TRIANGLE_BYTES * boxes.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(boxes.len() as u64).to_le_bytes());
    for t in boxes {
        out.extend_from_slice(&t.id.face.geometry.to_le_bytes());
        out.extend_from_slice(&t.id.face.variant.to_le_bytes());
        out.extend_from_slice(&t.id.ordinal.to_le_bytes());
        for value in t.min.iter().chain(&t.max) {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out
}

/// `None` for bytes no [`encode`] wrote, or ids out of order.
fn decode(bytes: &[u8]) -> Option<Vec<TriangleBox>> {
    let rest = bytes.strip_prefix(MAGIC)?;
    let (count, rest) = rest.split_first_chunk::<8>()?;
    let count = usize::try_from(u64::from_le_bytes(*count)).ok()?;
    if rest.len() != count.checked_mul(TRIANGLE_BYTES)? {
        return None;
    }
    let boxes: Vec<TriangleBox> = rest
        .as_chunks::<TRIANGLE_BYTES>()
        .0
        .iter()
        .map(|chunk| {
            let u32_at =
                |at: usize| u32::from_le_bytes(chunk[at..at + 4].try_into().expect("4 bytes"));
            let f32_at = |at: usize| f32::from_bits(u32_at(at));
            TriangleBox {
                id: StableTriangleId {
                    face: StableFaceId {
                        geometry: u128::from_le_bytes(chunk[..16].try_into().expect("16 bytes")),
                        variant: u64::from_le_bytes(chunk[16..24].try_into().expect("8 bytes")),
                    },
                    ordinal: u32_at(24),
                },
                offset: 0,
                min: [f32_at(28), f32_at(32), f32_at(36)],
                max: [f32_at(40), f32_at(44), f32_at(48)],
            }
        })
        .collect();
    boxes
        .windows(2)
        .all(|pair| pair[0].id < pair[1].id)
        .then_some(boxes)
}

/// One build's snapshots: the current one, filed once before the first
/// record set stamped with it, and each earlier stamp a record set names,
/// read and diffed once.
#[derive(Default)]
pub(in crate::reflection_probes) struct Snapshots {
    filed: OnceLock<bool>,
    stamps: Mutex<HashMap<[u8; 32], Arc<OnceLock<Stamp>>>>,
}

impl Snapshots {
    /// File the current geometry's snapshot, once per build: whether it is
    /// on disk, so a record set stamped with it may be written.
    pub(in crate::reflection_probes) fn file_current(
        &self,
        cache: &StageCache,
        current: &CurrentGeometry,
    ) -> bool {
        *self.filed.get_or_init(|| {
            let key = snapshot_key(&current.stamp());
            cache.touch_probe_part(ProbePart::Geometry, &key)
                || cache.put_probe_part(ProbePart::Geometry, &key, &encode(current.set.boxes()))
        })
    }

    /// How `stamp` stands against `current`: its snapshot read back and
    /// diffed once per build, whichever probe asks first.
    pub(in crate::reflection_probes) fn stamp(
        &self,
        cache: &StageCache,
        current: &CurrentGeometry,
        stamp: [u8; 32],
    ) -> Stamp {
        if stamp == current.stamp() {
            return Stamp::Current;
        }
        let slot = self
            .stamps
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(stamp)
            .or_default()
            .clone();
        slot.get_or_init(|| Self::read(cache, current, &stamp))
            .clone()
    }

    fn read(cache: &StageCache, current: &CurrentGeometry, stamp: &[u8; 32]) -> Stamp {
        let Some(bytes) = cache.get_probe_part(ProbePart::Geometry, &snapshot_key(stamp)) else {
            return Stamp::Lost;
        };
        // A snapshot past twice this build's triangles, plus 64, is read no
        // further: its records cost more to judge than to trace again.
        let bound =
            HEADER_BYTES as u64 + TRIANGLE_BYTES as u64 * (2 * current.triangles() as u64 + 64);
        if bytes.len() as u64 > bound {
            return Stamp::Lost;
        }
        let Some(baseline) = decode(&bytes) else {
            log::warn!(
                "[cache] corrupt reflection-probe geometry snapshot; its records are not read"
            );
            return Stamp::Lost;
        };
        let changed = ChangedTriangles::between(
            &baseline,
            current.set.boxes(),
            extent(&baseline).max(extent(current.set.boxes())),
        );
        let share = ChangedShare::of(&changed, baseline.len());
        let by_fold = fold_table(baseline.iter().map(|t| (triangle_fold(t.id), t.id)));
        Stamp::Since(Arc::new(StampDiff {
            changed,
            share,
            by_fold,
            baseline: TriangleSet::of_sorted(baseline),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_round_trips_at_52_bytes_a_triangle() {
        let face = StableFaceId {
            geometry: 3,
            variant: 1,
        };
        let boxes: Vec<TriangleBox> = (0..3)
            .map(|ordinal| TriangleBox {
                id: StableTriangleId { face, ordinal },
                offset: 0,
                min: [0.0, -1.0, ordinal as f32],
                max: [1.0, 2.0, 3.5],
            })
            .collect();
        let bytes = encode(&boxes);
        assert_eq!(bytes.len(), HEADER_BYTES + 3 * 52);
        assert_eq!(decode(&bytes), Some(boxes.clone()));
        assert_eq!(decode(&bytes[..bytes.len() - 1]), None);
        let reversed: Vec<TriangleBox> = boxes.into_iter().rev().collect();
        assert_eq!(decode(&encode(&reversed)), None, "ids out of order");
    }
}
