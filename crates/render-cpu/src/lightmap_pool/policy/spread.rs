// A repack spread across drains: its copies a bounded slice per drain, each block repointed as its copy lands.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// The drain that plans a repack moves the model to the finished layout, as a
// drain always has: allocators, reserved room and band drops all final. When
// the plan's copies pass the per-drain bound, that drain then sets each moved
// block's placement back to where its texels are, and it and every later drain
// apply the next slice of copies in planned order, repointing each block as
// its copy lands. So after every slice each table entry addresses texels that
// slice or an earlier one put there, and a block copies whole within one
// slice. Between the first slice and the last nothing allocates, frees or
// lands in either pool, so the finished allocators stand unread while the
// placements catch up with them, and no rect a pending copy reads or writes is
// re-tenanted. The drains of a spread defer their pairs and hold their target
// changes; the first drain after it settles those changes.

use std::collections::HashMap;

use postretro_level_format::lightmap_pool::PoolKind;

use super::super::{BlockPlacement, Slot};
use super::journal::{half_at, halves_of};
use super::plan::{EvictionReason, PoolCopy, RepackKind};
use super::{DrainRequest, JournalOp, LightmapPoolModel, Target, placement_of};

/// Copies one drain records across both pools. A repack with more spreads
/// across drains, this many a drain; one with as many or fewer completes in
/// the drain that applies it. About 1.5 ms of GPU work at the 1660 Super's
/// measured 5.7 µs a copy, lightmap's GPU share of a frame.
pub const REPACK_COPIES_PER_DRAIN: usize = 256;

/// One planned copy, the item it moves and that item's finished slot.
#[derive(Debug, Clone, Copy)]
struct Step {
    kind: PoolKind,
    copy: PoolCopy,
    item: u32,
    /// `None` for an item the drain dropped after its pool's repack planned
    /// the copy: the copy still runs, so the hops after it stay valid, and
    /// moves texels no entry reads.
    home: Option<Slot>,
}

/// A repack whose copies span drains, and how far they have applied.
#[derive(Debug)]
pub(super) struct Spread {
    /// Both pools' copies, each pool's in planned order.
    steps: Vec<Step>,
    applied: usize,
    /// A from-empty reset ended it before its last slice.
    abandoned: bool,
}

impl Spread {
    fn ended(&self) -> bool {
        self.abandoned || self.applied == self.steps.len()
    }
}

impl LightmapPoolModel {
    /// Whether a repack's copies are mid-spread: between its first slice and
    /// its last, nothing else reaches either pool.
    pub fn repack_spreading(&self) -> bool {
        self.spread.as_ref().is_some_and(|spread| !spread.ended())
    }

    /// Copies a spreading repack has still to record.
    pub fn repack_copies_left(&self) -> usize {
        self.spread
            .as_ref()
            .filter(|spread| !spread.ended())
            .map_or(0, |spread| spread.steps.len() - spread.applied)
    }

    /// The copies one drain may record, for a test or a harness that slices
    /// small repacks. Production keeps [`REPACK_COPIES_PER_DRAIN`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_repack_copies_per_drain(&mut self, copies: usize) {
        assert!(copies > 0, "a drain records at least one copy");
        self.copies_per_drain = copies;
    }

    /// Copies applied, copies in all, and whether a reset abandoned it: the
    /// spread the last drain left, ended or not.
    #[cfg(test)]
    pub(super) fn spread_progress(&self) -> Option<(usize, usize, bool)> {
        self.spread
            .as_ref()
            .map(|spread| (spread.applied, spread.steps.len(), spread.abandoned))
    }

    /// The last drain's model writes (journal entries) and the blocks it
    /// touched, each of which its table-write pass walked.
    #[cfg(test)]
    pub(super) fn drain_work(&self) -> (usize, usize) {
        (self.journal.len(), self.touched.len())
    }

    /// Blocks whose target change waits for the drain after the spread.
    #[cfg(test)]
    pub(super) fn held_targets(&self) -> &[u32] {
        &self.held_targets
    }

    /// Whether the repacks this drain ran copy more than one drain records.
    /// Counts a downward pass's copies without scheduling them: a drain that
    /// stays within the bound goes on placing pairs, and its eviction of a
    /// block the pass moved drops that block's copies.
    pub(super) fn repack_passes_bound(&self) -> bool {
        let copies: usize = PoolKind::ALL
            .iter()
            .map(|&kind| match self.plan.pools[kind].repack {
                Some(RepackKind::Downward) => self.downward_copy_count(kind),
                Some(RepackKind::Compaction(_)) => self.plan.pools[kind].copies.len(),
                None => 0,
            })
            .sum();
        copies > self.copies_per_drain
    }

    /// Turn the drain's repack copies, every one recorded, into a spread:
    /// each moved block goes back to where its texels are, then the first
    /// slice applies.
    pub(super) fn begin_spread(&mut self) {
        let mut steps = Vec::new();
        for kind in PoolKind::ALL {
            let items = self.copied_items(kind);
            let copies = &self.plan.pools[kind].copies;
            steps.extend(copies.iter().zip(items).map(|(&copy, item)| Step {
                kind,
                copy,
                item,
                home: self.pools[kind].slot(item),
            }));
            self.plan.pools[kind].copies.clear();
        }
        // Newest copy first, so each moved block ends at its first copy's
        // source: where the drain found it.
        for step in steps.iter().rev() {
            if let Some(home) = step.home {
                self.touch(step.kind.block_of(step.item));
                self.repoint(step.kind, step.item, slot_at(step.copy.src, home));
            }
        }
        self.spread = Some(Spread {
            steps,
            applied: 0,
            abandoned: false,
        });
        self.journal.push(JournalOp::BeginSpread);
        self.apply_spread_slice();
    }

    /// Record the spread's next slice and repoint each block a copy of it
    /// lands. Returns whether the spread has ended.
    pub(super) fn apply_spread_slice(&mut self) -> bool {
        let spread = self.spread.take().expect("a repack is spreading");
        debug_assert!(!spread.ended(), "a slice of an ended spread");
        let previous = spread.applied;
        let to = spread.steps.len().min(previous + self.copies_per_drain);
        for step in &spread.steps[previous..to] {
            if let Some(home) = step.home {
                self.touch(step.kind.block_of(step.item));
                let was = self.repoint(step.kind, step.item, slot_at(step.copy.dst, home));
                debug_assert_eq!(placement_of(was), step.copy.src, "a copy reads its block");
            }
            self.plan.pools[step.kind].copies.push(step.copy);
        }
        self.spread = Some(Spread {
            applied: to,
            ..spread
        });
        self.journal.push(JournalOp::SpreadSlice { previous });
        to == self.spread.as_ref().map_or(0, |spread| spread.steps.len())
    }

    /// End a spread before its last slice, for a from-empty reset: each block
    /// a pending copy would still move takes its finished slot, the one its
    /// allocator holds, so the reset's frees name live allocations. Its
    /// texels are not there, but the reset leaves no entry resident.
    pub(super) fn abandon_spread(&mut self) {
        let spread = self.spread.take().expect("a repack is spreading");
        for step in &spread.steps[spread.applied..] {
            let Some(home) = step.home else {
                continue;
            };
            if self.pools[step.kind].slot(step.item) != Some(home) {
                self.touch(step.kind.block_of(step.item));
                self.repoint(step.kind, step.item, home);
            }
        }
        self.spread = Some(Spread {
            abandoned: true,
            ..spread
        });
        self.journal.push(JournalOp::AbandonSpread);
    }

    /// A spread that ended stays through the drain that ended it, so that
    /// drain can still undo; the next drain lets it go.
    pub(super) fn clear_ended_spread(&mut self) {
        if self.spread.as_ref().is_some_and(Spread::ended) {
            self.spread = None;
        }
    }

    /// Undo of [`JournalOp::SpreadSlice`].
    pub(super) fn rewind_spread(&mut self, previous: usize) {
        self.spread
            .as_mut()
            .expect("a sliced repack is spreading")
            .applied = previous;
    }

    /// Undo of [`JournalOp::AbandonSpread`].
    pub(super) fn resume_spread(&mut self) {
        self.spread
            .as_mut()
            .expect("an abandoned spread is kept for its drain")
            .abandoned = false;
    }

    /// A drain while a repack spreads: its targets change and are held, its
    /// pairs install only if already resident and otherwise defer, and the
    /// next slice applies. Walks only the request and the slice.
    pub(super) fn plan_held_drain(&mut self, request: DrainRequest<'_>) {
        self.scratch.holding = true;
        self.apply_targets(request, true);
        self.scratch.never_refused.clear();
        self.scratch.band_ready.clear();
        for &block in request.ready {
            match self.target(block) {
                None => self.refuse_untargeted(block),
                Some(_) if self.is_resident(block) => self.plan.installed.push(block),
                Some(_) => self.plan.deferred.push(block),
            }
        }
        self.apply_spread_slice();
        self.finish();
    }

    /// Set `block`'s target and hold the change for the drain after the
    /// spread: nothing reaches a pool now.
    pub(super) fn hold_target(&mut self, block: u32, target: Option<Target>) {
        let previous = self.targets[block as usize];
        if previous == target {
            return;
        }
        self.journal.push(JournalOp::Target { block, previous });
        self.targets[block as usize] = target;
        self.hold_target_change(block);
    }

    /// A drain while a repack spreads changes `block`'s target alone: its
    /// room, its residency and the demand wait for the first drain after the
    /// spread, which settles every block held here.
    fn hold_target_change(&mut self, block: u32) {
        if !std::mem::replace(&mut self.target_held[block as usize], true) {
            self.held_targets.push(block);
            self.journal.push(JournalOp::HoldTarget { block });
        }
    }

    /// The first drain after a spread: each block whose target changed during
    /// it gives back room it no longer needs and, untargeted, leaves both
    /// pools; then the demand's room is held again.
    pub(super) fn settle_held_targets(&mut self) {
        if self.held_targets.is_empty() {
            return;
        }
        let mut held = std::mem::take(&mut self.held_targets);
        // Sorted, so a drain that undoes its settle and runs again frees in
        // the same order.
        held.sort_unstable();
        for &block in &held {
            self.unhold_target(block);
            let target = self.target(block);
            if !target.is_some_and(|t| !Target::is_band(t)) {
                self.return_room(block);
            }
            if target.is_none() && self.is_resident(block) {
                self.release(block, EvictionReason::Untargeted);
            }
        }
        held.clear();
        self.held_targets = held;
        self.scratch.demand_changed = true;
    }

    /// A from-empty reset frees everything itself: the held changes need no
    /// settling.
    pub(super) fn drop_held_targets(&mut self) {
        while let Some(block) = self.held_targets.pop() {
            self.unhold_target(block);
        }
    }

    fn unhold_target(&mut self, block: u32) {
        self.target_held[block as usize] = false;
        self.journal.push(JournalOp::SettleTarget { block });
    }

    /// Undo of [`JournalOp::HoldTarget`].
    pub(super) fn forget_held_target(&mut self, block: u32) {
        self.target_held[block as usize] = false;
        let popped = self.held_targets.pop();
        debug_assert_eq!(popped, Some(block), "undo replays newest-first");
    }

    /// Undo of [`JournalOp::SettleTarget`].
    pub(super) fn rehold_target(&mut self, block: u32) {
        self.target_held[block as usize] = true;
        self.held_targets.push(block);
    }

    /// The item each of `kind`'s planned copies moves, in order: the copies
    /// replayed from where the drain found each block it touched. A copy
    /// reads one block whole, and rects stay disjoint after every copy, so
    /// a place names one block at a time.
    fn copied_items(&self, kind: PoolKind) -> Vec<u32> {
        let key = |at: BlockPlacement| (at.layer, at.x, at.y);
        let mut at = HashMap::new();
        for touched in &self.touched {
            for half in halves_of(kind) {
                if let Some(start) = touched.start[half] {
                    at.insert(key(placement_of(start)), half_at(touched.block, half).1);
                }
            }
        }
        self.plan.pools[kind]
            .copies
            .iter()
            .map(|copy| {
                let item = at
                    .remove(&key(copy.src))
                    .expect("a copy reads a block the drain touched");
                at.insert(key(copy.dst), item);
                item
            })
            .collect()
    }

    /// Copies a downward pass this drain implies for `kind`, as
    /// [`schedule_repack_copies`](Self::schedule_repack_copies) will record
    /// them: one for a block that changes layer, two for one staged through
    /// the spare.
    fn downward_copy_count(&self, kind: PoolKind) -> usize {
        self.touched
            .iter()
            .filter(|touched| !touched.forgotten)
            .flat_map(|touched| {
                halves_of(kind).filter_map(move |half| {
                    let (_, item) = half_at(touched.block, half);
                    let start = touched.start[half]?;
                    let now = self.pools[kind].slot(item)?;
                    let (src, dst) = (placement_of(start), placement_of(now));
                    (src != dst).then_some(1 + usize::from(src.layer == dst.layer))
                })
            })
            .sum()
    }
}

/// `home`'s item, owner and extent at `place`.
fn slot_at(place: BlockPlacement, home: Slot) -> Slot {
    Slot {
        layer: place.layer,
        x: place.x,
        y: place.y,
        ..home
    }
}
