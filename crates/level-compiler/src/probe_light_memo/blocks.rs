// Every probe-point light's blocks, planned and keyed once, read from the memo or baked, copied out in CSR order.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use rayon::prelude::*;

use super::{ProbeLight, ProbeLightMemo, SLOTS};
use crate::bake_control::BakeControl;
use crate::cache::CacheKey;
use crate::delta_sh_cache::{
    DeltaShCachedSubblocks, ProbeEntryTally, bake_delta_subblocks_uncached,
};

/// One light's blocks, in its cells' CSR order.
enum LightPayload {
    /// Read from the cache: little-endian halves at each cell's valid slots,
    /// decoded and spread back to the dense layout as they are copied out,
    /// so a hit holds one compact copy.
    Cached {
        bytes: Vec<u8>,
        /// Each block's valid slots and its first half in `bytes`.
        slots: Vec<u64>,
        starts: Vec<usize>,
    },
    Baked(Vec<u16>),
}

impl LightPayload {
    fn copy_block(&self, block: usize, len: usize, out: &mut Vec<u16>) {
        match self {
            Self::Baked(halves) => {
                let start = block * len;
                out.extend_from_slice(&halves[start..start + len]);
            }
            Self::Cached {
                bytes,
                slots,
                starts,
            } => {
                let stride = len / SLOTS;
                let mut at = starts[block];
                for slot in 0..SLOTS {
                    if slots[block] & (1 << slot) == 0 {
                        out.extend(std::iter::repeat_n(0u16, stride));
                        continue;
                    }
                    out.extend(
                        bytes[at * 2..(at + stride) * 2]
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|&half| u16::from_le_bytes(half)),
                    );
                    at += stride;
                }
            }
        }
    }
}

/// Every light's blocks, baked or read, ready to copy out in CSR order.
pub(crate) struct LightBlocks {
    /// By light index: its payload and whether it hit, or `None` for a light
    /// that reaches no cell.
    payloads: Vec<Option<(LightPayload, bool)>>,
    /// For each CSR entry, its block's position in its light's payload.
    ordinals: Vec<usize>,
    len: usize,
    pub(crate) tally: ProbeEntryTally,
}

impl LightBlocks {
    /// Append CSR entry `entry`'s block (light `light`) to `out`.
    pub(crate) fn copy_entry(&self, entry: usize, light: u32, out: &mut Vec<u16>) {
        let (payload, _) = self.payloads[light as usize]
            .as_ref()
            .expect("every CSR light was baked or read");
        payload.copy_block(self.ordinals[entry], self.len, out);
    }

    /// `f(cell, blocks)` for every affinity cell of the CSR `offsets` /
    /// `affinity_lights`, in parallel: `blocks` are the cell's entries'
    /// blocks in CSR order, so a per-cell sum adds its lights in the order a
    /// multi-light bake does. A cell no light reaches gets no block.
    pub(crate) fn map_cells<T: Send>(
        &self,
        offsets: &[u32],
        affinity_lights: &[u32],
        f: impl Fn(u32, &[Vec<u16>]) -> T + Sync,
    ) -> Vec<T> {
        (0..offsets.len().saturating_sub(1))
            .into_par_iter()
            .map(|cell| {
                let blocks: Vec<Vec<u16>> = (offsets[cell] as usize..offsets[cell + 1] as usize)
                    .map(|entry| {
                        let mut block = Vec::with_capacity(self.len);
                        self.copy_entry(entry, affinity_lights[entry], &mut block);
                        block
                    })
                    .collect();
                f(cell as u32, &blocks)
            })
            .collect()
    }

    /// Every block concatenated in CSR order: a delta section's payload.
    pub(crate) fn into_subblocks(self, affinity_lights: &[u32]) -> (Vec<u16>, ProbeEntryTally) {
        let mut subblocks = Vec::with_capacity(affinity_lights.len() * self.len);
        for (entry, &light) in affinity_lights.iter().enumerate() {
            self.copy_entry(entry, light, &mut subblocks);
        }
        (subblocks, self.tally)
    }
}

/// Each light's cells and entry key, planned once over the CSR: what a
/// stage probes its per-light entries with, and what a section memo over
/// them keys on and marks used.
pub(crate) struct LightEntries {
    /// By light index: its cells, ascending, the order its payload stores
    /// them in. The CSR walks cells in ascending order.
    cells: Vec<Vec<u32>>,
    /// For each CSR entry, its block's position in its light's payload.
    ordinals: Vec<usize>,
    /// By light index: its entry key, or `None` with no memo or for a light
    /// that reaches no cell (which has no entry).
    keys: Vec<Option<CacheKey>>,
}

impl LightEntries {
    /// Group the CSR `affinity_lights` / `csr_entry_cells` by light and key
    /// each light that reaches a cell (light-parallel) when `memo` is set.
    /// `lights` is indexed by the CSR light index.
    pub(crate) fn plan(
        memo: Option<&ProbeLightMemo<'_>>,
        lights: &[ProbeLight<'_>],
        affinity_lights: &[u32],
        csr_entry_cells: &[u32],
    ) -> Self {
        assert_eq!(
            affinity_lights.len(),
            csr_entry_cells.len(),
            "probe light CSR lights and cells must stay entry-parallel"
        );
        let mut cells: Vec<Vec<u32>> = vec![Vec::new(); lights.len()];
        let mut ordinals = Vec::with_capacity(affinity_lights.len());
        for (&light_index, &cell) in affinity_lights.iter().zip(csr_entry_cells) {
            let light_cells = cells
                .get_mut(light_index as usize)
                .expect("probe light CSR light index must be in the keyed light table");
            ordinals.push(light_cells.len());
            light_cells.push(cell);
        }
        let keys = cells
            .par_iter()
            .enumerate()
            .map(|(light_index, cells)| {
                let memo = memo.filter(|_| !cells.is_empty())?;
                Some(memo.key(&lights[light_index], cells))
            })
            .collect();
        Self {
            cells,
            ordinals,
            keys,
        }
    }

    /// Each keyed light's entry key, in light order: a light that reaches no
    /// cell has none.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &CacheKey> {
        self.keys.iter().flatten()
    }
}

/// Bake or read every light's blocks over the CSR `affinity_lights` /
/// `csr_entry_cells` (entry-parallel). `lights` is indexed by the CSR light
/// index; the closure receives `(light_index, cell)` and returns one dense
/// block of `block_len` halves (`PROBES_PER_CELL` slots, zero at every slot
/// that is not a valid probe).
///
/// With no memo every light bakes. With one, each light that reaches a cell
/// is probed once: a hit serves all its entries and traces nothing, a miss
/// bakes all of them (one permit and one progress step per entry) and
/// stores them as one entry. The tally counts entries. Resident memory is
/// one copy of each light's blocks.
pub(crate) fn bake_or_load_light_blocks<F>(
    memo: Option<&ProbeLightMemo<'_>>,
    lights: &[ProbeLight<'_>],
    affinity_lights: &[u32],
    csr_entry_cells: &[u32],
    block_len: usize,
    control: &BakeControl,
    bake_block: F,
) -> LightBlocks
where
    F: Fn(u32, u32) -> Vec<u16> + Sync,
{
    let entries = LightEntries::plan(memo, lights, affinity_lights, csr_entry_cells);
    bake_or_load_planned(
        memo,
        &entries,
        affinity_lights,
        block_len,
        control,
        bake_block,
    )
}

/// [`bake_or_load_light_blocks`] over entries already planned with `memo`.
pub(crate) fn bake_or_load_planned<F>(
    memo: Option<&ProbeLightMemo<'_>>,
    entries: &LightEntries,
    affinity_lights: &[u32],
    block_len: usize,
    control: &BakeControl,
    bake_block: F,
) -> LightBlocks
where
    F: Fn(u32, u32) -> Vec<u16> + Sync,
{
    assert_eq!(
        block_len % SLOTS,
        0,
        "a probe light block holds one run of halves per probe of its affinity cell"
    );
    assert_eq!(
        entries.ordinals.len(),
        affinity_lights.len(),
        "the entries were planned over this CSR"
    );

    let payloads: Vec<Option<(LightPayload, bool)>> = entries
        .cells
        .par_iter()
        .zip(&entries.keys)
        .enumerate()
        .map(|(light_index, (cells, key))| {
            if cells.is_empty() {
                return None;
            }
            if let (Some(memo), Some(key)) = (memo, key.as_ref())
                && let Some(bytes) = memo.cache.get(key)
            {
                if let Some(starts) = memo.cached_starts(cells, block_len / SLOTS, &bytes) {
                    // A whole-light hit checkpoints without a bake permit.
                    control.governor().checkpoint();
                    control.advance_cached(cells.len());
                    let slots = cells.iter().map(|&cell| memo.slots(cell)).collect();
                    return Some((
                        LightPayload::Cached {
                            bytes,
                            slots,
                            starts,
                        },
                        true,
                    ));
                }
                log::warn!("[cache] corrupt {} entry, re-baking", memo.stage.id);
            }
            let mut halves = vec![0u16; cells.len() * block_len];
            halves
                .par_chunks_mut(block_len)
                .zip(cells.par_iter())
                .for_each(|(slot, &cell)| {
                    // Permit guards ray work, not cache I/O.
                    let block = {
                        let _permit = control.governor().enter();
                        bake_block(light_index as u32, cell)
                    };
                    assert_eq!(
                        block.len(),
                        block_len,
                        "a probe light block bake must produce the stage's fixed length"
                    );
                    slot.copy_from_slice(&block);
                    control.advance_fresh(1);
                });
            if let (Some(memo), Some(key)) = (memo, key.as_ref()) {
                memo.put(key, cells, block_len, &halves);
            }
            Some((LightPayload::Baked(halves), false))
        })
        .collect();

    if let Some(memo) = memo {
        let probed = payloads.iter().flatten().count();
        let hit_lights = payloads.iter().flatten().filter(|(_, hit)| *hit).count();
        memo.log_outcome(probed, hit_lights);
    }

    let mut tally = ProbeEntryTally::default();
    for &light_index in affinity_lights {
        let (_, hit) = payloads[light_index as usize]
            .as_ref()
            .expect("every CSR light was probed");
        if *hit {
            tally.hits += 1;
        } else {
            tally.misses += 1;
        }
    }

    LightBlocks {
        payloads,
        ordinals: entries.ordinals.clone(),
        len: block_len,
        tally,
    }
}

/// A delta section's raw payload in CSR order: with no memo, every entry
/// bakes on its own ([`bake_delta_subblocks_uncached`], no per-light copy);
/// with one, through [`bake_or_load_light_blocks`].
pub(crate) fn bake_or_load_light_subblocks<F>(
    memo: Option<&ProbeLightMemo<'_>>,
    lights: &[ProbeLight<'_>],
    affinity_lights: &[u32],
    csr_entry_cells: &[u32],
    block_len: usize,
    control: &BakeControl,
    bake_block: F,
) -> DeltaShCachedSubblocks
where
    F: Fn(u32, u32) -> Vec<u16> + Sync,
{
    if memo.is_none() {
        return bake_delta_subblocks_uncached(
            affinity_lights,
            csr_entry_cells,
            block_len,
            control,
            bake_block,
        );
    }
    let (subblocks, tally) = bake_or_load_light_blocks(
        memo,
        lights,
        affinity_lights,
        csr_entry_cells,
        block_len,
        control,
        bake_block,
    )
    .into_subblocks(affinity_lights);
    DeltaShCachedSubblocks { subblocks, tally }
}
