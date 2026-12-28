//! What growths for mandatory work took the pools to, and the size no planned
//! shrink goes below for it.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use postretro_level_format::sh_pool_size::{ShPoolBound, ShPoolPlan};

use super::super::gpu::sh_pool_limits;
use super::super::*;

/// Both sizes count capacity as the pools hold it: a bound's fields, its
/// headroom in them already.
#[derive(Debug, Default)]
pub(super) struct Reached {
    /// The size the last growth for mandatory work left, until it is read.
    grown_to: Option<ShPoolBound>,
    /// No shrink goes below this.
    least: Option<ShPoolBound>,
}

impl ShResidencyState {
    /// A growth for mandatory work has swapped in.
    pub(super) fn note_need_growth(&mut self) {
        let capacity = self.pool_capacity();
        self.growth.resize.reached.grown_to = capacity;
    }

    /// The pools' own size, in a bound's fields. `None` before they exist.
    pub(in crate::render) fn pool_capacity(&self) -> Option<ShPoolBound> {
        let pools = self.gpu.as_ref()?;
        Some(ShPoolBound {
            dense_slots: pools.shape.slots,
            sparse: pools.sparse_capacities_held(),
        })
    }

    pub(in crate::render) fn take_need_growth(&mut self) -> Option<ShPoolBound> {
        self.growth.resize.reached.grown_to.take()
    }

    pub(in crate::render) fn shrink_no_lower_than(&mut self, least: Option<ShPoolBound>) {
        self.growth.resize.reached.least = least;
    }

    /// A shrink's size, raised to the least one kept.
    pub(super) fn raised_to_least(
        &self,
        mut sized: ShPoolPlan,
    ) -> Result<ShPoolPlan, ShResidencyDrainError> {
        let Some(least) = self.growth.resize.reached.least.as_ref() else {
            return Ok(sized);
        };
        let Some(pools) = self.gpu.as_ref() else {
            return Ok(sized);
        };
        if least.dense_slots > sized.shape.slots {
            let limits = sh_pool_limits(pools.limits());
            sized.shape = sized.shape.with_slots(least.dense_slots, &limits)?;
        }
        for (section_id, family) in &mut sized.sparse {
            if let Some(&(entries, tiles)) = least.sparse.get(section_id) {
                family.capacity.0 = family.capacity.0.max(entries);
                family.capacity.1 = family.capacity.1.max(tiles);
            }
        }
        Ok(sized)
    }

    /// The bound compiled for the level's whole map, whatever its first pool
    /// was sized from.
    pub(in crate::render) fn whole_map_bound(&self) -> &ShPoolBound {
        &self.pool_bound
    }
}
