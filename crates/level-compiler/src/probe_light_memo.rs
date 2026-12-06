// The probe-point bakes' per-light memo: one entry per light holding its block at every
// affinity cell it reaches, at valid probes only, keyed on its reach geometry, its cells
// and the light as the bake reads it. Ids 35, 41, 45, 47 and 48 share it.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, Ordering};

use postretro_level_format::delta_sh_volumes::PROBES_PER_CELL;

use crate::affinity_grid::AFFINITY_FACTOR;
use crate::cache::{CacheKey, StageCache};
use crate::delta_sh_cache::encoded_key_light;
use crate::lightmap_bake::{DEFAULT_AREA_SAMPLE_COUNT, fold_soft_visibility_constants};
use crate::map_data::MapLight;
use crate::sh_bake::ProbeGridLayout;
use crate::texel_footprint::ProbeEarlyOut;

mod blocks;

#[cfg(test)]
pub(crate) use blocks::LightBlocks;
pub(crate) use blocks::{
    LightEntries, bake_or_load_light_blocks, bake_or_load_light_subblocks, bake_or_load_planned,
};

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
