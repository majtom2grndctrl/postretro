// Executes one planned drain of both pools: checks what can refuse it, asks the
// stream thread for its batch, and updates the drain counters.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use postretro_level_loader::PreparedLightmapBlock;
use postretro_render_cpu::lightmap_pool::{PoolKind, RepackKind};

use super::{LightmapResidencyDrainError, LightmapStreamState};
use crate::render::GpuDevice;
use crate::render::uploads::UploadQueue;

/// What one drain asked the stream thread for.
#[derive(Debug, Default)]
pub(super) struct Executed {
    /// It asked for GPU work, not only for its outcomes' turn to land.
    pub(super) asked: bool,
    pub(super) uploads: u64,
    pub(super) table_writes: u64,
    /// A reset's old entries cleared, written with the table writes.
    pub(super) clears: u64,
    /// The uploads' payload bytes.
    pub(super) install_bytes: u64,
}

impl LightmapStreamState {
    /// Check the model's current plan against the device, then ask the stream
    /// thread for it, taking uploaded pairs' payloads out of `ready`. A
    /// refusal comes before any request, and the caller aborts the drain.
    /// `held`: the level is held through this drain or from it, so its
    /// slices hold it until they land.
    pub(super) fn execute(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        ready: &mut Vec<PreparedLightmapBlock>,
        held: bool,
    ) -> Result<Executed, LightmapResidencyDrainError> {
        let plan = self.model.plan();
        for kind in PoolKind::ALL {
            let pool = &plan.pools[kind];
            debug_assert!(
                pool.growth.is_none(),
                "the renderer's model spreads every growth"
            );
            debug_assert!(
                (pool.growth_slice.is_none() && pool.shrink_slice.is_none())
                    || plan.uploads.is_empty(),
                "a held drain uploads nothing"
            );
            debug_assert!(
                pool.second_writes.is_empty() && plan.next_table_writes.is_empty(),
                "a pool that changes size holds the level, so no job writes both generations"
            );
            debug_assert!(self.pools[kind].as_ref().is_none_or(|generation| {
                generation.live.array_layers() == self.model.live_layers(kind) + 1
            }));
            // The generation is created on the upload thread after this
            // drain; the device limit is checked before it is asked for.
            if let Some(growth) = pool.growth_request {
                let required_layers = growth.to_layers + 1;
                if required_layers > self.max_array_layers {
                    return Err(LightmapResidencyDrainError::GpuCapacity {
                        required_layers,
                        max_layers: self.max_array_layers,
                    });
                }
            }
        }
        #[cfg(test)]
        if std::mem::take(&mut self.fail_next_execute) {
            return Err(LightmapResidencyDrainError::GpuCapacity {
                required_layers: 0,
                max_layers: 0,
            });
        }
        self.request_plan(device, queue, ready, held)
    }

    /// Count what the drain planned and asked for. What lands counts in the
    /// drain it lands in (`apply_landed`): installs, copies and growths.
    pub(super) fn record_drain(&mut self, executed: Executed, started: std::time::Instant) {
        let plan = self.model.plan();
        let c = &mut self.counters;
        c.drains += 1;
        c.failed_installs += plan.failed.len() as u64;
        c.deferred_pairs += plan.deferred.len() as u64;
        c.evictions += plan.evicted.len() as u64;
        c.table_entries_written += executed.table_writes + executed.clears;
        c.last_drain_table_writes = executed.table_writes;
        c.entries_cleared += executed.clears;
        c.last_drain_clears = executed.clears;
        c.cut_pairs += plan.cut.len() as u64;
        c.band_cuts += plan.band_cut.len() as u64;
        c.last_drain_uploads = executed.uploads;
        c.last_drain_install_bytes = executed.install_bytes;
        if executed.asked {
            c.submissions += 1;
            let micros = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            c.last_drain_install_micros = micros;
            c.max_drain_install_micros = c.max_drain_install_micros.max(micros);
        }
        let steps = self.model.drain_steps();
        for step in 0..steps.ns.len() {
            c.step_ns[step] += steps.ns[step];
            c.step_units[step] += steps.units[step];
            c.step_ceiling_stops[step] += u64::from(steps.at_ceiling[step]);
        }
        c.target_units += steps.target_units;
        for kind in PoolKind::ALL {
            let pool = &plan.pools[kind];
            // A repack counts once, in the drain that plans it.
            c.repacks[kind] += u64::from(pool.repack.is_some());
            c.compactions[kind] +=
                u64::from(matches!(pool.repack, Some(RepackKind::Compaction(_))));
            c.compaction_rollbacks[kind] += u64::from(pool.compaction_rolled_back);
            // The model counts a generation in the drain that asks for it.
            c.pool_texture_sets[kind] +=
                u32::from(pool.growth_request.is_some() || pool.shrink_request.is_some());
            debug_assert_eq!(
                c.pool_texture_sets[kind],
                self.model.pool(kind).texture_allocations()
            );
        }
    }
}
