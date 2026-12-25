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
// re-tenanted. The drain that plans a spread defers its pairs, and the level
// holds still until its last slice: the controller sends no target and no pair
// meanwhile, and the pairs that waited ride the first batch after.

use std::collections::HashMap;

use postretro_level_format::lightmap_pool::PoolKind;

use super::super::{BlockPlacement, Slot};
use super::journal::{half_at, halves_of};
use super::plan::{PoolCopy, RepackKind};
use super::{DrainRequest, JournalOp, LightmapPoolModel, placement_of};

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
    /// small repacks. Production keeps
    /// [`StreamingGpuLimits::repack_copies_per_drain`](crate::streaming_gpu_limits::StreamingGpuLimits::repack_copies_per_drain).
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_repack_copies_per_drain(&mut self, copies: usize) {
        assert!(copies > 0, "a drain records at least one copy");
        self.copies_per_drain = copies;
    }

    /// The copies this drain may record: its own count, or what the running
    /// level's drain left of it, none perhaps.
    pub(super) fn repack_copies_this_drain(&self) -> usize {
        self.left.map_or(self.copies_per_drain, |left| {
            left.repack_copies.min(self.copies_per_drain)
        })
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
        copies > self.repack_copies_this_drain()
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
        let to = spread
            .steps
            .len()
            .min(previous.saturating_add(self.repack_copies_this_drain()));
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

    /// End a spread before its last slice, for a from-empty reset. Each
    /// old entry the reset leaves addresses its block where the last slice
    /// left it. The one-drain reference (`repoint`)
    /// moves each block a pending copy would still move to its finished
    /// slot, the one its allocator holds, so its frees name live
    /// allocations.
    pub(super) fn abandon_spread(&mut self, repoint: bool) {
        let spread = self.spread.take().expect("a repack is spreading");
        for step in spread.steps[spread.applied..].iter().filter(|_| repoint) {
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

    /// Whether the level's pools hold still: a repack is out, from the drain
    /// that plans it until the drain that records its last slice. While
    /// they do, the controller sends no target and no pair (the drain
    /// contract): a batch that carries either is refused before planning,
    /// unless it opens a new generation, whose reset ends the repack.
    ///
    /// A chain asked of the planning worker holds the level too, from the
    /// drain that asks for it until it lands, and then through its spread.
    ///
    /// A growth holds it too, from the drain that asks for the generation to
    /// the drain that swaps it in, and so does a planned resize, unless they
    /// copy unheld ([`GrowthHold::WhilePlanning`](super::GrowthHold)). One
    /// sized and not begun holds nothing. Where slices land later
    /// ([`land_slices_later`](Self::land_slices_later)), each hold lasts to
    /// the drain that lands its last one.
    pub fn level_held(&self) -> bool {
        self.repack_spreading()
            || self.plan_out()
            || ((self.growth_pending() || self.resize.shrink.is_some()) && !self.grows_unheld())
            || self.landing_hold.slices_out()
    }

    /// A drain while the level holds: the worker's chain or layout lands if it
    /// was offered, or the next slice of a spread applies, then the next slice
    /// of each arrived generation's layers, and nothing else. A growth sized
    /// apart begins here once the hold's last copy has landed; one that copies
    /// unheld takes no slice. A shrink takes its slice either way. The request
    /// carries nothing: a target or a pair reaching a held level breaks the
    /// drain contract, which the caller checks first
    /// ([`level_held`](Self::level_held)). Walks only the slices, and a
    /// drain's count of the blocks a layout leaves out.
    pub(super) fn plan_held_drain(&mut self, request: DrainRequest<'_>) {
        debug_assert!(
            !request.carries_work(),
            "a target or pair reached a held level: the controller sends neither while a \
             repack spreads"
        );
        self.scratch.never_refused.clear();
        self.scratch.try_list.clear();
        self.scratch.band_ready.clear();
        self.scratch.seated_waiters.clear();
        // Its only budgeted step is clearing: a held drain places no pairs
        // and runs no room holding, the other steps the budget stops.
        // Lifted while settling.
        self.open_budget(request.bounds);
        // A drain that lands nothing and has no generation to slice applies
        // only a spread's slice: it makes no room.
        let makes_no_room = !self.plan_offered() && !self.size_change_open();
        self.drop_abandoned_shrink();
        if self.plan_state.offers_shrink() {
            self.land_shrink();
            self.scratch.holding = true;
        } else if self.plan_offered() {
            // The worker's chain lands; past the bound, its copies spread
            // from this drain.
            let spreads = self.land_chain();
            self.scratch.landing = true;
            self.scratch.holding = spreads;
            self.scratch.spread_due = spreads;
        } else {
            self.scratch.holding = true;
            if self.repack_spreading() {
                self.apply_spread_slice();
            }
        }
        if self.sizes_growth_apart() {
            self.begin_sized_growths();
        }
        if !self.grows_unheld() {
            self.slice_growths();
        }
        self.finish();
        if makes_no_room {
            self.extend_jam();
        }
    }

    /// A held drain that made no room carries the last landed chain's
    /// deferred pairs' failure through it, if the hold since the landing
    /// made none either: the first drain after the hold reads them as a
    /// jam, as it would after a chain whose copies fit one drain. An aborted
    /// drain bumps the drain count, so an extension it made never matches.
    /// That also loses the jam the hold carried before it, which is
    /// conservative: the first drain after the hold asks for one redundant
    /// chain instead of reading the jam.
    fn extend_jam(&mut self) {
        let state = &mut self.plan_state;
        if state.jam_through == self.drain - 1 {
            state.jam_through = self.drain;
        }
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
            .filter(|touched| !touched.forgotten())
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
