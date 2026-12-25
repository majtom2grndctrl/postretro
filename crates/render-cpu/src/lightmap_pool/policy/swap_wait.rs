// Pairs that wait, with the level unheld, for a pool's size change to swap: who waits, and for how many drains.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)
//
// While a size change is open the first try seats each pair alone, so one
// with no room holds back no other. A pair it cannot seat, its band victims
// spent, defers and is a counted miss until the swap. A drain sees one open
// with the level unheld where a sized growth waits to begin, and through the
// copy under `GrowthHold::WhilePlanning`. No hold counts this wait: it is
// counted here.

use postretro_level_format::lightmap_pool::PoolKind;

use super::LightmapPoolModel;

/// The level's unheld wait for a size change: one drain a frame, from the first
/// in which a pair waited to the swap, or to the drain that dropped the change
/// or that holds the level for it. A hold's drains are not in it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SwapWait {
    /// Drains the open wait has lasted, 0 with none open.
    pub drains: u32,
    /// The longest wait so far, the open one included.
    pub longest: u32,
}

impl LightmapPoolModel {
    pub fn swap_wait(&self) -> SwapWait {
        self.swap_wait
    }

    /// Seat `block` in the live layers, evicting band blocks for it, or leave
    /// it to wait for the swap. A pair at least as large as one that failed
    /// this drain with every band block gone takes free room or none: the
    /// drain's failures cost one victim walk per size.
    pub(super) fn seat_or_await_swap(&mut self, block: u32) {
        let mut spent = std::mem::take(&mut self.scratch.device_limited);
        if self.past_failed_extent(block, &spent) {
            let checkpoint = self.journal.len();
            if self.seat_halves(block, None).any() {
                self.rollback_to(checkpoint);
                self.await_swap(block);
            }
        } else if !self.place_without_growth(block, None) {
            let short = self.scratch.short;
            for kind in PoolKind::ALL {
                let mut halves = self.halves(block).filter(|&(half, _)| half == kind);
                // Two planes can fail together where either alone fits, so
                // such a failure says nothing of a smaller block.
                if let (true, Some((_, item)), None) = (short[kind], halves.next(), halves.next()) {
                    spent[kind].push(self.pools[kind].alloc_extent(item));
                }
            }
            self.await_swap(block);
        }
        self.scratch.device_limited = spent;
    }

    /// `block`'s pair goes back owned, to wait for the swap. Its ask begins a
    /// sized growth that may begin.
    pub(super) fn await_swap(&mut self, block: u32) {
        self.plan.deferred.push(block);
        self.plan.awaiting_swap.push(block);
        self.begin_sized_growths();
    }

    /// Count an unheld drain into the level's wait.
    pub(super) fn count_swap_wait(&mut self) {
        let waits = !self.plan.awaiting_swap.is_empty();
        let open = self.size_change_open();
        let held = self.level_held();
        let wait = &mut self.swap_wait;
        if !held && (waits || (open && wait.drains > 0)) {
            wait.drains += 1;
            wait.longest = wait.longest.max(wait.drains);
        } else {
            wait.drains = 0;
        }
    }
}
