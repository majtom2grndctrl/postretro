// What the mirror asserts: each table entry samples its own block's texels, and no two items share a rect.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Streaming frame bounds)

use postretro_level_format::lightmap_pool::mask_item;

use super::*;
use crate::lightmap_pool::{BlockAddresses, MaskAddresses};

impl Rig {
    /// Every resident entry of the live table samples its own block's texels,
    /// and its own planes', in the live generations; and of a shrink's second
    /// table, in the generations its swap makes live.
    pub(super) fn assert_tables_sample_their_blocks(&self) {
        self.assert_table_samples(self.live_table, self.live);
        if let Some(next) = self.next_table {
            let after = PerPool::from_fn(|kind| self.growing[kind].unwrap_or(self.live[kind]));
            self.assert_table_samples(next, after);
        }
    }

    fn assert_table_samples(&self, table: usize, generations: PerPool<usize>) {
        for (block, entry) in self.tables[table].iter().enumerate().skip(1) {
            let block = block as u32 - 1;
            let BlockTableEntry::Resident {
                addresses: BlockAddresses { lightmap, masks },
                width,
                height,
                mask_extents,
            } = *entry
            else {
                continue;
            };
            let live = |kind: PoolKind| &self.generations[kind][generations[kind]];
            assert!(
                live(PoolKind::Lightmap).holds(block, lightmap, width, height),
                "block {block} at {lightmap:?} samples another's lightmap texels"
            );
            let MaskAddresses::Planes(planes) = masks else {
                continue;
            };
            for (plane, place) in planes.iter().enumerate() {
                let (width, height) = mask_extents[plane];
                assert!(
                    place.is_none_or(|place| {
                        live(PoolKind::Mask).holds(mask_item(block, plane), place, width, height)
                    }),
                    "block {block} plane {plane} at {place:?} samples another's mask texels"
                );
            }
        }
    }

    /// No two items own one rect, held room included, and nothing sits past
    /// the live layers before the swap. While a pool shrinks, its next
    /// generation is as sound and holds the same items.
    pub(super) fn check_rects(&self) {
        if self.model.repack_spreading() {
            // The finished allocators stand ahead of the placements.
            return;
        }
        for kind in PoolKind::ALL {
            let live = &self.model.pools[kind];
            let to_swap = self.model.sizes_growth_apart() || self.model.regrows(kind);
            let limit = match to_swap {
                true => self.model.live_layers(kind),
                false => live.layers,
            };
            self.check_pool_rects(kind, live, limit);
            let Some(next) = self.model.resize.next_of(kind) else {
                continue;
            };
            self.check_pool_rects(kind, next, next.layers);
            for &item in live.items() {
                let seats =
                    |pool: &PoolState| (pool.slot(item).is_some(), pool.room.slot(item).is_some());
                assert_eq!(seats(live), seats(next), "{kind:?} item {item} in step");
                assert_eq!(live.roomless.is_wanted(item), next.roomless.is_wanted(item));
                let tried = |pool: &PoolState| pool.roomless.tried_stamp(item).is_some();
                assert!(
                    !tried(live) || tried(next),
                    "{kind:?} item {item} tried in both"
                );
            }
            let top = |pool: &PoolState| pool.band.top();
            assert_eq!(top(live), top(next), "one eviction order");
        }
    }

    fn check_pool_rects(&self, kind: PoolKind, pool: &PoolState, layers: u32) {
        let owned: Vec<(u32, Slot)> = pool
            .items()
            .iter()
            .filter_map(|&item| Some((item, pool.slot(item).or(pool.room.slot(item))?)))
            .collect();
        for (at, &(a, sa)) in owned.iter().enumerate() {
            assert!(
                sa.layer < layers,
                "{kind:?} item {a} at {sa:?} past {layers} layers"
            );
            for &(b, sb) in &owned[at + 1..] {
                let apart = sa.layer != sb.layer
                    || sa.x + sa.width <= sb.x
                    || sb.x + sb.width <= sa.x
                    || sa.y + sa.height <= sb.y
                    || sb.y + sb.height <= sa.y;
                assert!(apart, "{kind:?} items {a} and {b}: {sa:?} {sb:?}");
            }
        }
    }
}
