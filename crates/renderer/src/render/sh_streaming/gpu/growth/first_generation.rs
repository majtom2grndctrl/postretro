//! Changes of size undone: each family that left the size it was created at
//! goes back to it, empty, and nothing is left retiring.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool), §7.8

use super::super::*;
use crate::render::GpuDevice;

impl StreamingGpuPools {
    /// The families whose size is not their first generation's, larger or
    /// smaller, at their sizes in it.
    pub(in crate::render::sh_streaming) fn past_first_generation(&self) -> GrowthPlan {
        GrowthPlan {
            dense: (self.shape != self.first_shape).then_some(self.first_shape),
            sparse: self
                .first_sparse_capacities
                .iter()
                .filter(|&(&section_id, &capacity)| {
                    self.sparse_capacity_held(section_id) != capacity
                })
                .map(|(&section_id, &capacity)| (section_id, capacity))
                .collect(),
        }
    }

    /// Every sparse family's capacity as its buffers hold it: a layout can
    /// raise what the pool was sized to.
    pub(in crate::render::sh_streaming::gpu) fn sparse_capacities_held(&self) -> SparseCapacities {
        [27, DIRECT_DELTA_SECTION, ANIMATED_DIRECT_DELTA_SECTION]
            .into_iter()
            .filter(|&section_id| self.sparse_entry_capacity(section_id) > 0)
            .map(|section_id| (section_id, self.sparse_capacity_held(section_id)))
            .collect()
    }

    fn sparse_capacity_held(&self, section_id: u32) -> (u32, u32) {
        (
            self.sparse_entry_capacity(section_id),
            self.sparse_tile_f16_capacity(section_id),
        )
    }

    /// Replaces every family of `plan` ([`Self::past_first_generation`]) with
    /// an empty one of its first size, as a growth's swap does. The displaced
    /// generation drops now, not behind a fence that would defer the next
    /// growth: wgpu keeps what submitted work still reads. The caller empties
    /// the mirrors, which address the generation that leaves.
    pub(in crate::render::sh_streaming) fn restore_first_generation(
        &mut self,
        plan: &GrowthPlan,
        device: &GpuDevice,
        base: &ShStreamBaseMetadata,
        sh: &ShVolumeResources,
        selection_weights: &wgpu::Buffer,
    ) -> Result<(), ShResidencyDrainError> {
        let _claim = postretro_memory::scope_claim(self.generation_claim());
        let first = self
            .generation_spec(
                plan,
                base,
                self.probe_occlusion_enabled,
                sh.depth_tiles.grid_words(),
            )
            .create(device)?;
        // The swap counts what it swaps in as growth, which this is not.
        let counted = self.growth;
        self.spread = Some(first);
        self.swap_in_spread(device, sh, selection_weights)?;
        self.growth = counted;
        drop(self.take_every_generation_but_live());
        Ok(())
    }
}
