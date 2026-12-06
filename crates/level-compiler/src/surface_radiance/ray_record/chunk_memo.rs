// The SH ray-chunk memo: a record chunk's summed outputs per pass, keyed on its records and the source its faces hold.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// IP guard (owner): a bake-only memo of summed values, shaped like the id-34
// volume entry. An entry holds a patch bucket's gathered values for one
// later bounce, or a probe brick's coefficients, moments and depth-tile
// candidates; no per-light value, no hit list and no digest. Its key folds
// digests recomputed every build. Nothing that writes PRL reads it.

mod entry;
mod key;
#[cfg(test)]
mod scan_tests;

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::super::patches::PatchSet;
use super::session::RecordSession;
use crate::cache::{CacheKey, StageCache};
use crate::sh_bake::{ProbeGridLayout, RaytracingCtx};

pub(crate) use entry::{
    StoredMoments, StoredProbe, brick_entry_bytes, decode_brick, decode_patch, encode_brick,
    encode_patch, patch_entry_bytes,
};
use key::face_sources_bytes;
pub(crate) use key::{ChunkKeyBase, FaceSources, ReadSides};
use key::{key_base_heap_bytes, patch_bucket_base, probe_brick_base};

/// Build-cache stage id of one record chunk's evaluated outputs for one pass.
pub(crate) const SH_RAY_CHUNK_STAGE_ID: &str = "sh_ray_chunk";
/// Bump when an entry's layout or the chunk key's own construction changes.
/// A change to the gather code a key does not fold bumps
/// `SH_BASE_VOLUME_STAGE_VERSION` instead; the key folds that, so the chunk
/// memo re-keys with the volume. The key folds the tracer epoch, the fixed
/// rays and their constants (`ray_record::record::ray_constants_digest`), the
/// patch lookup, the volume stage version and, for a probe brick, the depth
/// tiles' constants.
///
/// v1: a patch bucket's gathered value per patch for one later bounce; a
/// probe brick's coefficients, moments and depth-tile candidate per probe.
pub(crate) const SH_RAY_CHUNK_STAGE_VERSION: u32 = 1;

/// The kind the test ledger counts the memo's keys and payloads under.
#[cfg(test)]
pub(crate) const MEMO_KIND: &str = "ray-chunk memo";

/// The entry a key input names.
pub(crate) fn chunk_memo_key(input: &[u8; 32]) -> CacheKey {
    CacheKey::new(SH_RAY_CHUNK_STAGE_ID, SH_RAY_CHUNK_STAGE_VERSION, input)
}

/// Which pass a chunk's entry answers for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ChunkPass {
    /// Later bounce `n`, 0 the first.
    LaterBounce(u32),
    ProbeGather,
}

impl ChunkPass {
    const COUNT: usize = super::super::bounce::LATER_BOUNCE_COUNT as usize + 1;

    fn slot(self) -> usize {
        match self {
            Self::LaterBounce(bounce) => bounce as usize,
            Self::ProbeGather => Self::COUNT - 1,
        }
    }

    /// The pass as its entries' keys fold it.
    fn key_tag(self) -> u32 {
        self.slot() as u32
    }

    /// The sides a pass reads where its rays hit.
    pub(crate) fn sides(self) -> ReadSides {
        match self {
            Self::LaterBounce(0) | Self::ProbeGather => ReadSides::Both,
            Self::LaterBounce(_) => ReadSides::Front,
        }
    }
}

/// One pass's chunk count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PassCounts {
    pub(crate) hits: u64,
    pub(crate) misses: u64,
}

/// What the memo served and cost one build.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChunkMemoReport {
    /// Per pass: the later bounces in order, then the probe gather.
    pub(crate) passes: [PassCounts; ChunkPass::COUNT],
    pub(crate) entries_written: u64,
    /// Time spent building keys, summed over workers: chunk bases and pass
    /// keys.
    pub(crate) keyed: Duration,
    /// Time spent digesting every face's source, summed over passes.
    pub(crate) face_sources: Duration,
    /// Test only: every chunk's outcome as (pass, bucket or brick
    /// coordinate, hit), sorted.
    #[cfg(test)]
    pub(crate) outcomes: Vec<(ChunkPass, [i32; 3], bool)>,
}

impl ChunkMemoReport {
    #[cfg(test)]
    pub(crate) fn pass(&self, pass: ChunkPass) -> PassCounts {
        self.passes[pass.slot()]
    }

    /// The `[cache]` line of a build that kept records.
    pub(crate) fn log(&self) {
        let passes: Vec<String> = self
            .passes
            .iter()
            .enumerate()
            .filter(|(_, counts)| counts.hits + counts.misses > 0)
            .map(|(slot, counts)| {
                let name = if slot + 1 == ChunkPass::COUNT {
                    "probe gather".to_owned()
                } else {
                    format!("later bounce {}", slot + 1)
                };
                format!("{name} {} hit, {} missed", counts.hits, counts.misses)
            })
            .collect();
        log::info!(
            "[cache] sh_ray_chunk: {}; {} entries written; keys {:.1} ms (CPU, summed over \
             workers), face sources {:.1} ms (wall)",
            if passes.is_empty() {
                "no chunk".to_owned()
            } else {
                passes.join("; ")
            },
            self.entries_written,
            self.keyed.as_secs_f64() * 1e3,
            self.face_sources.as_secs_f64() * 1e3,
        );
    }
}

/// The memo as one SH bake reads and writes it, with what it served.
pub(crate) struct ChunkMemo<'a> {
    cache: &'a StageCache,
    tally: Mutex<Tally>,
}

#[derive(Default)]
struct Tally {
    report: ChunkMemoReport,
    /// Every entry this build read or wrote, by key input: what the id-34
    /// volume lists, so a volume hit keeps them for the next edit.
    used: Vec<[u8; 32]>,
}

impl<'a> ChunkMemo<'a> {
    /// The memo over `cache` for a build of `patch_buckets` buckets and
    /// `probe_bricks` bricks.
    pub(crate) fn new(cache: &'a StageCache, patch_buckets: usize, probe_bricks: usize) -> Self {
        let used = Vec::with_capacity(patch_buckets * (ChunkPass::COUNT - 1) + probe_bricks);
        Self {
            cache,
            tally: Mutex::new(Tally {
                report: ChunkMemoReport::default(),
                used,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Tally> {
        self.tally
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The entry under `input`, decoded by `decode`, or `None` on a miss.
    /// An entry that does not decode warns and misses. Counts the outcome
    /// for `pass` at `coord`, and a hit as use.
    pub(crate) fn get<T>(
        &self,
        pass: ChunkPass,
        coord: [i32; 3],
        input: &[u8; 32],
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Option<T> {
        let entry = self.cache.get(&chunk_memo_key(input)).and_then(|bytes| {
            #[cfg(test)]
            let _payload = crate::live_bytes::hold_vec(MEMO_KIND, &bytes);
            let decoded = decode(&bytes);
            if decoded.is_none() {
                log::warn!("[cache] corrupt sh_ray_chunk entry, re-evaluating its chunk");
            }
            decoded
        });
        let mut tally = self.lock();
        let counts = &mut tally.report.passes[pass.slot()];
        if entry.is_some() {
            counts.hits += 1;
        } else {
            counts.misses += 1;
        }
        #[cfg(test)]
        tally.report.outcomes.push((pass, coord, entry.is_some()));
        #[cfg(not(test))]
        let _ = coord;
        if entry.is_some() {
            tally.used.push(*input);
        }
        entry
    }

    /// File `payload` under `input`.
    pub(crate) fn put(&self, input: &[u8; 32], payload: &[u8]) {
        self.cache.put(&chunk_memo_key(input), payload);
        let mut tally = self.lock();
        tally.report.entries_written += 1;
        tally.used.push(*input);
    }

    fn note_keyed(&self, spent: Duration) {
        self.lock().report.keyed += spent;
    }

    /// The key input of a chunk's entry for `pass`, reading `sources`.
    pub(crate) fn pass_key(
        &self,
        pass: ChunkPass,
        base: &ChunkKeyBase,
        sources: &FaceSources,
    ) -> [u8; 32] {
        let started = Instant::now();
        let input = base.pass_key(pass, sources);
        self.note_keyed(started.elapsed());
        input
    }

    pub(crate) fn note_face_sources(&self, spent: Duration) {
        self.lock().report.face_sources += spent;
    }

    /// The build's report and every entry it used, sorted, once each.
    pub(crate) fn finish(self) -> (ChunkMemoReport, Vec<[u8; 32]>) {
        let Tally { report, mut used } = self
            .tally
            .into_inner()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        used.sort_unstable();
        used.dedup();
        #[cfg(test)]
        let report = {
            let mut report = report;
            report.outcomes.sort_unstable();
            report
        };
        (report, used)
    }
}

/// A patch bucket's key base and the order its outputs are stored in.
pub(crate) struct BucketKey {
    pub(crate) base: ChunkKeyBase,
    /// Member positions, in stored order.
    pub(crate) order: Box<[u32]>,
}

/// Each patch bucket's [`BucketKey`], built at the first later bounce and
/// read by the rest; dropped with the last of them.
pub(crate) struct BucketKeys {
    items: Vec<OnceLock<BucketKey>>,
    #[cfg(test)]
    held: Mutex<Vec<crate::live_bytes::Held>>,
}

impl BucketKeys {
    pub(crate) fn new(items: usize) -> Self {
        let items: Vec<OnceLock<BucketKey>> = (0..items).map(|_| OnceLock::new()).collect();
        Self {
            #[cfg(test)]
            held: Mutex::new(vec![crate::live_bytes::hold_vec(MEMO_KIND, &items)]),
            items,
        }
    }

    /// Keep bucket `item`'s key; a bucket keeps its first.
    pub(crate) fn keep(&self, item: usize, key: BucketKey) -> &BucketKey {
        #[cfg(test)]
        let bytes = key_base_heap_bytes(key.base.face_count() as u64).unwrap_or(0)
            + (key.order.len() * size_of::<u32>()) as u64;
        let kept = self.items[item].get_or_init(|| key);
        #[cfg(test)]
        self.held
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(crate::live_bytes::hold(MEMO_KIND, bytes));
        kept
    }

    pub(crate) fn get(&self, item: usize) -> Option<&BucketKey> {
        self.items[item].get()
    }
}

/// Host bytes the build's [`BucketKeys`] hold at most over `buckets`
/// buckets of `patches` patches and `rays` patch rays: per bucket its slot
/// and base, per patch its stored position, and per ray at most one named
/// face (a record names one face unless its 32-bit value is shared, which
/// a handful of a map's triangles' are).
pub(crate) fn bucket_keys_bytes(buckets: u64, patches: u64, rays: u64) -> Option<u64> {
    buckets
        .checked_mul(size_of::<OnceLock<BucketKey>>() as u64)?
        .checked_add(patches.checked_mul(size_of::<u32>() as u64)?)?
        .checked_add(key_base_heap_bytes(rays)?)
}

impl RecordSession<'_> {
    /// Patch bucket `item`'s key from this build's `records`, members in
    /// plan order.
    pub(crate) fn patch_key(
        &self,
        ctx: &RaytracingCtx<'_>,
        patches: &PatchSet,
        item: usize,
        records: &[u32],
    ) -> BucketKey {
        let started = Instant::now();
        let (base, order) = patch_bucket_base(
            self.geometry,
            ctx.bounce_materials,
            patches,
            &self.resolver,
            &self.patch_plan[item].members,
            records,
        );
        self.memo.note_keyed(started.elapsed());
        BucketKey { base, order }
    }

    /// Probe brick `item`'s key base from this build's `records`, valid
    /// members in brick order, for a gather keeping `tile_cap` tiles.
    pub(crate) fn probe_key(
        &self,
        patches: &PatchSet,
        layout: &ProbeGridLayout,
        tile_cap: u32,
        item: usize,
        records: &[u32],
    ) -> ChunkKeyBase {
        let started = Instant::now();
        let base = probe_brick_base(
            self.geometry,
            patches,
            &self.resolver,
            layout,
            self.probe_spacing(),
            tile_cap,
            &self.probe_plan[item].members,
            records,
            self.probe_rays.per_probe(),
        );
        self.memo.note_keyed(started.elapsed());
        base
    }
}

/// On a volume hit, count every memo entry the volume lists as this build's
/// use: the hit stands in for the chunks it was gathered from, so the next
/// prune keeps them for the next edit.
pub(crate) fn mark_listed(cache: &StageCache, inputs: &[[u8; 32]]) {
    for input in inputs {
        cache.mark_used(&chunk_memo_key(input));
    }
}

/// Host bytes the ray-chunk memo holds through the later bounces beside
/// the session's items: one pass's face sources over `faces` faces, the
/// buckets' keys ([`bucket_keys_bytes`]) and the list of entries used
/// ([`used_list_bytes`]). The probe gather holds the face sources and the
/// list alone. `None` on overflow.
pub(crate) fn memo_bounce_bytes(
    faces: u64,
    patch_buckets: u64,
    patches: u64,
    patch_rays: u64,
    probe_bricks: u64,
) -> Option<u64> {
    face_sources_bytes(faces)?
        .checked_add(bucket_keys_bytes(patch_buckets, patches, patch_rays)?)?
        .checked_add(used_list_bytes(patch_buckets, probe_bricks)?)
}

/// [`memo_bounce_bytes`] in the probe gather: the face sources and the
/// list of entries used.
pub(crate) fn memo_gather_bytes(faces: u64, patch_buckets: u64, probe_bricks: u64) -> Option<u64> {
    face_sources_bytes(faces)?.checked_add(used_list_bytes(patch_buckets, probe_bricks)?)
}

/// Host bytes the list of every entry a build uses holds: one key input per
/// chunk per pass, for `patch_buckets` buckets over the later bounces and
/// `probe_bricks` bricks.
pub(crate) fn used_list_bytes(patch_buckets: u64, probe_bricks: u64) -> Option<u64> {
    patch_buckets
        .checked_mul(ChunkPass::COUNT as u64 - 1)?
        .checked_add(probe_bricks)?
        .checked_mul(size_of::<[u8; 32]>() as u64)
}
