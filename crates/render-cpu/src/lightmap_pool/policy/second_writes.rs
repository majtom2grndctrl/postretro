// An install's second write: the copy that takes a pair landed in the live generation into the one replacing it.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)
//
// A growth keeps every address, so a slice copies whole live layers, reading
// them when it lands. Jobs land in the order drains asked for them. So a pair
// uploaded before its layer's slice was asked for is in the live layer that
// slice reads, and the slice carries it over. A pair uploaded after needs its
// own copy, or the swap would leave its rect as an earlier tenant had it. A
// shrink gives each block a new address and copies it alone, so every pair
// uploaded once the generation exists makes its own copy, to that address. The
// pair's job makes that copy itself, after its upload, from the live pool: its
// bytes are staged once. Only `GrowthHold::WhilePlanning` installs beside a
// copy; a hold to the swap uploads nothing, and makes none.

use postretro_level_format::lightmap_pool::PoolKind;

use super::super::BlockPlacement;
use super::{LightmapPoolModel, placement_of};

/// A rect copied from a pool's live generation into the one replacing it, at
/// its slot-aligned extent, so every edge stays BC-aligned and divides by the
/// direction texel scale. A growth keeps the address; a shrink gives a new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenerationCopy {
    /// In the generation live when the drain planned.
    pub src: BlockPlacement,
    /// In the generation replacing it then. The swap may land first: the copy
    /// still writes that generation.
    pub dst: BlockPlacement,
    pub width: u32,
    pub height: u32,
}

impl LightmapPoolModel {
    /// The second writes of the drain's uploads: each half whose live layer a
    /// growth's slice, this drain's included, has already been asked to copy,
    /// and each half in a pool shrinking into a generation that has arrived.
    pub(super) fn rebuild_second_writes(&mut self) {
        for kind in PoolKind::ALL {
            self.plan.pools[kind].second_writes.clear();
        }
        if let Some(open) = self.resize.shrink.as_ref().filter(|open| open.arrived) {
            let kind = open.kind;
            for at in 0..self.plan.uploads.len() {
                for (half, item) in self.halves(self.plan.uploads[at].block) {
                    if half == kind {
                        let copy = self.generation_copy(kind, item);
                        self.plan.pools[kind].second_writes.extend(copy);
                    }
                }
            }
        }
        if !self.growth_pending() {
            return;
        }
        for at in 0..self.plan.uploads.len() {
            let block = self.plan.uploads[at].block;
            for (kind, item) in self.halves(block) {
                let Some(slot) = self.pools[kind].slot(item) else {
                    continue;
                };
                if slot.layer >= self.growth_layers_asked(kind) {
                    continue;
                }
                let place = placement_of(slot);
                self.plan.pools[kind].second_writes.push(GenerationCopy {
                    src: place,
                    dst: place,
                    width: slot.width,
                    height: slot.height,
                });
            }
        }
    }
}
