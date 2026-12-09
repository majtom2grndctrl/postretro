// Reflection-probe geometry snapshots: each build's static triangles by stable identity, and the change since the build a record set was traced in.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Changed triangles, Reflection-probe locality)
//
// A snapshot holds geometry only: each triangle's stable id and exact box,
// the shape of SH's baseline triangles. No lighting, texture or per-light
// value.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::cache::{CacheKey, ProbePart, StageCache};
use crate::geometry::{GeometryResult, StableFaceId, StableTriangleId};
use crate::reach_geometry::{
    ChangedShare, ChangedTriangles, TriangleBox, extent, reach_digest, triangle_boxes,
};
use crate::reflection_probes::probe_cache::Fold;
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
    boxes: Vec<TriangleBox>,
    stamp: [u8; 32],
    by_id: HashMap<StableTriangleId, u32>,
    by_fold: FoldTable<u32>,
}

impl CurrentGeometry {
    pub(in crate::reflection_probes) fn of(geometry: &GeometryResult) -> Self {
        Self::of_boxes(triangle_boxes(geometry))
    }

    fn of_boxes(mut boxes: Vec<TriangleBox>) -> Self {
        boxes.sort_unstable_by_key(|t| t.id);
        let stamp = reach_digest(&boxes);
        let by_id = boxes.iter().map(|t| (t.id, t.offset)).collect();
        let by_fold = fold_table(boxes.iter().map(|t| (triangle_fold(t.id), t.offset)));
        Self {
            boxes,
            stamp,
            by_id,
            by_fold,
        }
    }

    /// The digest of the static triangle set: `G`.
    pub(in crate::reflection_probes) fn stamp(&self) -> [u8; 32] {
        self.stamp
    }

    pub(in crate::reflection_probes) fn triangles(&self) -> usize {
        self.boxes.len()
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
    /// dense-change signal's share, over the map.
    pub(in crate::reflection_probes) share: ChangedShare,
    /// The current triangle (by offset; `None` for none) each fold named
    /// through the snapshot, kept only where that differs from what the fold
    /// names in this build: an added triangle, or a collision either side.
    /// Every other fold resolves as this build's does, so a stamp held for
    /// the stage costs its change, not its map.
    moved: FoldTable<u32>,
}

/// How a record set's stamp stands against this build's geometry.
#[derive(Clone)]
pub(in crate::reflection_probes) enum Stamp {
    /// Valid at this build's geometry: nothing changed.
    Current,
    /// Valid at an earlier geometry, whose snapshot read back.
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
            Self::Since(diff) => match diff.moved.get(&fold) {
                Some(then) => *then,
                None => current.offset_of_fold(fold),
            },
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
/// record set stamped with it and refreshed at stage end, and each earlier
/// stamp a record set names, read and diffed once, then removed at stage
/// end once no record set can still name it.
#[derive(Default)]
pub(in crate::reflection_probes) struct Snapshots {
    filed: OnceLock<bool>,
    /// Whether a record set stamped with this build's geometry was read or
    /// filed: the current snapshot then outlives the stage's record parts.
    current_used: AtomicBool,
    stamps: Mutex<HashMap<[u8; 32], Arc<OnceLock<Stamp>>>>,
    /// Per earlier stamp whose snapshot read back, the ray keys of the
    /// record sets read under it.
    read_under: Mutex<HashMap<[u8; 32], HashSet<[u8; 32]>>>,
    /// The ray keys whose record sets this build filed under its own stamp.
    refiled: Mutex<HashSet<[u8; 32]>>,
    /// Whether a probe of this build kept a record set unread: served from
    /// its entry with its set not re-filed this build, or priced off. Its
    /// stamp is unknown, so no earlier snapshot is removed.
    unread: AtomicBool,
}

/// `mutex`'s guard, through a poisoned lock.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// File `current`'s snapshot unless it is on disk, refreshing it if so:
/// whether it is on disk.
fn file_snapshot(cache: &StageCache, current: &CurrentGeometry) -> bool {
    let key = snapshot_key(&current.stamp);
    cache.touch_probe_part(ProbePart::Geometry, &key)
        || cache.put_probe_part(ProbePart::Geometry, &key, &encode(&current.boxes))
}

impl Snapshots {
    /// File the current geometry's snapshot, once per build: whether it is
    /// on disk, so a record set stamped with it may be written.
    pub(in crate::reflection_probes) fn file_current(
        &self,
        cache: &StageCache,
        current: &CurrentGeometry,
    ) -> bool {
        let filed = *self.filed.get_or_init(|| file_snapshot(cache, current));
        if filed {
            self.current_used.store(true, Ordering::Relaxed);
        }
        filed
    }

    /// At stage end, after every record read and write: refresh the current
    /// snapshot, or file it again if lost, when a record set stamped with it
    /// was read or filed. The sweep evicts the records tier least recently
    /// used first, so the snapshot then goes after every record set this
    /// build touched, never before the sets that name it.
    pub(in crate::reflection_probes) fn refresh_current(
        &self,
        cache: &StageCache,
        current: &CurrentGeometry,
    ) {
        if self.current_used.load(Ordering::Relaxed) {
            file_snapshot(cache, current);
        }
    }

    /// How `stamp` stands against `current`: its snapshot read back and
    /// diffed once per build, whichever probe asks first.
    pub(in crate::reflection_probes) fn stamp(
        &self,
        cache: &StageCache,
        current: &CurrentGeometry,
        stamp: [u8; 32],
    ) -> Stamp {
        if stamp == current.stamp {
            self.current_used.store(true, Ordering::Relaxed);
            return Stamp::Current;
        }
        let slot = locked(&self.stamps).entry(stamp).or_default().clone();
        slot.get_or_init(|| Self::read(cache, current, &stamp))
            .clone()
    }

    /// Note that the record set under `ray_key` was read under the earlier
    /// `stamp`, whose snapshot read back.
    pub(in crate::reflection_probes) fn note_read(&self, stamp: [u8; 32], ray_key: &CacheKey) {
        locked(&self.read_under)
            .entry(stamp)
            .or_default()
            .insert(*ray_key.digest_bytes());
    }

    /// Note that the record set under `ray_key` is on disk under this
    /// build's stamp.
    pub(in crate::reflection_probes) fn note_refiled(&self, ray_key: &CacheKey) {
        locked(&self.refiled).insert(*ray_key.digest_bytes());
    }

    /// Whether this build filed the record set under `ray_key` under its own
    /// stamp: a twin probe of the same ray key may have.
    pub(in crate::reflection_probes) fn refiled(&self, ray_key: &CacheKey) -> bool {
        locked(&self.refiled).contains(ray_key.digest_bytes())
    }

    /// Note that a probe of this build kept a record set it did not read.
    pub(in crate::reflection_probes) fn note_unread(&self) {
        self.unread.store(true, Ordering::Relaxed);
    }

    /// At stage end, after every record read and write: remove each earlier
    /// snapshot this build read once no record set of this map can still
    /// carry its stamp. That holds only when every probe read its record
    /// set or saw it re-filed this build (none served from its entry with
    /// its set unread, or priced off, whose sets' stamps are unknown) and
    /// every set read under the stamp was filed again under this build's (a
    /// failed write or a broken set leaves it as it was). So a geometry edit
    /// leaves one snapshot, not one per edit.
    ///
    /// Residuals: a set under a ray key no probe of this build has keeps its
    /// stamp unseen: a ray key an edit moved (box fit, a bound face, a
    /// contact brush), a removed probe, or another map sharing the cache
    /// whose geometry once matched this one's. Losing its snapshot costs
    /// that set's probe locality (it captures whole, as for a lost
    /// snapshot), never bytes. And a map whose records budget prices some
    /// probes off removes no snapshot: it keeps one earlier snapshot per
    /// geometry edit until the sweep evicts them.
    pub(in crate::reflection_probes) fn remove_superseded(&self, cache: &StageCache) {
        if self.unread.load(Ordering::Relaxed) {
            return;
        }
        let refiled = locked(&self.refiled);
        for (stamp, read) in locked(&self.read_under).iter() {
            if read.iter().all(|ray_key| refiled.contains(ray_key)) {
                cache.remove_superseded_probe_part(ProbePart::Geometry, &snapshot_key(stamp));
            }
        }
    }

    fn read(cache: &StageCache, current: &CurrentGeometry, stamp: &[u8; 32]) -> Stamp {
        let Some(bytes) = cache.get_probe_part(ProbePart::Geometry, &snapshot_key(stamp)) else {
            return Stamp::Lost;
        };
        // A snapshot past twice this build's triangles, plus 64, is read no
        // further: its records cost more to judge than to trace again.
        let bound =
            HEADER_BYTES as u64 + TRIANGLE_BYTES as u64 * (2 * current.boxes.len() as u64 + 64);
        if bytes.len() as u64 > bound {
            return Stamp::Lost;
        }
        let Some(baseline) = decode(&bytes) else {
            log::warn!(
                "[cache] corrupt reflection-probe geometry snapshot; its records are not read"
            );
            return Stamp::Lost;
        };
        drop(bytes);
        let changed = ChangedTriangles::between(
            &baseline,
            &current.boxes,
            extent(&baseline).max(extent(&current.boxes)),
        );
        let share = ChangedShare::of(&changed, baseline.len());
        // Only the folds that resolve otherwise through the snapshot than in
        // this build are kept; the baseline and its fold table go here.
        let baseline_folds = fold_table(baseline.iter().map(|t| (triangle_fold(t.id), t.id)));
        drop(baseline);
        let mut moved: FoldTable<u32> = HashMap::new();
        for (&fold, &owner) in &baseline_folds {
            let then = owner.and_then(|id| current.offset_of_id(id));
            if then != current.offset_of_fold(fold) {
                moved.insert(fold, then);
            }
        }
        for &fold in current.by_fold.keys() {
            if !baseline_folds.contains_key(&fold) && current.offset_of_fold(fold).is_some() {
                moved.insert(fold, None);
            }
        }
        Stamp::Since(Arc::new(StampDiff {
            changed,
            share,
            moved,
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

    // A stamp keeps only the folds whose resolution moved, yet resolves
    // every fold as its snapshot named it: one triangle removed, one added,
    // and the survivors at new offsets.
    #[test]
    fn a_stamp_resolves_each_fold_as_its_snapshot_named_it_keeping_only_the_change() {
        let id = |geometry: u128| StableTriangleId {
            face: StableFaceId {
                geometry,
                variant: 0,
            },
            ordinal: 0,
        };
        let boxes = |ids: &[u128]| -> Vec<TriangleBox> {
            ids.iter()
                .enumerate()
                .map(|(at, &geometry)| TriangleBox {
                    id: id(geometry),
                    offset: 3 * at as u32,
                    min: [at as f32; 3],
                    max: [at as f32 + 1.0; 3],
                })
                .collect()
        };
        let then = CurrentGeometry::of_boxes(boxes(&[1, 2, 3, 5]));
        let now = CurrentGeometry::of_boxes(boxes(&[4, 1, 2, 5]));
        let dir = tempfile::tempdir().unwrap();
        let cache = StageCache::new(dir.path()).unwrap();
        assert!(file_snapshot(&cache, &then));
        let stamp = Snapshots::default().stamp(&cache, &now, then.stamp());
        let Stamp::Since(diff) = &stamp else {
            panic!("the snapshot reads back");
        };
        assert_eq!(diff.moved.len(), 1, "only the added triangle's fold");
        for t in then.boxes.iter().chain(&now.boxes) {
            let fold = triangle_fold(t.id);
            let named = then
                .boxes
                .iter()
                .find(|b| triangle_fold(b.id) == fold)
                .and_then(|b| now.offset_of_id(b.id));
            assert_eq!(stamp.resolve(&now, fold), named, "{:?}", t.id);
        }
    }
}
