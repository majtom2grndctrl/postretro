//! The controller's target slices: which target changes a batch carries, in
//! one counted order, and which pairs wait for a later slice.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool: Hold, Reset)

use postretro_level_loader::{LightmapDrainBatch, LightmapTarget};

use super::*;

// Target units a batch's choice took, deltas and reset targets alike, for
// the proof that a batch costs its own slice, never a walk of the pending
// backlog or of every target.
#[cfg(test)]
thread_local!(static TARGET_WALK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });

#[cfg(test)]
pub(super) fn target_walk() -> u64 {
    TARGET_WALK.with(std::cell::Cell::get)
}

#[cfg(test)]
fn count_target_walk(units: usize) {
    TARGET_WALK.with(|walk| walk.set(walk.get() + units as u64));
}

/// Target units a play batch carries until the renderer's cost a unit is
/// measured, and what the slice allotment buys at the slower target's
/// measured cost (`slice_cost.rs`). A unit is one block's target change, a
/// set or a remove, whether it is a delta against what the renderer last
/// accepted or an unsent target of the current reset: the renderer applies
/// each the same way. Play slices then follow the measured cost. Settling
/// and capture's synchronous preload lift the size and send every unit:
/// Settling presents no world frame, and a whole reset reserves its room in
/// one pass. Only the walk harness's slice-count lever, in test builds, pins
/// a play size.
pub(crate) const TARGET_UNITS_PER_DRAIN: usize = 256;

/// A unit's place in slice order: removes first, then sets by class
/// (mandatory, visible, band), each by block id. The pending deltas are kept
/// in this order, so a slice takes the first of them without a sort.
pub(super) type UnitKey = (u8, u32);

/// The key past every unit: the slice carries all of them.
const EVERY_UNIT: UnitKey = (u8::MAX, u32::MAX);

fn unit_key(target: Option<BlockTarget>, block: u32) -> UnitKey {
    (target.map_or(0, |target| 1 + target.class as u8), block)
}

/// One drain's chosen units: every outstanding unit keyed at or before
/// `last`. Pending deltas and unsent reset targets compete in that one
/// order, so the delta units are a prefix of the pending set and the reset
/// units a prefix of the unsent targets in class order.
#[derive(Debug, Clone, Copy)]
pub(super) struct TargetSlice {
    /// The unit count it was chosen at.
    count: usize,
    last: UnitKey,
    /// The pending deltas it carries: the pending set's first ones.
    deltas: usize,
}

impl TargetSlice {
    pub(super) fn count(&self) -> usize {
        self.count
    }

    /// Whether `block`, which has a unit outstanding, waits for a later
    /// slice: a pair of it would reach the renderer ahead of its target.
    fn leaves(&self, slot: &BlockSlot, block: u32) -> bool {
        unit_key(slot.target, block) > self.last
    }
}

impl LightmapResidencyController {
    /// Whether `block`'s target differs from what the renderer last
    /// accepted, so a delta must carry it. No block owes one while a reset
    /// is owed, nor one whose unsent target rides its reset slice.
    fn owes_delta(&self, block: u32) -> bool {
        let slot = &self.slots[block as usize];
        !self.reset.owed()
            && !self.reset.is_unsent(block)
            && slot.target.map(|target| target.wire(block)) != slot.sent
    }

    /// Queues `block`'s delta at the key of its current target, or nets it
    /// away: a block whose target is back to what was sent, or that rides an
    /// unsent reset target, leaves the pending set without spending a unit.
    /// `queued_at` is the target its queued delta was keyed by, the one a
    /// retarget replaced, so a class change or a set turned remove moves the
    /// block to its new place in slice order. Call wherever a block's target
    /// or sent target changes outside a slice, so the set and each slot's
    /// `pending_delta` stay netted between drains.
    pub(super) fn requeue_delta(&mut self, block: u32, queued_at: Option<BlockTarget>) {
        let delta = self.owes_delta(block);
        let slot = &mut self.slots[block as usize];
        if slot.pending_delta {
            self.pending_delta.remove(&unit_key(queued_at, block));
        }
        if delta {
            self.pending_delta.insert(unit_key(slot.target, block));
        }
        slot.pending_delta = delta;
    }

    /// Drops every pending delta: a reset is owed again, and it resends
    /// every target. Its work is the pending set, on a failed reset batch
    /// alone.
    pub(super) fn drop_pending_deltas(&mut self) {
        for &(_, block) in &self.pending_delta {
            self.slots[block as usize].pending_delta = false;
        }
        self.pending_delta.clear();
    }

    /// Chooses the next batch's units, at most `count` of them, from the
    /// front of the pending set and of the unsent reset targets. Deltas net
    /// as targets change (`requeue_delta`), so the work is the slice alone,
    /// never the backlog or a walk of every target. Choosing sends nothing,
    /// so the batch that follows sends exactly this choice unless a
    /// retarget or a rollback drops it first.
    pub(super) fn choose_slice(&self, count: usize) -> TargetSlice {
        let mut deltas = self.pending_delta.iter().copied();
        let mut unsent = self
            .reset
            .unsent_in_order()
            .map(|(class, block)| (1 + class as u8, block));
        let (mut next_delta, mut next_unsent) = (deltas.next(), unsent.next());
        let (mut taken, mut taken_deltas, mut last) = (0, 0, None);
        while taken < count {
            let key = match (next_delta, next_unsent) {
                (Some(delta), Some(target)) if delta < target => {
                    next_delta = deltas.next();
                    taken_deltas += 1;
                    delta
                }
                (_, Some(target)) => {
                    next_unsent = unsent.next();
                    target
                }
                (Some(delta), None) => {
                    next_delta = deltas.next();
                    taken_deltas += 1;
                    delta
                }
                (None, None) => break,
            };
            taken += 1;
            last = Some(key);
        }
        #[cfg(test)]
        count_target_walk(taken);
        let more = next_delta.is_some() || next_unsent.is_some();
        TargetSlice {
            count,
            last: match (more, last) {
                (true, Some(last)) => last,
                _ => EVERY_UNIT,
            },
            deltas: taken_deltas,
        }
    }

    /// The chosen slice into `batch`: its deltas as sets and removes, its
    /// reset targets as the reset itself when one is owed, else as sets.
    /// Each unit's previous sent target is recorded for a rollback. The wire
    /// lists stay sorted by block id: slice order decides only which units
    /// go.
    pub(super) fn send_slice(&mut self, slice: TargetSlice, batch: &mut LightmapDrainBatch) {
        let reset = self.reset.owed();
        for _ in 0..slice.deltas {
            let (_, block) = self
                .pending_delta
                .pop_first()
                .expect("the chosen deltas are pending");
            let slot = &mut self.slots[block as usize];
            debug_assert!(slot.pending_delta, "the chosen deltas went stale");
            slot.pending_delta = false;
            let now = slot.target.map(|target| target.wire(block));
            match now {
                Some(target) => batch.target_set.push(target),
                None => batch.target_remove.push(block),
            }
            self.in_flight_sent.push((block, slot.sent));
            slot.sent = now;
        }
        // Delta units alone: a reset's targets are not deltas, whichever
        // wire list carries them.
        self.counters.target_deltas += (batch.target_set.len() + batch.target_remove.len()) as u64;
        // The reset's own list when one is owed; else its targets go as sets.
        let mut reset_targets = reset.then(Vec::new);
        loop {
            let Some((class, block)) = self.reset.unsent_in_order().next() else {
                break;
            };
            if (1 + class as u8, block) > slice.last {
                break;
            }
            self.reset.send(block);
            let slot = &mut self.slots[block as usize];
            debug_assert!(slot.sent.is_none(), "an unsent block was sent");
            slot.sent = slot.target.map(|target| target.wire(block));
            reset_targets
                .as_mut()
                .unwrap_or(&mut batch.target_set)
                .extend(slot.sent);
            // A reset batch records its slice too: a block untargeted while
            // the batch is out leaves the reset's list, and only this record
            // restores it should the batch fail.
            self.in_flight_sent.push((block, None));
        }
        if let Some(mut targets) = reset_targets {
            debug_assert_eq!(slice.deltas, 0, "a reset batch owes no delta");
            targets.sort_unstable_by_key(|target: &LightmapTarget| target.block);
            batch.target_reset = Some(targets);
            self.in_flight_reset = true;
            self.reset.begin();
        }
        batch.target_set.sort_unstable_by_key(|target| target.block);
    }

    /// Whether `block` still has a target change outstanding after this
    /// drain's slice: before the slice is sent, one past `slice`; after, any.
    /// A pair of it waits with the controller, never reaching the renderer
    /// ahead of its target.
    pub(super) fn waits_on_slice(&self, block: u32, slice: Option<&TargetSlice>) -> bool {
        let slot = &self.slots[block as usize];
        let outstanding = slot.pending_delta || self.reset.is_unsent(block);
        outstanding && slice.is_none_or(|slice| slice.leaves(slot, block))
    }
}
