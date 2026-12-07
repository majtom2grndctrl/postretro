// The streamed SH pools as memory pool rows: physical capacity, live, mandatory,
// high-water and free runs for the dense atlas and each sparse family, and the mover
// probe channel's pooled tables (section id 57).
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use postretro_level_format::sh_pool_cost::{SH_SPARSE_ENTRY_BYTES, SH_SPARSE_F16_WORD_BYTES};
use postretro_memory::{
    Amount, Family, FreeRuns, HighWater, HighWaterRead, Pool, PoolId, PoolPart, PoolRoom, PoolRow,
};

use super::allocator::{SENTINEL_ENTRIES, SENTINEL_TILE_F16};
use super::pool_demand::PoolDemand;
use super::*;

#[cfg(test)]
#[path = "pool_rows_tests.rs"]
mod tests;

/// The sparse families, in report order.
const SPARSE_SECTIONS: [u32; 3] = [INDIRECT_DELTA_ID, DIRECT_DELTA_ID, ANIMATED_DIRECT_DELTA_ID];
/// One f16 of the tile buffer, which packs two to a word.
pub(super) const SPARSE_TILE_F16_BYTES: u64 = SH_SPARSE_F16_WORD_BYTES / 2;
/// Why a row's mandatory figure is absent when the reader named no set.
const NO_MANDATORY_SET: &str = "no mandatory set was named: the SH controller holds the \
                                mandatory targets, and this read passed none";
/// Why the mover channel's tables carry no mandatory figure: a cell's payload
/// size lives with the channel, and a cell is shared by every cluster that
/// covers it.
const MOVER_CELLS_UNPRICED: &str = "mover channel cells are sized by the channel and shared \
                                    across clusters; the SH pool rows do not price them per set";

/// Each pool's peaks since the last window snapshot. Live peaks are in the
/// pool's own units (slots, entries, f16), footprint peaks in bytes of the
/// active and retiring generations together.
#[derive(Debug, Default)]
pub(super) struct ShPoolHighWater {
    dense_slots: HighWater,
    dense_footprint: HighWater,
    sparse: [SparseHighWater; SPARSE_SECTIONS.len()],
    /// The mover probe channel's pooled tables (section id 57), in bytes:
    /// their resident cells and their allocation. A grown table replaces its
    /// buffer at once, so no generation retires apart.
    mover_live: HighWater,
    mover_footprint: HighWater,
}

#[derive(Debug, Default)]
struct SparseHighWater {
    entries: HighWater,
    tile_f16: HighWater,
    footprint: HighWater,
}

/// One first-fit part of a pool, priced in physical bytes of its own
/// buffers or textures.
pub(super) struct RangesPart<'a> {
    pub(super) part: PoolPart,
    pub(super) ranges: &'a FirstFitRanges,
    /// Units below every allocation the pool holds for itself.
    pub(super) sentinel: u32,
    pub(super) unit_bytes: u64,
    pub(super) capacity_bytes: u64,
}

impl RangesPart<'_> {
    /// Live units, sentinel included: what the high-water tracks.
    pub(super) fn live_units(&self) -> u64 {
        u64::from(self.ranges.live_units()) + u64::from(self.sentinel)
    }

    fn bytes(&self, units: u64) -> u64 {
        units
            .saturating_mul(self.unit_bytes)
            .min(self.capacity_bytes)
    }

    /// The part as a row: live, reserved and the peak priced per unit and
    /// held within capacity; free room as holes and one tail run.
    pub(super) fn row(
        &self,
        peak: &HighWater,
        read: HighWaterRead,
        mandatory_units: Result<u64, &str>,
    ) -> PoolRow {
        let live_units = self.live_units();
        PoolRow {
            part: self.part,
            capacity_bytes: self.capacity_bytes,
            live_bytes: self.bytes(live_units),
            reserved_bytes: self.bytes(u64::from(self.sentinel)),
            mandatory: match mandatory_units {
                Ok(units) => Amount::Bytes(
                    i64::try_from(units.saturating_mul(self.unit_bytes)).unwrap_or(i64::MAX),
                ),
                Err(reason) => Amount::Unavailable {
                    reason: reason.to_owned(),
                },
            },
            high_water_bytes: self.bytes(peak.read(read, live_units)),
            room: PoolRoom::Runs(FreeRuns::from_units(
                self.unit_bytes,
                self.ranges
                    .free_ranges()
                    .map(|(start, len)| (u64::from(start), u64::from(len))),
                u64::from(self.ranges.capacity),
                self.capacity_bytes,
            )),
        }
    }
}

/// A sparse family's entries and tiles parts, over `pool` or, for a family
/// with bytes but no rows, over nothing.
fn sparse_parts<'a>(
    pool: Option<&'a SparsePool>,
    empty: &'a FirstFitRanges,
    entries_bytes: u64,
    tiles_bytes: u64,
) -> [RangesPart<'a>; 2] {
    let sentinel = |units| pool.map_or(0, |_| units);
    [
        RangesPart {
            part: PoolPart::Entries,
            ranges: pool.map_or(empty, |pool| &pool.entries),
            sentinel: sentinel(SENTINEL_ENTRIES),
            unit_bytes: SH_SPARSE_ENTRY_BYTES,
            capacity_bytes: entries_bytes,
        },
        RangesPart {
            part: PoolPart::Tiles,
            ranges: pool.map_or(empty, |pool| &pool.tiles),
            sentinel: sentinel(SENTINEL_TILE_F16),
            unit_bytes: SPARSE_TILE_F16_BYTES,
            capacity_bytes: tiles_bytes,
        },
    ]
}

impl ShResidencyState {
    /// Raise each pool's peaks to what it holds now: atomic maxima over a
    /// fixed set of pools, so upkeep allocates nothing.
    pub(super) fn observe_pool_high_water(&self) {
        let peaks = &self.pool_high_water;
        peaks
            .dense_slots
            .observe(u64::from(self.dense_slots.live_units()));
        for (section_id, peak) in SPARSE_SECTIONS.iter().zip(&peaks.sparse) {
            if let Some(pool) = self.sparse_pools.get(section_id) {
                peak.entries
                    .observe(u64::from(pool.entries.live_units() + SENTINEL_ENTRIES));
                peak.tile_f16
                    .observe(u64::from(pool.tiles.live_units() + SENTINEL_TILE_F16));
            }
        }
        let (mover_capacity, mover_live) = self.mover_pool_bytes;
        peaks.mover_live.observe(mover_live);
        peaks.mover_footprint.observe(mover_capacity);
        let Some(gpu) = self.gpu.as_ref() else {
            return;
        };
        peaks
            .dense_footprint
            .observe(gpu.dense_active_bytes() + gpu.dense_retiring_bytes());
        for (&section_id, peak) in SPARSE_SECTIONS.iter().zip(&peaks.sparse) {
            let active = gpu.sparse_active_bytes(section_id);
            peak.footprint
                .observe(active.entries + active.tiles + gpu.sparse_retiring_bytes(section_id));
        }
    }

    /// The dense pool, each sparse family with a source and the mover
    /// channel's pooled tables, as pool rows summing to the snapshot's
    /// active capacity.
    /// Mandatory figures price `mandatory_clusters`' unique storage, resident
    /// or not; `None` reports them unavailable. Empty before the GPU pools
    /// exist: without them there is no physical capacity to report.
    pub(in crate::render) fn pool_rows(
        &self,
        mandatory_clusters: Option<&[u32]>,
        read: HighWaterRead,
    ) -> Vec<Pool> {
        let Some(gpu) = self.gpu.as_ref() else {
            return Vec::new();
        };
        let mandatory = match mandatory_clusters.map(|clusters| self.mandatory_demand(clusters)) {
            Some(Ok(demand)) => Ok(demand),
            Some(Err(error)) => Err(unpriced(&error)),
            None => Err(NO_MANDATORY_SET.to_owned()),
        };
        let mandatory = mandatory.as_ref().map_err(String::as_str);
        let mut pools = vec![self.dense_pool(gpu, mandatory, read)];
        for (index, &section_id) in SPARSE_SECTIONS.iter().enumerate() {
            let active = gpu.sparse_active_bytes(section_id);
            if active.entries + active.tiles == 0 {
                continue;
            }
            pools.push(self.sparse_pool(gpu, section_id, index, mandatory, read));
        }
        pools.extend(self.mover_tables_pool(read));
        pools
    }

    /// The mover channel's pooled tables, when the level streams any: the
    /// rest of the active capacity the residency snapshot reports. Their cell
    /// allocator lives with the channel, so the free bytes are one figure,
    /// not runs.
    fn mover_tables_pool(&self, read: HighWaterRead) -> Option<Pool> {
        let (capacity, live) = self.mover_pool_bytes;
        if capacity == 0 {
            return None;
        }
        let live = live.min(capacity);
        let peaks = &self.pool_high_water;
        // Before the reads below: a take returns the peak since this baseline.
        let high_water_since = peaks.mover_footprint.since();
        Some(Pool {
            pool: PoolId::ShMoverTables,
            family: Family::Sh,
            rows: vec![PoolRow {
                part: PoolPart::Tables,
                capacity_bytes: capacity,
                live_bytes: live,
                reserved_bytes: 0,
                mandatory: Amount::Unavailable {
                    reason: MOVER_CELLS_UNPRICED.to_owned(),
                },
                high_water_bytes: peaks.mover_live.read(read, live).min(capacity),
                room: PoolRoom::Unlisted {
                    free_bytes: capacity - live,
                },
            }],
            retiring_bytes: 0,
            footprint_high_water_bytes: peaks.mover_footprint.read(read, capacity),
            high_water_since,
        })
    }

    fn dense_pool(
        &self,
        gpu: &StreamingGpuPools,
        mandatory: Result<&PoolDemand, &str>,
        read: HighWaterRead,
    ) -> Pool {
        let peaks = &self.pool_high_water;
        // Before the reads below: a take returns the peak since this baseline.
        let high_water_since = peaks.dense_footprint.since();
        let capacity = gpu.dense_active_bytes();
        let retiring = gpu.dense_retiring_bytes();
        let slots = RangesPart {
            part: PoolPart::Slots,
            ranges: &self.dense_slots,
            sentinel: 0,
            // Every dense texture holds one 8×8 tile per slot, so a slot's
            // physical price is the whole set's bytes over its slots, exactly.
            unit_bytes: capacity / u64::from(gpu.shape.slots.max(1)),
            capacity_bytes: capacity,
        };
        Pool {
            pool: PoolId::ShDense,
            family: Family::Sh,
            rows: vec![slots.row(
                &peaks.dense_slots,
                read,
                mandatory.map(PoolDemand::dense_slots),
            )],
            retiring_bytes: retiring,
            footprint_high_water_bytes: peaks.dense_footprint.read(read, capacity + retiring),
            high_water_since,
        }
    }

    fn sparse_pool(
        &self,
        gpu: &StreamingGpuPools,
        section_id: u32,
        index: usize,
        mandatory: Result<&PoolDemand, &str>,
        read: HighWaterRead,
    ) -> Pool {
        let peaks = &self.pool_high_water.sparse[index];
        // Before the reads below: a take returns the peak since this baseline.
        let high_water_since = peaks.footprint.since();
        let active = gpu.sparse_active_bytes(section_id);
        let retiring = gpu.sparse_retiring_bytes(section_id);
        let demand = mandatory.map_err(str::to_owned).and_then(|demand| {
            demand
                .sparse_units(section_id)
                .map_err(|error| unpriced(&error))
        });
        let demand = demand.as_ref().map_err(String::as_str);
        let empty = FirstFitRanges::default();
        let [entries, tiles] = sparse_parts(
            self.sparse_pools.get(&section_id),
            &empty,
            active.entries,
            active.tiles,
        );
        let capacity = active.entries + active.tiles;
        Pool {
            pool: PoolId::ShSparse {
                section: section_id,
            },
            family: Family::Sh,
            rows: vec![
                entries.row(&peaks.entries, read, demand.map(|&(units, _)| units)),
                tiles.row(&peaks.tile_f16, read, demand.map(|&(_, units)| units)),
            ],
            retiring_bytes: retiring,
            footprint_high_water_bytes: peaks.footprint.read(read, capacity + retiring),
            high_water_since,
        }
    }
}

fn unpriced(error: &ShResidencyDrainError) -> String {
    format!("the mandatory set could not be priced: {error}")
}
