//! A size change's swap: the drain that lands its last slice moves the arrived
//! generation in, family by family, and retires the displaced one until the
//! submissions that write or read it complete. Moves and rebinds only.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::super::*;
use crate::render::GpuDevice;

impl StreamingGpuPools {
    /// Swap the spread's generation in. Every slice has been submitted, but
    /// requests sent before the swap named the displaced generation as
    /// their target, and some may still be out: the caller arms the
    /// returned completion flag ([`arm_retirement`]) once the last of them
    /// lands, and the displaced generation drops off the frame thread once
    /// that fence completes. `None` with no generation to swap.
    pub(in crate::render::sh_streaming) fn swap_in_spread(
        &mut self,
        device: &GpuDevice,
        sh: &ShVolumeResources,
        selection_weights: &wgpu::Buffer,
    ) -> Result<Option<Arc<AtomicBool>>, ShResidencyDrainError> {
        let Some(generation) = self.take_spread() else {
            return Ok(None);
        };
        let started = std::time::Instant::now();
        let previous_active_capacity = self.active_capacity_bytes;
        // The live dense generation's bytes, as the whole growth counts them,
        // before any family moves.
        let dense_capacity = self
            .active_capacity_bytes
            .checked_sub(self.indirect_compose.active_pool_bytes())
            .and_then(|bytes| {
                bytes.checked_sub(
                    self.direct_compose
                        .as_ref()
                        .map_or(0, StreamingDirectCompose::active_capacity_bytes),
                )
            })
            .and_then(|bytes| bytes.checked_add(self.grid_info.size()))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let complete = Arc::new(AtomicBool::new(false));
        let mut families = 0;
        let ShGeneration {
            dense,
            indirect,
            direct_promotion,
            direct_animated,
        } = generation;
        if let Some(replacement) = indirect {
            let capacity = (replacement.entry_capacity, replacement.tile_f16_capacity);
            let resources = self.indirect_compose.replace_sparse(replacement);
            resources.retire_rows();
            self.retiring_indirect = Some(RetiringIndirectGeneration {
                capacity_bytes: resources.capacity_bytes(),
                resources,
                complete: Arc::clone(&complete),
            });
            self.sparse_capacities.insert(27, capacity);
            families += 1;
        }
        for (section_id, replacement) in [
            (DIRECT_DELTA_SECTION, direct_promotion),
            (ANIMATED_DIRECT_DELTA_SECTION, direct_animated),
        ] {
            let Some(replacement) = replacement else {
                continue;
            };
            let capacity = (
                replacement.entry_capacity(),
                replacement.tile_f16_capacity(),
            );
            let pass = self
                .direct_compose
                .as_mut()
                .ok_or(ShResidencyDrainError::GpuCapacity {
                    reason: "a streamed direct sparse growth swapped with no direct compose pass",
                })?
                .replace_sparse(section_id, replacement)?;
            pass.retire_rows();
            let retiring = RetiringDirectSparseGeneration {
                capacity_bytes: pass.capacity_bytes(),
                pass,
                complete: Arc::clone(&complete),
            };
            if section_id == DIRECT_DELTA_SECTION {
                self.retiring_direct_promotion = Some(retiring);
            } else {
                self.retiring_direct_animated = Some(retiring);
            }
            self.sparse_capacities.insert(section_id, capacity);
            families += 1;
        }
        if let Some(dense) = dense {
            self.swap_dense(dense, dense_capacity, device, sh, Arc::clone(&complete));
            families += 1;
        }
        // Every compose pass binds the live generation again: its dense
        // atlases and its sparse backings.
        self.indirect_compose.rebind_dense(
            device,
            self.shape,
            &self.base_view,
            &self.total_storage_view,
            &self.compose_indirection,
            sh,
        );
        let views = DirectPools {
            base_view: self.direct_base_view.as_ref(),
            promotion_free: self.direct_atlas.as_ref(),
            handoff: self.direct_handoff.as_ref(),
            intermediate: self.direct_intermediate.as_ref(),
        }
        .views(selection_weights)?;
        if let (Some(direct), Some(views)) = (self.direct_compose.as_mut(), views) {
            direct.rebind_dense(device, self.shape, views, &self.compose_indirection, sh);
        }
        self.active_capacity_bytes = self.active_capacity_for(
            self.shape,
            self.indirect_compose.active_pool_bytes(),
            self.direct_compose
                .as_ref()
                .map_or(0, StreamingDirectCompose::active_capacity_bytes),
        )?;
        if self.active_capacity_bytes > previous_active_capacity {
            self.growth.record(
                families,
                previous_active_capacity,
                self.active_capacity_bytes,
                started.elapsed(),
            );
        }
        Ok(Some(complete))
    }

    /// Move the arrived dense generation in, retiring the live one.
    fn swap_dense(
        &mut self,
        dense: DenseGeneration,
        capacity_bytes: u64,
        device: &GpuDevice,
        sh: &ShVolumeResources,
        complete: Arc<AtomicBool>,
    ) {
        let DenseGeneration {
            shape,
            probe_occlusion_enabled,
            textures: replacement,
            grid_info,
        } = dense;
        let (bind_group, mesh_bind_group) =
            create_sample_bind_groups(device, sh, &replacement, &grid_info, &self.depth_moments);
        let old = DenseTextures {
            base_format: std::mem::replace(&mut self.base_format, replacement.base_format),
            direct_format: std::mem::replace(&mut self.direct_format, replacement.direct_format),
            base: std::mem::replace(&mut self.base, replacement.base),
            total: std::mem::replace(&mut self.total, replacement.total),
            base_view: std::mem::replace(&mut self.base_view, replacement.base_view),
            total_storage_view: std::mem::replace(
                &mut self.total_storage_view,
                replacement.total_storage_view,
            ),
            total_sampled_view: std::mem::replace(
                &mut self.total_sampled_view,
                replacement.total_sampled_view,
            ),
            direct_base: std::mem::replace(&mut self.direct_base, replacement.direct_base),
            direct_base_view: std::mem::replace(
                &mut self.direct_base_view,
                replacement.direct_base_view,
            ),
            direct_atlas: std::mem::replace(&mut self.direct_atlas, replacement.direct_atlas),
            direct_handoff: std::mem::replace(&mut self.direct_handoff, replacement.direct_handoff),
            direct_intermediate: std::mem::replace(
                &mut self.direct_intermediate,
                replacement.direct_intermediate,
            ),
        };
        let old_grid_info = std::mem::replace(&mut self.grid_info, grid_info);
        self.bind_group = bind_group;
        self.mesh_bind_group = mesh_bind_group;
        self.shape = shape;
        self.probe_occlusion_enabled = probe_occlusion_enabled;
        old.retire_rows();
        old_grid_info.set_lifetime(postretro_memory::Lifetime::Retiring);
        self.retiring_dense = Some(RetiringDenseGeneration {
            capacity_bytes,
            dense: old,
            grid_info: old_grid_info,
            complete,
        });
    }

    /// Whether a family `plan` changes still holds a retired generation: its
    /// next one is created only once that one is gone, so no family holds
    /// more than two.
    pub(in crate::render::sh_streaming) fn plan_family_retiring(&self, plan: &GrowthPlan) -> bool {
        (plan.dense.is_some() && self.retiring_dense.is_some())
            || plan.sparse.keys().any(|&section_id| {
                sparse_family_has_retiring_generation(
                    section_id,
                    self.retiring_indirect.is_some(),
                    self.retiring_direct_promotion.is_some(),
                    self.retiring_direct_animated.is_some(),
                )
            })
    }
}

/// A swap's retirement fence: `complete` turns true once every submission
/// made so far completes. Armed only in the drain that lands the last
/// request sent before the swap, after that drain's submit, so no request
/// still out can write the retired generation once it drops.
pub(in crate::render::sh_streaming) fn arm_retirement(
    queue: &crate::render::uploads::UploadQueue,
    complete: Arc<AtomicBool>,
) {
    queue.raw().on_submitted_work_done(move || {
        complete.store(true, Ordering::Release);
    });
}
