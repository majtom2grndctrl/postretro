// The probe-point bakes' per-light memo: one entry per light holding its block at every
// affinity cell it reaches, at valid probes only, keyed on its reach geometry, its cells
// and the light as the bake reads it. Ids 35, 41, 45, 47 and 48 share it.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, Ordering};

use postretro_level_format::delta_sh_volumes::PROBES_PER_CELL;
use rayon::prelude::*;

use crate::affinity_grid::AFFINITY_FACTOR;
use crate::bake_control::BakeControl;
use crate::cache::{CacheKey, StageCache};
use crate::delta_sh_cache::{
    DeltaShCachedSubblocks, ProbeEntryTally, bake_delta_subblocks_uncached, encoded_key_light,
};
use crate::lightmap_bake::{DEFAULT_AREA_SAMPLE_COUNT, fold_soft_visibility_constants};
use crate::map_data::MapLight;
use crate::sh_bake::ProbeGridLayout;
use crate::texel_footprint::ProbeEarlyOut;

/// One stage's memo. Stages whose payloads share a shape must differ in id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProbeLightStage {
    pub(crate) id: &'static str,
    /// Bump when the stage's block bake or this memo's payload changes; the
    /// tracer epoch, the soft-visibility constants and the sample count fold
    /// on their own.
    pub(crate) version: u32,
}

/// One light as its stage bakes it. Its position in the stage's light list
/// is never keyed: the payload holds only the light's own blocks, so a
/// selection or slot change elsewhere leaves this light's entry valid.
pub(crate) struct ProbeLight<'a> {
    /// Exactly what the block bake reads: the authored light, or the
    /// unit-radiance copy a delta bakes.
    pub(crate) light: &'a MapLight,
    /// The light axis the soft-visibility seed reads.
    pub(crate) seed_axis: u64,
    pub(crate) early_out: ProbeEarlyOut,
    /// Every triangle the light's blocks can read, by stable identity
    /// ([`crate::probe_reach::ProbeReachScene::light_reach`]).
    pub(crate) reach: [u8; 32],
}

/// The per-light memo over one stage cache. Its prefix holds what every
/// light's key in one bake shares: the tracer epoch, the soft-visibility
/// constants, the probe sample count, the probe spacing and the stage's own
/// constants. No whole-world input enters it: each light's key folds its
/// own reach, and its cells by world-lattice identity with their valid
/// probes, so an edit outside a light's reach, a renumbering or a grid that
/// grows elsewhere keeps its entry.
pub(crate) struct ProbeLightMemo<'c> {
    cache: &'c StageCache,
    stage: ProbeLightStage,
    prefix: blake3::Hasher,
    /// Each affinity cell's valid probes, one bit per block slot. The
    /// payload stores only these slots: every other slot (an invalid probe,
    /// or one past the grid's edge) bakes all zeros, which the validity the
    /// key folds restores exactly.
    valid_slots: Vec<u64>,
    /// World-lattice identity of linear affinity cell 0.
    first_cell: [i32; 3],
    affinity_dims: [u32; 3],
    /// Payload bytes this build stored, and what the lights' dense blocks
    /// would have weighed: the miss line reports both.
    stored_bytes: AtomicU64,
    dense_bytes: AtomicU64,
}

impl<'c> ProbeLightMemo<'c> {
    /// `constants` are the stage's own fixed inputs, such as its tile shape.
    pub(crate) fn new(
        cache: &'c StageCache,
        stage: ProbeLightStage,
        layout: &ProbeGridLayout,
        affinity_dims: [u32; 3],
        constants: &[u8],
    ) -> Self {
        Self::at_epoch(
            cache,
            stage,
            layout,
            affinity_dims,
            constants,
            crate::ray_traversal::TRACER_EPOCH,
        )
    }

    /// [`Self::new`] under tracer epoch `tracer_epoch`; production passes
    /// `TRACER_EPOCH`.
    fn at_epoch(
        cache: &'c StageCache,
        stage: ProbeLightStage,
        layout: &ProbeGridLayout,
        affinity_dims: [u32; 3],
        constants: &[u8],
        tracer_epoch: u32,
    ) -> Self {
        let mut prefix = blake3::Hasher::new();
        prefix.update(&tracer_epoch.to_le_bytes());
        fold_soft_visibility_constants(&mut prefix);
        prefix.update(&DEFAULT_AREA_SAMPLE_COUNT.to_le_bytes());
        prefix.update(&(PROBES_PER_CELL as u32).to_le_bytes());
        // A probe's position is its lattice coordinate times the spacing.
        for size in layout.cell_size {
            prefix.update(&size.to_bits().to_le_bytes());
        }
        prefix.update(&(constants.len() as u64).to_le_bytes());
        prefix.update(constants);
        let factor = AFFINITY_FACTOR as i32;
        Self {
            cache,
            stage,
            prefix,
            valid_slots: valid_slots(layout, affinity_dims),
            first_cell: layout.lattice_min.map(|c| c.div_euclid(factor)),
            affinity_dims,
            stored_bytes: AtomicU64::new(0),
            dense_bytes: AtomicU64::new(0),
        }
    }

    /// Slot mask of `cell`: none for a cell past the affinity grid.
    fn slots(&self, cell: u32) -> u64 {
        self.valid_slots.get(cell as usize).copied().unwrap_or(0)
    }

    /// World-lattice identity of linear affinity cell `cell`.
    fn world_cell(&self, cell: u32) -> [i32; 3] {
        let [ax, ay, _] = self.affinity_dims;
        let local = [cell % ax, cell / ax % ay, cell / (ax * ay)];
        std::array::from_fn(|axis| self.first_cell[axis] + local[axis] as i32)
    }

    /// The prefix, then the light's seed axis, early-out, encoded light and
    /// reach, then each cell it reaches in CSR order, by world-lattice
    /// identity with its valid probes. The cells are the reach cull's
    /// answer, so the reach inputs (BSP, portals, policy) need no fold of
    /// their own.
    pub(crate) fn key(&self, light: &ProbeLight<'_>, cells: &[u32]) -> CacheKey {
        let mut hasher = self.prefix.clone();
        hasher.update(&light.seed_axis.to_le_bytes());
        hasher.update(&[light.early_out.key_byte()]);
        let encoded = encoded_key_light(light.light);
        hasher.update(&(encoded.len() as u64).to_le_bytes());
        hasher.update(&encoded);
        hasher.update(&light.reach);
        hasher.update(&(cells.len() as u64).to_le_bytes());
        for &cell in cells {
            for coordinate in self.world_cell(cell) {
                hasher.update(&coordinate.to_le_bytes());
            }
            hasher.update(&self.slots(cell).to_le_bytes());
        }
        CacheKey::new(
            self.stage.id,
            self.stage.version,
            hasher.finalize().as_bytes(),
        )
    }

    /// Store a light's blocks over `cells` (one per cell, `len` halves each)
    /// as little-endian halves at their valid slots only, streamed so no
    /// second copy of the payload is held. A block holding a non-zero half
    /// at a slot outside the grid's validity could not be restored, so that
    /// light is not memoized (and re-bakes warm). Runs outside any governor
    /// permit.
    fn put(&self, key: &CacheKey, cells: &[u32], len: usize, halves: &[u16]) {
        let stride = len / SLOTS;
        let restorable = cells
            .iter()
            .zip(halves.chunks_exact(len))
            .all(|(&cell, block)| {
                let slots = self.slots(cell);
                block.chunks_exact(stride).enumerate().all(|(slot, tile)| {
                    slots & (1 << slot) != 0 || tile.iter().all(|&half| half == 0)
                })
            });
        if !restorable {
            log::warn!(
                "[cache] {} light holds a non-zero block at an invalid probe; not memoized",
                self.stage.id
            );
            return;
        }
        let kept: u64 = cells
            .iter()
            .map(|&cell| u64::from(self.slots(cell).count_ones()))
            .sum();
        self.stored_bytes
            .fetch_add(kept * stride as u64 * 2, Ordering::Relaxed);
        self.dense_bytes
            .fetch_add(halves.len() as u64 * 2, Ordering::Relaxed);
        self.cache
            .put_streamed(key, kept * stride as u64 * 2, |writer| {
                for (&cell, block) in cells.iter().zip(halves.chunks_exact(len)) {
                    let slots = self.slots(cell);
                    for (slot, tile) in block.chunks_exact(stride).enumerate() {
                        if slots & (1 << slot) != 0 {
                            write_halves(writer, tile)?;
                        }
                    }
                }
                Ok(())
            });
    }

    /// A cached payload's block starts, in halves, over `cells`; `None` when
    /// its length is not exactly their valid slots' blocks.
    fn cached_starts(&self, cells: &[u32], stride: usize, bytes: &[u8]) -> Option<Vec<usize>> {
        let mut starts = Vec::with_capacity(cells.len());
        let mut at = 0usize;
        for &cell in cells {
            starts.push(at);
            at += self.slots(cell).count_ones() as usize * stride;
        }
        (at * 2 == bytes.len()).then_some(starts)
    }

    /// One line per build: `hit` when every light hit, else `miss` with the
    /// share that re-bakes.
    fn log_outcome(&self, probed: usize, hits: usize) {
        if probed == 0 {
            return;
        }
        if hits == probed {
            log::info!("[cache] {} hit ({probed} light(s))", self.stage.id);
        } else {
            log::info!(
                "[cache] {} miss ({} of {probed} light(s) re-bake); stored {} B at valid \
                 probes of {} B dense",
                self.stage.id,
                probed - hits,
                self.stored_bytes.load(Ordering::Relaxed),
                self.dense_bytes.load(Ordering::Relaxed),
            );
        }
    }
}

fn write_halves(writer: &mut dyn Write, halves: &[u16]) -> io::Result<()> {
    const CHUNK_HALVES: usize = 2048;
    let mut buffer = [0u8; CHUNK_HALVES * 2];
    for chunk in halves.chunks(CHUNK_HALVES) {
        for (bytes, half) in buffer.as_chunks_mut::<2>().0.iter_mut().zip(chunk) {
            *bytes = half.to_le_bytes();
        }
        writer.write_all(&buffer[..chunk.len() * 2])?;
    }
    Ok(())
}

/// Probe slots per block: one affinity cell, x-fastest.
const SLOTS: usize = PROBES_PER_CELL;

/// Each affinity cell's valid probes as block slot bits: local x-fastest,
/// as every per-cell bake lays a cell's probes out.
fn valid_slots(layout: &ProbeGridLayout, affinity_dims: [u32; 3]) -> Vec<u64> {
    let [ax, ay, az] = affinity_dims.map(|dim| dim as usize);
    let mut slots = vec![0u64; ax * ay * az];
    let [nx, ny, _] = layout.dims.map(|dim| dim as usize);
    for (probe, _) in layout
        .validity
        .iter()
        .enumerate()
        .filter(|(_, valid)| **valid != 0)
    {
        let (x, y, z) = (probe % nx, probe / nx % ny, probe / (nx * ny));
        let cell = x / 4 + y / 4 * ax + z / 4 * ax * ay;
        let slot = x % 4 + y % 4 * 4 + z % 4 * 16;
        if let Some(mask) = slots.get_mut(cell) {
            *mask |= 1 << slot;
        }
    }
    slots
}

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
    assert_eq!(
        affinity_lights.len(),
        csr_entry_cells.len(),
        "probe light CSR lights and cells must stay entry-parallel"
    );
    assert_eq!(
        block_len % SLOTS,
        0,
        "a probe light block holds one run of halves per probe of its affinity cell"
    );

    // The CSR walks cells in ascending order, so each light's cells come out
    // ascending: the order its payload stores them in.
    let mut light_cells: Vec<Vec<u32>> = vec![Vec::new(); lights.len()];
    let mut ordinals = Vec::with_capacity(affinity_lights.len());
    for (&light_index, &cell) in affinity_lights.iter().zip(csr_entry_cells) {
        let cells = light_cells
            .get_mut(light_index as usize)
            .expect("probe light CSR light index must be in the keyed light table");
        ordinals.push(cells.len());
        cells.push(cell);
    }

    let payloads: Vec<Option<(LightPayload, bool)>> = light_cells
        .par_iter()
        .enumerate()
        .map(|(light_index, cells)| {
            if cells.is_empty() {
                return None;
            }
            let key = memo.map(|memo| memo.key(&lights[light_index], cells));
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
        ordinals,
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

/// `values` as little-endian `f32` bits split into halves, low half first:
/// how a per-light block carries an exact pre-sum term.
pub(crate) fn push_f32_halves(out: &mut Vec<u16>, values: &[f32]) {
    for value in values {
        let bits = value.to_bits();
        out.push(bits as u16);
        out.push((bits >> 16) as u16);
    }
}

/// The `f32` a block's halves `pair` carry ([`push_f32_halves`]).
pub(crate) fn f32_from_halves(pair: &[u16; 2]) -> f32 {
    f32::from_bits(u32::from(pair[0]) | (u32::from(pair[1]) << 16))
}

#[cfg(test)]
mod tests;
