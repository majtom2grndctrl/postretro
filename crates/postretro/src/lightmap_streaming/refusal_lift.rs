//! Refused band blocks lift when room returns, found by threshold rather than by a walk of every block.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//!
//! A refused block lifts once every pool that refused it reports headroom of
//! at least its headroom at the refusal plus the block's slot: its threshold
//! in that pool. Each pool keeps its refused blocks ordered by threshold. A
//! block's thresholds all pass first in an outcome where some pool's
//! headroom rose past one of them, since a refusal's own outcome passes
//! none: so an outcome only looks at the blocks whose threshold its rises
//! crossed, and checks each one's other pools.

use std::collections::BTreeSet;

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};

use super::LightmapResidencyController;
use super::slot::BlockPhase;

/// Each pool's refused blocks by threshold, and refused blocks no pool
/// refused, which lift at the next rise.
#[derive(Debug, Default)]
pub(super) struct RefusalIndex {
    by_threshold: PerPool<BTreeSet<(u64, u32)>>,
    unfiled: Vec<u32>,
    candidates: Vec<u32>,
}

// Index entries an outcome examined, for the proof that a lift follows the
// crossings and never walks every block.
#[cfg(test)]
thread_local!(static LIFT_WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });

#[cfg(test)]
pub(super) fn lift_work() -> u64 {
    LIFT_WORK.with(std::cell::Cell::get)
}

impl LightmapResidencyController {
    /// `block`'s threshold in `kind`, when `kind` refused it.
    fn refusal_threshold(&self, block: u32, kind: PoolKind) -> Option<u64> {
        let slot = &self.slots[block as usize];
        slot.refused_by[kind].then(|| {
            let texels = self.map.facts(block).texels[kind];
            slot.refused_headroom[kind].saturating_add(texels)
        })
    }

    /// File a block just refused, its headroom and pools set.
    pub(super) fn file_refusal(&mut self, block: u32) {
        let mut filed = false;
        for kind in PoolKind::ALL {
            if let Some(threshold) = self.refusal_threshold(block, kind) {
                self.refusal_index.by_threshold[kind].insert((threshold, block));
                filed = true;
            }
        }
        if !filed {
            self.refusal_index.unfiled.push(block);
        }
    }

    /// Take a refused block out of the index as it leaves Refused.
    pub(super) fn unfile_refusal(&mut self, block: u32) {
        for kind in PoolKind::ALL {
            if let Some(threshold) = self.refusal_threshold(block, kind) {
                self.refusal_index.by_threshold[kind].remove(&(threshold, block));
            }
        }
        self.refusal_index
            .unfiled
            .retain(|&unfiled| unfiled != block);
    }

    /// Lift each refused block the outcome's headroom, risen from `before`,
    /// gives room in every pool that refused it.
    pub(super) fn unrefuse_with_room(&mut self, before: PerPool<u64>, headroom: PerPool<u64>) {
        if self.refused_blocks == 0 {
            return;
        }
        #[cfg(test)]
        let walked = self.unrefused_by_walk(headroom);
        let mut candidates = std::mem::take(&mut self.refusal_index.candidates);
        candidates.clear();
        candidates.append(&mut self.refusal_index.unfiled);
        for kind in PoolKind::ALL {
            if headroom[kind] <= before[kind] {
                continue;
            }
            let crossed = self.refusal_index.by_threshold[kind]
                .range((before[kind].saturating_add(1), 0)..=(headroom[kind], u32::MAX))
                .map(|&(_, block)| block);
            candidates.extend(crossed);
        }
        #[cfg(test)]
        LIFT_WORK.with(|work| work.set(work.get() + candidates.len() as u64));
        candidates.sort_unstable();
        candidates.dedup();
        candidates.retain(|&block| {
            PoolKind::ALL.iter().all(|&kind| {
                self.refusal_threshold(block, kind)
                    .is_none_or(|threshold| threshold <= headroom[kind])
            })
        });
        for &block in &candidates {
            debug_assert_eq!(self.slots[block as usize].phase, BlockPhase::Refused);
            self.unfile_refusal(block);
            self.slots[block as usize].phase = BlockPhase::Absent;
            self.refused_blocks -= 1;
        }
        #[cfg(test)]
        assert_eq!(candidates, walked, "the lift and the walk it replaced");
        self.refusal_index.candidates = candidates;
    }

    /// The whole-block walk the index replaced, run on each rise: every
    /// Refused block each pool's headroom now has room for. The reference
    /// the index is held to; it changes nothing.
    #[cfg(test)]
    fn unrefused_by_walk(&self, headroom: PerPool<u64>) -> Vec<u32> {
        (0..self.slots.len() as u32)
            .filter(|&block| {
                let slot = &self.slots[block as usize];
                let texels = self.map.facts(block).texels;
                let has_room = |kind: PoolKind| {
                    !slot.refused_by[kind]
                        || slot.refused_headroom[kind].saturating_add(texels[kind])
                            <= headroom[kind]
                };
                slot.phase == BlockPhase::Refused && PoolKind::ALL.iter().all(|&k| has_room(k))
            })
            .collect()
    }
}
