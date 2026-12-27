//! Controller-to-renderer handoff for streamed lightmap cell blocks.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use postretro_level_format::lightmap::LightmapBlockPayload;
use postretro_level_format::lightmap_pool::PerPool;

use super::lightmap_stream_error;
use crate::drain_bounds::{DrainBounds, LightmapLeft};
use crate::prl::PrlLoadError;

/// Developer/test selection. `AllResident` loads every block at install: the
/// parity baseline and the fallback when streaming is unavailable, mirroring
/// SH's `off`. `Stream` is the default for a level with a usable id-51 set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightmapStreamingMode {
    AllResident,
    Stream,
}

/// Why a block is targeted. Declaration order is refusal order: the renderer
/// may refuse or evict only `Band` blocks under pool pressure. `Mandatory`
/// (within lead L of the camera cell, or a pinned cluster's cell) and
/// `Visible` (drawn this frame but outside the baked set) are never refused;
/// the pool grows to hold them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LightmapBlockClass {
    Mandatory,
    Visible,
    Band,
}

/// One block's current target state. `lead` is the smallest id-51 lead (id-46
/// fixed point) that makes the block's cell mandatory from the camera cell,
/// or 0 for visible and pinned blocks. Under pressure the renderer evicts
/// `Band` blocks farthest lead first.
///
/// A baked band lead is past lead L, so never 0: `Band` with lead 0 is a block
/// only an optional planar mirror draws. It seats ahead of the rest of the
/// band, may take their place, and is the last of them evicted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LightmapTarget {
    pub block: u32,
    pub class: LightmapBlockClass,
    pub lead: u32,
}

/// A read lightmap/shadowmask pair, owned by the controller until the renderer
/// reports an outcome. The pair installs whole or not at all, and an absent
/// plane in its payload is an empty one.
#[derive(Debug)]
pub struct PreparedLightmapBlock {
    pub generation: u64,
    pub content_tag: [u8; 32],
    pub block: u32,
    pub payload: LightmapBlockPayload,
}

/// Bounded renderer handoff, built once per drain by the controller.
///
/// The controller owns demand, reads and the shared drain budget (which
/// admitted `ready`). The renderer owns placement: allocation, band eviction
/// under pressure, in-place repack through the spare layer, growth, and
/// retirement. It reports what actually happened in [`LightmapDrainOutcome`].
///
/// `target_set` and `target_remove` are deltas against the targets the
/// renderer last accepted; `target_reset` replaces them wholesale (first drain
/// of a generation, or after a reset). A block leaving every target is freed
/// at this drain. A play batch carries a counted slice of target changes; the
/// renderer applies every one in its drain, removes before sets.
#[derive(Debug, Default)]
pub struct LightmapDrainBatch {
    pub generation: u64,
    pub content_tag: [u8; 32],
    pub target_reset: Option<Vec<LightmapTarget>>,
    /// New or reclassified targets, sorted by block id, unique.
    pub target_set: Vec<LightmapTarget>,
    /// Blocks leaving every target, sorted by block id, unique.
    pub target_remove: Vec<u32>,
    /// Every pair this batch places: those admitted by the shared drain
    /// budget this drain, the waiters that sat out a level hold, and the
    /// `cut` pairs; the last two ride uncharged.
    pub ready: Vec<PreparedLightmapBlock>,
    /// The pairs of `ready` that waited out the level's hold, whether a held
    /// outcome handed them back or the frame budget cut them and they were
    /// still queued when the hold began. They ride this batch uncharged,
    /// outside the shared drain budget. Sorted by block id, unique, each one
    /// of `ready`.
    pub waiters: Vec<u32>,
    /// The pairs of `ready` the renderer's frame budget cut in an earlier
    /// drain, oldest cut first. They ride uncharged, outside the shared drain
    /// budget, and the renderer places them, on its time budget, ahead of
    /// newly admitted pairs. Each is one of `ready` and none is a waiter.
    pub cut: Vec<u32>,
    /// What the drain may spend and land.
    pub bounds: DrainBounds<LightmapLeft>,
}

impl LightmapDrainBatch {
    /// Validate identity and structure against the level's block count before
    /// either side mutates state. Counts and sizes are controller policy.
    pub fn validate_contract(
        &self,
        block_count: u32,
        content_tag: [u8; 32],
    ) -> Result<(), PrlLoadError> {
        if self.generation == 0 {
            return Err(lightmap_stream_error(
                "drain batch generation must be nonzero",
            ));
        }
        if self.content_tag != content_tag {
            return Err(lightmap_stream_error(
                "drain batch content tag does not match the level",
            ));
        }
        if let Some(reset) = &self.target_reset {
            validate_sorted_targets(reset, block_count, "target reset")?;
        }
        validate_sorted_targets(&self.target_set, block_count, "target-set")?;
        validate_sorted_blocks(&self.target_remove, block_count, "target-remove")?;
        let set_blocks: Vec<u32> = self.target_set.iter().map(|t| t.block).collect();
        if sorted_lists_intersect(&set_blocks, &self.target_remove) {
            return Err(lightmap_stream_error(
                "target-set and target-remove must not name the same block",
            ));
        }
        let mut ready = std::collections::BTreeSet::new();
        for prepared in &self.ready {
            if prepared.generation != self.generation || prepared.content_tag != self.content_tag {
                return Err(lightmap_stream_error(
                    "ready block identity does not match drain batch",
                ));
            }
            if prepared.block >= block_count {
                return Err(lightmap_stream_error(
                    "ready block id exceeds the level's block count",
                ));
            }
            if !ready.insert(prepared.block) {
                return Err(lightmap_stream_error(
                    "drain batch contains more than one ready pair for a block",
                ));
            }
        }
        validate_sorted_blocks(&self.waiters, block_count, "waiters")?;
        if self.waiters.iter().any(|block| !ready.contains(block)) {
            return Err(lightmap_stream_error(
                "a waiter carries no ready pair in its drain batch",
            ));
        }
        let mut cut = std::collections::BTreeSet::new();
        for &block in &self.cut {
            if !ready.contains(&block) {
                return Err(lightmap_stream_error(
                    "a cut pair carries no ready pair in its drain batch",
                ));
            }
            if self.waiters.binary_search(&block).is_ok() {
                return Err(lightmap_stream_error("a cut pair is also a waiter"));
            }
            if !cut.insert(block) {
                return Err(lightmap_stream_error("a cut pair repeats"));
            }
        }
        Ok(())
    }

    /// The target units the batch carries: its reset's targets, its sets
    /// and its removes. The renderer applies every one in its drain, so an
    /// outcome reports this many applied.
    pub fn target_units(&self) -> usize {
        self.target_reset.as_ref().map_or(0, Vec::len)
            + self.target_set.len()
            + self.target_remove.len()
    }

    /// Whether the batch carries anything for the pools: a target change or
    /// a pair. A held renderer takes only a batch that carries nothing.
    pub fn carries_work(&self) -> bool {
        self.target_reset.is_some()
            || !self.target_set.is_empty()
            || !self.target_remove.is_empty()
            || !self.ready.is_empty()
    }
}

/// One pool's shape after a drain, for controller prefetch gating and
/// diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PoolReport {
    /// Layers of the pool's active generation.
    pub layers: u32,
    /// Texels free in the pool, leaving out room reserved for mandatory and
    /// visible targets: the room band prefetch may still fill. The controller
    /// requests band reads only against this headroom, less the pairs it
    /// holds with no room reserved; the renderer's refusal stays authoritative.
    pub band_headroom_texels: u64,
    /// Whether this drain repacked the pool in place, or grew a new generation.
    /// A growth is demand the compiled bound does not model: the controller,
    /// which holds the camera cell, warns on it by name. A planned regrow is
    /// none.
    pub repacked: bool,
    pub grew: bool,
    /// Whether a retiring generation is still awaiting submitted-work-done.
    pub retiring: bool,
}

/// Both pools after a drain: each has its own headroom, because a pair needs
/// room in both and the one short of it is the one it waits on.
pub type LightmapPoolReport = PerPool<PoolReport>;

/// A band pair turned away whole: the pools it found no room in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LightmapRefusal {
    pub block: u32,
    pub short: PerPool<bool>,
}

/// Renderer-to-controller ownership return.
#[derive(Debug, Default)]
pub struct LightmapDrainOutcome {
    /// Pairs whose batch landed this drain, whichever drain placed them;
    /// sampleable from this drain on.
    pub installed: Vec<u32>,
    /// Pairs of this drain's batch given room, whose batch has yet to land:
    /// misses until a later outcome names them installed.
    pub placed: Vec<u32>,
    /// Band pairs that did not fit the pool. Their payloads are dropped;
    /// the controller must not re-request them until the pool that turned
    /// them away has room.
    pub refused: Vec<LightmapRefusal>,
    /// Pairs the renderer could not place yet. Returned owned. Under a
    /// [`held`](Self::held) outcome they wait for the hold to end, and ride
    /// the first batch after it. Otherwise the cause is a mandatory block
    /// waiting on a retiring pool (a counted transient miss), a pool that
    /// cannot grow past the device's array-layer limit (which lasts until
    /// demand falls), a pair waiting on a spread reset clear or on a growth
    /// chain, or the frame budget: every pair of [`cut`](Self::cut) is also
    /// here.
    pub deferred: Vec<PreparedLightmapBlock>,
    /// The deferred pairs the renderer's frame budget did not reach,
    /// mandatory or visible, in the order the drain would have placed them:
    /// each is also in `deferred`, owned back. Not a deferral by the pool:
    /// the controller neither offers nor charges them again. Under a
    /// [`held`](Self::held) outcome they wait the hold out as its waiters.
    pub cut: Vec<u32>,
    /// Band pairs the frame budget did not reach, sorted. Their payloads are
    /// dropped; the controller releases each, its permit and in-hand bytes
    /// returned, to be read again.
    pub band_cut: Vec<u32>,
    /// Pairs whose payload could not fill their block at install (a contract
    /// violation, not pressure). Payloads are dropped and entries stay
    /// non-resident; any class may land here. The controller treats them as
    /// failed reads.
    pub failed: Vec<u32>,
    /// Blocks actually released: removed targets, and band blocks evicted to
    /// make room for mandatory work. One evicted while its own batch was out
    /// is named in the outcome that installs it: apply `installed` first.
    pub evicted: Vec<u32>,
    /// Pool items that newly hold reserved room: a block id in the lightmap
    /// pool, a [`mask_item`] in the mask pool, so one plane can hold room
    /// without the other. `pool`'s headroom already leaves it out, so a pair
    /// in hand for one of them is not charged against it again. Reservation
    /// writes no table entry; these blocks stay misses.
    ///
    /// [`mask_item`]: postretro_level_format::lightmap_pool::mask_item
    pub room_reserved: PerPool<Vec<u32>>,
    /// Pool items that held reserved room and no longer do.
    pub room_returned: PerPool<Vec<u32>>,
    pub pool: LightmapPoolReport,
    /// The level's pools hold still after this drain: a repack is out, and
    /// until an outcome reports otherwise the renderer takes only batches
    /// that carry no target and no pair.
    pub held: bool,
    /// What holds them is a planned resize of a pool, which no demand asked
    /// for: only of a [`held`](Self::held) outcome.
    pub held_for_resize: bool,
    /// A pool growth is sized and its caller makes it wait, the level not
    /// held: the pairs it would seat stay misses until it begins.
    pub growth_waits: bool,
    /// The batch's target units the renderer applied: every unit it was
    /// sent, whatever its clock read ([`LightmapDrainBatch::target_units`]).
    pub target_units_applied: usize,
    /// Frame-thread nanoseconds the renderer spent applying them, on the
    /// apply clock, which is separate from the drain budget's clock: the wall
    /// clock in play, a fixed price a unit in the harnesses. 0 when it
    /// applied none. The controller sizes its play slices from the cost a
    /// unit (the estimator in the engine's `lightmap_streaming/slice_cost.rs`).
    pub target_apply_ns: u64,
}

impl LightmapDrainOutcome {
    /// Check the applied target units against the `sent` units of the batch
    /// it answers, before the controller changes any state: the renderer
    /// applies every unit it is sent, so applied equals sent, and no time is
    /// spent applying none.
    pub fn validate_applied(&self, sent: usize) -> Result<(), PrlLoadError> {
        if self.target_units_applied != sent {
            return Err(lightmap_stream_error(format!(
                "the renderer applied {} target units of the {sent} its batch carried",
                self.target_units_applied
            )));
        }
        if sent == 0 && self.target_apply_ns != 0 {
            return Err(lightmap_stream_error(
                "an outcome that applied no target unit reports time applying them",
            ));
        }
        Ok(())
    }
}

fn sorted_lists_intersect(left: &[u32], right: &[u32]) -> bool {
    let (mut l, mut r) = (0, 0);
    while l < left.len() && r < right.len() {
        match left[l].cmp(&right[r]) {
            std::cmp::Ordering::Less => l += 1,
            std::cmp::Ordering::Greater => r += 1,
            std::cmp::Ordering::Equal => return true,
        }
    }
    false
}

fn validate_sorted_targets(
    targets: &[LightmapTarget],
    block_count: u32,
    label: &'static str,
) -> Result<(), PrlLoadError> {
    if targets.iter().any(|t| t.block >= block_count) {
        return Err(lightmap_stream_error(format!(
            "{label} contains an out-of-range block id"
        )));
    }
    if targets
        .windows(2)
        .any(|pair| pair[0].block >= pair[1].block)
    {
        return Err(lightmap_stream_error(format!(
            "{label} must be sorted by block id and deduplicated"
        )));
    }
    Ok(())
}

fn validate_sorted_blocks(
    blocks: &[u32],
    block_count: u32,
    label: &'static str,
) -> Result<(), PrlLoadError> {
    if blocks.iter().any(|&b| b >= block_count) {
        return Err(lightmap_stream_error(format!(
            "{label} contains an out-of-range block id"
        )));
    }
    if blocks.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(lightmap_stream_error(format!(
            "{label} must be sorted and deduplicated"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(block: u32, class: LightmapBlockClass) -> LightmapTarget {
        LightmapTarget {
            block,
            class,
            lead: 0,
        }
    }

    fn batch() -> LightmapDrainBatch {
        LightmapDrainBatch {
            generation: 3,
            content_tag: [7; 32],
            target_set: vec![
                target(1, LightmapBlockClass::Mandatory),
                target(4, LightmapBlockClass::Band),
            ],
            target_remove: vec![2],
            ..Default::default()
        }
    }

    #[test]
    fn lightmap_drain_contract_accepts_sorted_disjoint_deltas() {
        batch().validate_contract(8, [7; 32]).unwrap();
    }

    #[test]
    fn lightmap_drain_contract_rejects_identity_range_order_and_overlap() {
        let mut b = batch();
        b.generation = 0;
        assert!(b.validate_contract(8, [7; 32]).is_err());
        assert!(batch().validate_contract(8, [8; 32]).is_err());
        assert!(batch().validate_contract(4, [7; 32]).is_err());

        let mut unsorted = batch();
        unsorted.target_set.reverse();
        assert!(unsorted.validate_contract(8, [7; 32]).is_err());

        let mut overlap = batch();
        overlap.target_remove = vec![4];
        assert!(overlap.validate_contract(8, [7; 32]).is_err());

        let mut twice = batch();
        for _ in 0..2 {
            twice.ready.push(PreparedLightmapBlock {
                generation: 3,
                content_tag: [7; 32],
                block: 1,
                payload: LightmapBlockPayload::default(),
            });
        }
        assert!(twice.validate_contract(8, [7; 32]).is_err());
    }

    fn prepared(block: u32) -> PreparedLightmapBlock {
        PreparedLightmapBlock {
            generation: 3,
            content_tag: [7; 32],
            block,
            payload: LightmapBlockPayload::default(),
        }
    }

    // A waiter names a pair the batch carries, once, in block order.
    #[test]
    fn lightmap_drain_contract_takes_waiters_only_among_the_ready_pairs() {
        let mut b = batch();
        b.ready = vec![prepared(5), prepared(3)];
        b.waiters = vec![3, 5];
        b.validate_contract(8, [7; 32]).unwrap();
        assert!(b.carries_work());

        for waiters in [vec![5, 3], vec![3, 3], vec![6], vec![9]] {
            let mut bad = batch();
            bad.ready = vec![prepared(5), prepared(3)];
            bad.waiters = waiters.clone();
            assert!(bad.validate_contract(8, [7; 32]).is_err(), "{waiters:?}");
        }
        let empty = LightmapDrainBatch {
            generation: 3,
            content_tag: [7; 32],
            ..Default::default()
        };
        assert!(!empty.carries_work());
    }

    // A cut pair names a pair the batch carries, once, and is no waiter;
    // its order is the controller's, oldest cut first, not block order.
    #[test]
    fn lightmap_drain_contract_takes_cut_pairs_only_among_ready_and_apart_from_waiters() {
        let mut b = batch();
        b.ready = vec![prepared(5), prepared(3), prepared(6)];
        b.waiters = vec![3];
        b.cut = vec![6, 5];
        b.validate_contract(8, [7; 32]).unwrap();

        for cut in [vec![7], vec![3], vec![5, 5]] {
            let mut bad = batch();
            bad.ready = vec![prepared(5), prepared(3), prepared(6)];
            bad.waiters = vec![3];
            bad.cut = cut.clone();
            assert!(bad.validate_contract(8, [7; 32]).is_err(), "{cut:?}");
        }
    }

    // Applied equals sent: an outcome answers its batch's every target
    // unit, reset, sets and removes, and spends no time applying none.
    #[test]
    fn lightmap_outcome_applies_every_unit_its_batch_carried() {
        let mut b = batch();
        b.target_reset = Some(vec![target(0, LightmapBlockClass::Visible)]);
        assert_eq!(b.target_units(), 4);
        let applied = |units, ns| LightmapDrainOutcome {
            target_units_applied: units,
            target_apply_ns: ns,
            ..Default::default()
        };
        applied(4, 900).validate_applied(b.target_units()).unwrap();
        applied(4, 0).validate_applied(4).unwrap();
        applied(0, 0).validate_applied(0).unwrap();
        assert!(applied(3, 900).validate_applied(4).is_err(), "one short");
        assert!(applied(5, 900).validate_applied(4).is_err(), "one over");
        assert!(applied(0, 1).validate_applied(0).is_err(), "time for none");
    }

    #[test]
    fn block_classes_order_refusable_band_last() {
        assert!(LightmapBlockClass::Mandatory < LightmapBlockClass::Visible);
        assert!(LightmapBlockClass::Visible < LightmapBlockClass::Band);
    }
}
