// Mover depth live tiles, per frame: bring every live tile a moved mover
// covers to this frame's t′ and point its probe's reference at it, on the
// upload batch that precedes the frame's draws. Every frame entry runs it
// once on the published level, after that level's SH drain and before
// anything records, so direct and bounce compose and the live tiles all read
// the same t′.
// See: context/lib/rendering_pipeline.md §4 (Direction-aware probe
// visibility, Mover state lighting)

use super::Renderer;
use super::cpu_stages::RenderStage;
use super::level_resource_set::LevelResourceSet;
use super::mover_travel::MoverTravel;
use super::sh_depth_tile_rewrite::DepthTexels;
use super::sh_streaming::{ShResidencyDrainError, ShResidencyState};
use super::sh_volume::ShVolumeResources;
use super::uploads::UploadQueue;
use crate::render::GpuDevice;

impl Renderer {
    /// Write this frame's live tiles and reference moves on the published
    /// level. Nothing without a level: a hand-over before install is dropped
    /// by the state table, and install resets it. Its CPU counts with the
    /// level's SH drain.
    pub(super) fn write_mover_depth_tiles(&mut self) -> Result<(), ShResidencyDrainError> {
        let cpu = std::rc::Rc::clone(&self.cpu_frame);
        let _scope = cpu.scope(RenderStage::ShDrain);
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let Some(full) = full.as_mut() else {
            return Ok(());
        };
        let Some(level) = full.level.as_mut() else {
            return Ok(());
        };
        if let Some(state) = level.sh_streaming.as_mut() {
            state.meter.reopen_for_mover_depth(cpu.gate().is_enabled());
        }
        let written = level.write_mover_depth_tiles(device, queue, full.mover_travel.states());
        if let Some(state) = level.sh_streaming.as_mut() {
            state.meter.close();
        }
        written
    }
}

impl LevelResourceSet {
    /// [`Renderer::write_mover_depth_tiles`] on this set.
    pub(in crate::render) fn write_mover_depth_tiles(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        states: &[MoverTravel],
    ) -> Result<(), ShResidencyDrainError> {
        write_mover_depth_tiles(
            &mut self.sh_volume_resources,
            self.sh_streaming.as_mut(),
            device,
            queue,
            states,
        )
    }
}

/// Plan one frame's live tiles from `states` and stage them, then move the
/// probe references the plan names. A whole-loaded level stages its
/// reference texels on the frame batch with the tiles; a streamed one
/// (`streaming`) flushes them now, after the drain that already ran. The
/// mover changes commit only once every reference move landed; a failure
/// keeps them, so the next frame plans the same writes and moves again.
pub(in crate::render) fn write_mover_depth_tiles(
    sh: &mut ShVolumeResources,
    streaming: Option<&mut ShResidencyState>,
    device: &GpuDevice,
    queue: &UploadQueue,
    states: &[MoverTravel],
) -> Result<(), ShResidencyDrainError> {
    let ShVolumeResources {
        mover_channel,
        depth_tiles,
        probe_indirection_words,
        grid_dimensions,
        depth_moment_texture,
        ..
    } = sh;
    mover_channel.set_states(states);
    let changes = mover_channel.plan_depth(|first, count, bytes| {
        depth_tiles.write_live_tiles(queue, first, count, bytes);
    });
    let moved = if changes.is_empty() {
        Ok(())
    } else {
        move_references(
            changes,
            DepthTexels {
                depth_tiles,
                probe_indirection_words,
                grid_dimensions: *grid_dimensions,
                depth_moment_texture,
            },
            streaming,
            device,
            queue,
        )
    };
    match moved {
        Ok(()) => mover_channel.commit_depth(),
        Err(_) => mover_channel.abandon_depth(),
    }
    moved
}

/// Point each probe `changes` names at its live tile or back at its base,
/// and on a streamed level flush the texels now.
fn move_references(
    changes: &[(u32, Option<u16>)],
    mut texels: DepthTexels<'_>,
    mut streaming: Option<&mut ShResidencyState>,
    device: &GpuDevice,
    queue: &UploadQueue,
) -> Result<(), ShResidencyDrainError> {
    for &(probe, tile) in changes {
        // Depth records name valid probes of this lattice and live tiles
        // inside this texture (both checked at load), so a refusal here is a
        // broken install, not data.
        texels
            .set_reference(streaming.as_deref_mut(), queue, probe, tile)
            .map_err(|error| {
                ShResidencyDrainError::InvalidBatch(format!(
                    "mover depth live tile reference for probe {probe}: {error}"
                ))
            })?;
    }
    if let Some(streaming) = streaming {
        streaming.flush_depth_tile_texels_now(device, queue, texels.depth_tiles.references())?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "mover_depth_tiles_tests.rs"]
mod tests;
