// A compaction applied in slices: its finished layout built off the live model, then its copies a bounded count at a time.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// The copy planner's hop list is a valid layout after every hop, so between
// slices each block a copy moved sits whole at the rect that copy filled,
// often parked where no shelf of the live allocator stands. The model records
// those placements as they are and leaves the live allocator alone: nothing
// else reaches a pool mid-compaction, so no allocation reads it before the
// finished allocator replaces it on the last slice.

use postretro_level_format::lightmap_pool::PoolKind;

use super::super::{BlockPool, Slot};
use super::compaction::CompactionScratch;
use super::plan::{EvictionReason, PoolCopy};
use super::worker_chain::refused_by_cancel;
use super::{JournalOp, LightmapPoolModel, placement_of};

/// One target item's place once its compaction ends.
#[derive(Debug, Clone, Copy)]
struct Seat {
    item: u32,
    /// Its slot in the finished allocator.
    slot: Slot,
    /// It holds texels, so it is placed; otherwise it takes reserved room.
    placed: bool,
}

/// One planned copy and the seat whose block it moves.
#[derive(Debug, Clone, Copy)]
struct Step {
    copy: PoolCopy,
    seat: u32,
}

/// One pool's compaction, planned and built off the live model, and how far
/// it has applied. Everything but the progress is what a planning worker can
/// build from the held pools alone.
#[derive(Debug)]
pub(super) struct ParkedCompaction {
    /// Until the install, the finished allocator: the target replayed in
    /// packing order onto empty layers, its owner ids continuing from the
    /// live allocator's. After it, the live allocator it replaced, kept so
    /// the drain can undo the install.
    allocator: BlockPool,
    /// Every target item, in packing order.
    seats: Vec<Seat>,
    /// Resident band items the target leaves out. Their blocks leave both
    /// pools before the first copy, which may land on their rects: a block's
    /// other plane, seated, is neither copied nor settled.
    unseated_band: Vec<u32>,
    steps: Vec<Step>,
    /// Placed seats no copy moves: they sit at their seat's rect already,
    /// under the live allocator's owner id.
    unmoved: Vec<u32>,
    /// Copies applied; `None` before the first slice.
    applied: Option<u32>,
    installed: bool,
}

impl ParkedCompaction {
    /// Copies not yet applied.
    #[cfg(test)]
    pub(super) fn copies_left(&self) -> usize {
        self.steps.len() - self.applied.unwrap_or(0) as usize
    }

    /// Copies applied, `None` before the first slice, and whether the
    /// finished layout is installed.
    pub(super) fn progress(&self) -> (Option<u32>, bool) {
        (self.applied, self.installed)
    }
}

impl LightmapPoolModel {
    /// `kind`'s compaction as `c` planned it, ready to apply: the finished
    /// layout and the block each copy of `copies`, the planned order, moves.
    /// Built off the live model, which it leaves as it is. `None` only when
    /// a dropped request's worker stops part-way, at a seat or at a shelf or
    /// span its claim examines.
    pub(super) fn park_compaction(
        &self,
        kind: PoolKind,
        c: &CompactionScratch,
        copies: &[PoolCopy],
    ) -> Option<ParkedCompaction> {
        let mut allocator = self.pools[kind].allocator.emptied();
        let mut seats: Vec<Seat> = Vec::with_capacity(c.target.len());
        let cancel = self.plan_state.cancel.as_deref();
        for (&(item, slot), planned) in c.target.iter().zip(&c.moves) {
            if self.cancelled() {
                return None;
            }
            let home = c.copy_order.homes[slot.layer as usize];
            let (x, y, width, height) = (slot.x, slot.y, slot.width, slot.height);
            let Ok(slot) = allocator.allocate_at_checked(home, x, y, width, height, cancel) else {
                // The allocator stopped at a dropped request's flag.
                assert!(
                    refused_by_cancel(cancel),
                    "the packing order replays onto empty layers"
                );
                return None;
            };
            seats.push(Seat {
                item,
                slot,
                placed: planned.src.is_some(),
            });
        }
        let mut seated: Vec<u32> = seats.iter().map(|seat| seat.item).collect();
        seated.sort_unstable();
        let unseated_band: Vec<u32> = c
            .band
            .iter()
            .copied()
            .filter(|item| seated.binary_search(item).is_err())
            .collect();
        // A seated item of a block that leaves both pools gives its seat back.
        // Only a mask pool's blocks have two items, so most layouts have none.
        let mut leaving: Vec<u32> = unseated_band.iter().map(|&i| kind.block_of(i)).collect();
        leaving.sort_unstable();
        let leaves = |seat: &Seat| leaving.binary_search(&kind.block_of(seat.item)).is_ok();
        for seat in seats.iter().filter(|seat| leaves(seat)) {
            if self.cancelled() {
                return None;
            }
            let freed = allocator.free_checked(seat.slot, cancel);
            if freed.is_err() {
                assert!(refused_by_cancel(cancel), "a seat just taken frees");
                return None;
            }
        }
        // A block with no texels yet hops without a copy.
        let mut moved = vec![false; seats.len()];
        let mut steps: Vec<Step> = c
            .copy_order
            .hop_blocks()
            .filter(|&seat| c.moves[seat as usize].src.is_some())
            .zip(copies)
            .map(|(seat, &copy)| {
                moved[seat as usize] = true;
                Step { copy, seat }
            })
            .collect();
        debug_assert_eq!(
            steps.len(),
            copies.len(),
            "one copy per hop of a placed block"
        );
        steps.retain(|step| !leaves(&seats[step.seat as usize]));
        let unmoved = (0..seats.len() as u32)
            .filter(|&at| {
                let seat = &seats[at as usize];
                seat.placed && !moved[at as usize] && !leaves(seat)
            })
            .collect();
        Some(ParkedCompaction {
            allocator,
            seats,
            unseated_band,
            steps,
            unmoved,
            applied: None,
            installed: false,
        })
    }

    /// Apply the next `max_copies` copies of `kind`'s parked compaction, and
    /// return whether it has ended. The first slice drops the unseated band.
    /// Each copy repoints the block it moves, so after any slice every
    /// resident block sits where its texels are. The slice that applies the
    /// last copy installs the finished layout.
    pub(super) fn apply_compaction_slice(&mut self, kind: PoolKind, max_copies: usize) -> bool {
        let mut parked = self.parked[kind].pop().expect("a compaction is parked");
        debug_assert!(!parked.installed, "a slice of an ended compaction");
        let previous = parked.applied;
        if previous.is_none() {
            for &item in &parked.unseated_band {
                self.release(kind.block_of(item), EvictionReason::Pressure);
            }
        }
        let from = previous.unwrap_or(0) as usize;
        let to = from + max_copies.min(parked.steps.len() - from);
        for step in &parked.steps[from..to] {
            let seat = parked.seats[step.seat as usize];
            self.touch(kind.block_of(seat.item));
            let now = Slot {
                layer: step.copy.dst.layer,
                x: step.copy.dst.x,
                y: step.copy.dst.y,
                // A parked rect carries the block's finished owner id: no
                // allocator holds it, and nothing frees a slot mid-compaction.
                ..seat.slot
            };
            let was = self.repoint(kind, seat.item, now);
            debug_assert_eq!(placement_of(was), step.copy.src, "a copy reads its block");
            self.plan.pools[kind].copies.push(step.copy);
        }
        parked.applied = Some(to as u32);
        self.journal.push(JournalOp::Slice { kind, previous });
        if to == parked.steps.len() {
            self.install_layout(kind, &mut parked);
        }
        let ended = parked.installed;
        self.parked[kind].push(parked);
        ended
    }

    /// Swap the finished allocator in and settle what no copy moved: room
    /// held in the replaced allocator goes with it and is held again at its
    /// seats, and each unmoved block takes its seat's owner id. An unmoved
    /// block's place is unchanged, so it is not touched and takes no table
    /// write. Nothing frees into the replaced allocator: an allocator freed
    /// and restored can come back with other shelf heights, so undo swaps
    /// back the very one it was.
    fn install_layout(&mut self, kind: PoolKind, parked: &mut ParkedCompaction) {
        std::mem::swap(&mut self.pools[kind].allocator, &mut parked.allocator);
        self.pools[kind].roomless.note_freed();
        parked.installed = true;
        self.journal.push(JournalOp::InstallLayout { kind });
        for index in 0..self.pools[kind].items().len() {
            let item = self.pools[kind].items()[index];
            if let Some(slot) = self.pools[kind].room.slot(item) {
                self.touch(kind.block_of(item));
                self.pools[kind].take_room(item);
                self.journal.push(JournalOp::DropRoom { kind, item, slot });
            }
        }
        for &at in &parked.unmoved {
            let seat = parked.seats[at as usize];
            let was = self.repoint(kind, seat.item, seat.slot);
            debug_assert_eq!(
                placement_of(was),
                placement_of(seat.slot),
                "an unmoved block"
            );
        }
        for seat in parked.seats.iter().filter(|seat| !seat.placed) {
            self.touch(kind.block_of(seat.item));
            self.pools[kind].hold_room(seat.item, seat.slot);
            self.journal.push(JournalOp::HoldSeat {
                kind,
                item: seat.item,
            });
        }
    }

    /// Record `item`'s placement as `slot`, leaving the allocator alone.
    pub(super) fn repoint(&mut self, kind: PoolKind, item: u32, slot: Slot) -> Slot {
        let previous = self.pools[kind].repoint(item, slot);
        self.journal.push(JournalOp::Repoint {
            kind,
            item,
            previous,
        });
        previous
    }

    /// Undo of [`JournalOp::Slice`].
    pub(super) fn rewind_slice(&mut self, kind: PoolKind, previous: Option<u32>) {
        let parked = self.parked[kind]
            .last_mut()
            .expect("a sliced compaction is parked");
        parked.applied = previous;
    }

    /// Undo of [`JournalOp::InstallLayout`]: the live allocator returns, and
    /// the finished one waits in the parked compaction again.
    pub(super) fn uninstall_layout(&mut self, kind: PoolKind) {
        let parked = self.parked[kind]
            .last_mut()
            .expect("an installed compaction is parked");
        std::mem::swap(&mut self.pools[kind].allocator, &mut parked.allocator);
        self.pools[kind].roomless.note_freed();
        parked.installed = false;
    }

    /// Until the level hold exists, a compaction applies whole in the drain
    /// that plans it, so one still parked at a drain's start has ended; one
    /// undone with its drain left with its `Park`.
    pub(super) fn clear_parked_compactions(&mut self) {
        for kind in PoolKind::ALL {
            debug_assert!(
                self.parked[kind].iter().all(|parked| parked.progress().1),
                "the {} pool is mid-compaction at a drain's start",
                kind.name(),
            );
            self.parked[kind].clear();
        }
    }
}
