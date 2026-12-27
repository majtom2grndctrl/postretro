//! What a pool resize changes and what it costs, read before anything is
//! created: the sizes a bound gives each family, and the exact bytes of the
//! generation holding them.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use postretro_level_format::sh_pool_size::{PHYSICAL_TILE_DIMENSION, ShPoolPlan};
use postretro_render_cpu::sh_volume::SH_GRID_INFO_SIZE;

use super::super::*;
use super::move_job::MOVE_SCRATCH_ROW_BYTES;
use crate::render::sh_streaming::pool_demand::PoolCap;

impl StreamingGpuPools {
    /// The device limits the pools were created under.
    pub(in crate::render::sh_streaming) fn limits(&self) -> &wgpu::Limits {
        &self.limits
    }

    /// The families that change going to `sized`, and what each becomes: none
    /// larger when it `shrinks`, none smaller otherwise.
    pub(in crate::render::sh_streaming) fn resize_plan(
        &self,
        sized: &ShPoolPlan,
        shrinks: bool,
    ) -> GrowthPlan {
        let toward = |current: u32, sized: u32| {
            if shrinks {
                current.min(sized)
            } else {
                current.max(sized)
            }
        };
        let slots = toward(self.shape.slots, sized.shape.slots);
        let sparse = sized
            .sparse
            .iter()
            .filter_map(|(&section_id, family)| {
                let layout = self.sparse_layout(section_id)?;
                let current = self.sparse_capacity(section_id);
                let capacity = (
                    toward(current.0, layout.entry_capacity(Some(family.capacity))),
                    toward(current.1, layout.tile_f16_capacity(Some(family.capacity))),
                );
                (capacity != current).then_some((section_id, capacity))
            })
            .collect();
        GrowthPlan {
            dense: (slots != self.shape.slots).then_some(sized.shape),
            sparse,
        }
    }

    /// The live sizes of the families `plan` replaces.
    pub(in crate::render::sh_streaming) fn replaced_by(&self, plan: &GrowthPlan) -> GrowthPlan {
        GrowthPlan {
            dense: plan.dense.map(|_| self.shape),
            sparse: plan
                .sparse
                .keys()
                .map(|&section_id| (section_id, self.sparse_capacity(section_id)))
                .collect(),
        }
    }

    /// Every family's size once `plan` is in.
    pub(in crate::render::sh_streaming) fn cap_of(&self, plan: &GrowthPlan) -> PoolCap {
        PoolCap {
            dense_slots: plan.dense.unwrap_or(self.shape).slots,
            sparse: [27, DIRECT_DELTA_SECTION, ANIMATED_DIRECT_DELTA_SECTION]
                .into_iter()
                .filter(|&section_id| self.sparse_layout(section_id).is_some())
                .map(|section_id| {
                    let capacity = plan
                        .sparse
                        .get(&section_id)
                        .copied()
                        .unwrap_or_else(|| self.sparse_capacity(section_id));
                    (section_id, capacity)
                })
                .collect(),
        }
    }

    /// Bytes a generation of `plan` allocates, as the memory ledger's rows
    /// will read them.
    pub(in crate::render::sh_streaming) fn plan_bytes(
        &self,
        plan: &GrowthPlan,
    ) -> Result<u64, ShResidencyDrainError> {
        let mut bytes = match plan.dense {
            Some(shape) => self.active_capacity_for(shape, 0, 0)? + SH_GRID_INFO_SIZE as u64,
            None => 0,
        };
        for (&section_id, &(entries, tile_f16)) in &plan.sparse {
            let layout =
                self.sparse_layout(section_id)
                    .ok_or(ShResidencyDrainError::GpuCapacity {
                        reason: "a pool resize names an absent sparse family",
                    })?;
            let cells = u64::from(checked_cell_count(layout.affinity_dims)?);
            let pairs = (cells * 8).max(if section_id == 27 { 8 } else { 4 });
            let lights = u64::from(entries.max(1)) * 4;
            let tiles = u64::from(tile_f16.div_ceil(2).max(1)) * 4;
            let compaction = (layout.valid_probe_masks.len() as u64 * 2
                + layout.cell_levels.len() as u64
                + u64::from(entries))
                * 4;
            bytes += pairs + lights + tiles + compaction;
        }
        Ok(bytes)
    }

    /// The most bytes a shrink to `plan` bounces copies through at once.
    pub(in crate::render::sh_streaming) fn move_scratch_bytes(&self, plan: &GrowthPlan) -> u64 {
        let rows = if plan.sparse.is_empty() {
            0
        } else {
            MOVE_SCRATCH_ROW_BYTES
        };
        let tiles: u64 = if plan.dense.is_some() {
            self.atlas_formats()
                .into_iter()
                .map(|format| texture_bytes(format, self.bounce_extent()))
                .sum()
        } else {
            0
        };
        rows + tiles
    }

    /// One tile row of the atlas: the largest piece a move copies at once.
    pub(super) fn bounce_extent(&self) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width: self.shape.extent().width,
            height: PHYSICAL_TILE_DIMENSION,
            depth_or_array_layers: 1,
        }
    }

    /// Each format a live dense atlas has, once.
    pub(super) fn atlas_formats(&self) -> Vec<wgpu::TextureFormat> {
        let mut formats: Vec<_> = self
            .live_atlases()
            .iter()
            .map(|atlas| atlas.format())
            .collect();
        formats.sort_unstable_by_key(|format| format!("{format:?}"));
        formats.dedup();
        formats
    }

    /// Every live dense atlas a slot has a tile in.
    pub(in crate::render::sh_streaming) fn live_atlases(&self) -> Vec<GpuTexture> {
        [&self.base, &self.total]
            .into_iter()
            .chain(self.direct_base.as_ref())
            .chain(
                [
                    &self.direct_atlas,
                    &self.direct_handoff,
                    &self.direct_intermediate,
                ]
                .into_iter()
                .flatten()
                .map(|pool| &pool.texture),
            )
            .cloned()
            .collect()
    }

    fn sparse_capacity(&self, section_id: u32) -> (u32, u32) {
        (
            self.sparse_entry_capacity(section_id),
            self.sparse_tile_f16_capacity(section_id),
        )
    }

    /// `section_id`'s row tables, for a family the pools hold.
    fn sparse_layout(&self, section_id: u32) -> Option<&SparseComposeLayout> {
        self.live_sparse_family(section_id)?;
        match section_id {
            27 => Some(&self.sparse_compose.indirect),
            DIRECT_DELTA_SECTION => self.sparse_compose.direct.as_ref(),
            ANIMATED_DIRECT_DELTA_SECTION => self.sparse_compose.animated_direct.as_ref(),
            _ => None,
        }
    }
}
