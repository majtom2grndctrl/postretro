// The first try on the drain's time budget: a hold's unseated waiters, then the cut pairs, then the newly admitted mandatory and visible pairs, all or nothing over the pairs the clock reached.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool, Streaming frame bounds)
//
// The try walks its list in order, reading the clock between pairs: a hold's
// waiters that did not seat alone go first and are never cut; the cut pairs,
// in the controller's order, and the new pairs, tallest first, are each a
// budget step whose first pair goes whatever the clock reads. A cut pair
// seats ahead of every newly admitted pair, so neither the new pairs' step
// nor the band step after the try takes a first pair while a cut pair the
// clock did not reach waits (`cut_pair_unreached`). Pairs the clock does
// not reach are cut: owned back, they place in a later drain ahead of new
// pairs. The try never stamps its own cuts deferred, so they never read as
// a jam; a pair the clock cuts in a failed try's growth pass keeps the
// jam's stamp (`pair`).
//
// The try stays all or nothing over the pairs it reached: one that finds no
// room rolls every reached pair back, and the failure path runs over every
// pair the clock did not cut, as before the budget, so a chain plans room for
// all of them. The failure path's pool checks are budgeted passes that read
// an unfinished pool as short, and a jam's growth pass is one too.

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};

use super::LightmapPoolModel;
use super::drain_steps::{LightmapBudgetStep, StepOrder};

impl LightmapPoolModel {
    /// Seat the drain's mandatory and visible pairs, on the budget.
    pub(super) fn first_try(&mut self) {
        let mut list = std::mem::take(&mut self.scratch.try_list);
        let mut clock_cut = std::mem::take(&mut self.scratch.clock_cut);
        list.clear();
        clock_cut.clear();
        let waiters = self.scratch.unseated_waiters.len();
        let cut = self.scratch.cut.len();
        list.extend_from_slice(&self.scratch.unseated_waiters);
        list.extend_from_slice(&self.scratch.cut);
        list.extend_from_slice(&self.scratch.never_refused);
        let checkpoint = self.journal.len();
        // While a pool's size change is open no repack runs and no chain is
        // asked, so each pair seats alone or waits for the swap.
        let swap_due = self.size_change_open();
        if swap_due {
            self.scratch.device_limited.lightmap.clear();
            self.scratch.device_limited.mask.clear();
        }
        let mut stopped = [false; 2];
        let mut failed = false;
        for (at, &block) in list.iter().enumerate() {
            if at < waiters {
                self.take_exempt_unit(LightmapBudgetStep::Waiters);
            } else {
                let (step, index) = match at < waiters + cut {
                    true => (LightmapBudgetStep::CutPairs, 0),
                    false => (LightmapBudgetStep::NewPairs, 1),
                };
                // A cut pair the clock did not reach seats ahead of every new
                // pair: the new pairs' step takes no first pair past it.
                let behind_cut = index == 1 && stopped[0];
                if stopped[index] || behind_cut || !self.may_continue(step) {
                    stopped[index] = true;
                    clock_cut.push(block);
                    continue;
                }
                self.take_unit(step);
            }
            if swap_due {
                self.seat_or_await_swap(block);
            } else if !self.place_without_growth(block, None) {
                failed = true;
                break;
            }
        }
        if !clock_cut.is_empty() {
            // The clock cut these; the rest of the list was tried or is the
            // failure path's.
            list.retain(|block| !clock_cut.contains(block));
            self.plan.cut.extend_from_slice(&clock_cut);
        }
        self.scratch.clock_cut = clock_cut;
        if failed {
            self.first_try_failed(&list, checkpoint);
        }
        self.scratch.try_list = list;
    }

    /// Whether a cut pair the clock did not reach waits this drain, so no
    /// newly admitted pair, band ones among them, takes a step's first unit.
    /// The try and a failed try's growth pass each walk the cut pairs before
    /// the new ones and, once the clock stops them, cut every pair after; a
    /// failed try cut none before it failed. So the drain's first cut is a
    /// cut pair exactly when one went unreached.
    pub(super) fn cut_pair_unreached(&self) -> bool {
        self.plan
            .cut
            .first()
            .is_some_and(|block| self.scratch.cut.contains(block))
    }

    /// The try found no room for a pair it reached: every reached pair rolls
    /// back, and `list`, every pair the clock did not cut, takes the path
    /// the whole list took before the budget.
    fn first_try_failed(&mut self, list: &[u32], checkpoint: usize) {
        // Start over from the post-free state: a repack moves band blocks
        // evicted above as victims too, since their texels are still in the
        // pool until this plan executes.
        let short = self.scratch.short;
        self.rollback_to(checkpoint);
        if self.scratch.spreading {
            // A repack or a chain would move texels into rects a reset's old
            // entries still address: the pairs defer unheld, offered and
            // charged again, and the first drain after the spread repacks for
            // them if it must. The drain's start decides, though its
            // clearing, which goes first, may have emptied the spread since.
            self.scratch.reset_waits = true;
            self.plan.deferred.extend_from_slice(list);
            return;
        }
        if self.plan_state.off_thread && !self.pairs_failed_last_drain(list) {
            // The chain runs on the planning worker, over the pools as this
            // drain leaves them: seated waiters' texels upload with this
            // drain, before any copy the chain plans. Every pair waits, held,
            // for it. A pool gated at the device limit gets no chain; with
            // every short pool gated, the pairs defer unheld, and the next
            // drain reads them as a jam.
            let short = PerPool {
                lightmap: short.lightmap || !self.seats_alone(PoolKind::Lightmap, list),
                mask: short.mask || !self.seats_alone(PoolKind::Mask, list),
            };
            let asked = self.ungated(short);
            if asked.any() {
                self.request_chain(list, asked);
                self.scratch.holding = true;
                self.scratch.chain_asked = true;
            }
            self.plan.deferred.extend_from_slice(list);
            return;
        }
        if !self.scratch.seated_waiters.is_empty() {
            // The waiters' texels land with this drain's uploads, after its
            // copies: a repack now would move blocks from seats that hold no
            // texels yet. The chain plans next drain instead, over the
            // waiters as residents, and its pairs wait for it unstamped: no
            // jam.
            self.scratch.chain_waits = true;
            self.plan.deferred.extend_from_slice(list);
            return;
        }
        if !self.pairs_failed_last_drain(list) {
            let short = PerPool {
                lightmap: short.lightmap || !self.seats_alone(PoolKind::Lightmap, list),
                mask: short.mask || !self.seats_alone(PoolKind::Mask, list),
            };
            if self.ungated(short).any() {
                // The in-drain chain: it reads the drains marked since the
                // last, as a worker's chain head reads its log.
                self.end_reopen_mark();
                self.scratch.chain_asked = true;
            }
            for kind in PoolKind::ALL {
                if short[kind] {
                    self.plan.pools[kind].repack = self.repack_for(kind, list);
                }
            }
        }
        if self.repack_passes_bound() {
            // The repack spreads across drains from this one, and nothing
            // else reaches a pool until it ends: every pair waits, its room
            // held where the repack seated it.
            self.scratch.holding = true;
            self.scratch.spread_due = true;
            self.plan.deferred.extend_from_slice(list);
            return;
        }
        self.place_with_growth(list);
        if self.sizes_growth_apart() {
            if self.plan.grew().any() {
                self.size_drain_growths(list);
            }
            return;
        }
        for kind in PoolKind::ALL {
            if self.plan.pools[kind].growth.is_some() {
                // Off the frame thread's chain, a growth here follows a jam:
                // room for the targets without it, a bounded number, which
                // the room-holding step holds on the budget.
                match (self.plan_state.off_thread, self.step_order) {
                    (true, StepOrder::PairsFirst) => self.scratch.room_due[kind] = true,
                    (true, StepOrder::RoomFirst) => self.hold_room_for_changed(kind),
                    (false, _) => self.hold_room_for_demand(kind),
                }
            }
        }
        if self.growth_spread.on && self.plan.grew().any() {
            // A pair the growth pass did not reach holds no seat: it stays
            // cut, and the held outcome makes it a waiter.
            self.hold_for_growth(list);
        }
    }

    /// Whether `list`'s halves in `kind`'s pool fit, band evictions included,
    /// with the other pool left out of it. Changes nothing. A budgeted pass:
    /// once the clock stops it, the pool reads as short, so a chain repacks
    /// it too rather than leaving it to grow. A block with no half in the
    /// pool takes no unit and never makes it short, so a pool that holds no
    /// half of the list seats it at once, whatever the clock reads.
    fn seats_alone(&mut self, kind: PoolKind, list: &[u32]) -> bool {
        self.begin_pass(LightmapBudgetStep::NewPairs);
        let checkpoint = self.journal.len();
        let mut seats = true;
        for &block in list {
            if !self.has_half_in(kind, block) {
                continue;
            }
            if !self.may_continue(LightmapBudgetStep::NewPairs) {
                seats = false;
                break;
            }
            self.take_unit(LightmapBudgetStep::NewPairs);
            if !self.place_without_growth(block, Some(kind)) {
                seats = false;
                break;
            }
        }
        self.rollback_to(checkpoint);
        seats
    }
}
