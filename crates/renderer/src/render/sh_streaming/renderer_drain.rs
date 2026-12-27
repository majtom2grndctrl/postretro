//! The renderer's entry points into a level set's streamed SH residency: the
//! drain, capture's synchronous landing, and what the set reports.
//! See: context/lib/rendering_pipeline.md §4

use std::fmt;

#[cfg(test)]
use postretro_level_format::cluster_sh_payloads::DecodedClusterShPayload;
use postretro_level_loader::{DrainBounds, ShDrainBatch, ShDrainOutcome};
use postretro_render_cpu::streaming_ledger::StreamedDrain;

use super::{ShResidencyDrainError, ShResidencySnapshot, ShResidencyState, chunk_check};
use crate::render::Renderer;
use crate::render::cpu_stages::RenderStage;
use crate::render::level_resource_set::{
    LevelResourceSet, LevelSetId, LevelSetMiss, StreamingLevelSet,
};
use crate::render::streaming_spend::record_drain;
use crate::render::uploads::stream_landing::LandingPolicy;

/// The composed indirect tile a probe's word leads to, and where.
#[cfg(any(test, feature = "test-seams"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SampledShTile {
    pub slot: u32,
    /// Irradiance texels, no gutter, as the pool stores them.
    pub texels: Vec<u8>,
}

/// Why an SH drain placed nothing of its batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShSetDrainError {
    /// The set was not there to drain, or streams no SH; nothing changed.
    /// `ready` names the batch's clusters, for the controller that offered
    /// them to take back.
    Missed { miss: LevelSetMiss, ready: Vec<u32> },
    /// The batch broke the residency contract, or the set's stream failed.
    Residency(ShResidencyDrainError),
}

impl ShSetDrainError {
    fn missed(miss: LevelSetMiss, batch: ShDrainBatch) -> Self {
        Self::Missed {
            miss,
            ready: batch
                .ready
                .into_iter()
                .map(|ready| ready.chunk.cluster_id)
                .collect(),
        }
    }
}

impl fmt::Display for ShSetDrainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missed { miss, .. } => write!(f, "{miss}"),
            Self::Residency(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ShSetDrainError {}

impl Renderer {
    /// Drain the loader-owned batch into the built set `set`, published or
    /// not. The controller that offered it applies the returned permit and
    /// ready-byte outcome; it never observes renderer pool slots.
    ///
    /// Call after the set's lightmap and probe drains, whose time bounds a
    /// raised SH budget, and before the frame that draws the set. The outcome
    /// is this call's alone, so a frame that then fails or acquires no
    /// surface never hides it.
    pub fn drain_sh_residency(
        &mut self,
        set: LevelSetId,
        mut batch: ShDrainBatch,
    ) -> Result<ShDrainOutcome, ShSetDrainError> {
        // Frames compose the published set: its clusters wait for that.
        let drawn = self.active_level_set() == Some(set);
        if drawn {
            batch.settle.clear();
        }
        let cpu = std::rc::Rc::clone(&self.drain_cpu);
        let _scope = cpu.scope(RenderStage::ShDrain);
        let Self {
            device,
            queue,
            full,
            streaming_spend,
            ..
        } = self;
        let Some(StreamingLevelSet {
            level,
            stream_thread,
            uploads,
        }) = full.as_mut().and_then(|full| full.streaming_level_set(set))
        else {
            return Err(ShSetDrainError::missed(
                LevelSetMiss::UnknownSet(set),
                batch,
            ));
        };
        let LevelResourceSet {
            lane_rank,
            sh_streaming,
            sh_volume_resources,
            promoted_static_weight_buffer,
            ..
        } = level;
        let Some(state) = sh_streaming.as_mut() else {
            return Err(ShSetDrainError::missed(
                LevelSetMiss::NotStreaming(set),
                batch,
            ));
        };
        // What the drain makes lives as long as the set, published or not.
        let _lifetime = postretro_memory::lifetime(set.lifetime());
        state.set_drawn(drawn);
        state.attach_stream(stream_thread, lane_rank);
        // A growth's generation builds on the renderer's upload thread, ahead
        // of any level load queued there.
        if state.growth_needs_uploads()
            && let Some(uploads) = uploads.submitter()
        {
            state.attach_growth_uploads(uploads);
        }
        state.meter.open(cpu.gate().is_enabled());
        state.set_earlier_spend(streaming_spend.ahead_of_sh());
        let bounds = batch.bounds;
        let drained = state.drain(
            device,
            queue,
            sh_volume_resources,
            promoted_static_weight_buffer,
            batch,
        );
        state.meter.close();
        if !matches!(bounds, DrainBounds::Left(_)) {
            let landed = state.meter.landed_slices();
            let zeroes = state.growth_asked_zeroing();
            streaming_spend.record_sh_gpu(landed.bytes, landed.copies, zeroes);
        }
        let spend = state.meter.fixed.last_spend();
        record_drain(streaming_spend, set, StreamedDrain::Sh, &bounds, spend);
        drained.map_err(ShSetDrainError::Residency)
    }

    /// Land every SH batch of `set` before the drain that asks for it
    /// returns: capture's synchronous path. Play lands bounded and never
    /// waits.
    pub fn land_sh_synchronously(&mut self, set: LevelSetId) -> Result<(), LevelSetMiss> {
        let state = self
            .level_set_mut(set)?
            .sh_streaming
            .as_mut()
            .ok_or(LevelSetMiss::NotStreaming(set))?;
        state.set_landing_policy(LandingPolicy::Synchronous);
        state.limits_off = true;
        Ok(())
    }

    /// Settle the streamed SH a frame is about to sample, after its compose
    /// passes recorded and before it submits: `composed` says each one
    /// encoded. Rows that never composed are then sampled by no draw of the
    /// frame. An error fails the frame.
    pub(in crate::render) fn finish_streamed_sh_compose(
        &mut self,
        composed: bool,
    ) -> Result<(), ShResidencyDrainError> {
        let Self { queue, full, .. } = self;
        let Some(level) = full.as_mut().and_then(|full| full.level.as_mut()) else {
            return Ok(());
        };
        let Some(state) = level.sh_streaming.as_mut() else {
            return Ok(());
        };
        let references = level.sh_volume_resources.depth_tiles.references();
        self.sh_withdrawn = state.finish_first_compose(queue, references, composed)?;
        Ok(())
    }

    /// What `set`'s streamed SH holds.
    pub fn sh_residency_snapshot(
        &self,
        set: LevelSetId,
    ) -> Result<ShResidencySnapshot, LevelSetMiss> {
        self.level_set(set)?
            .sh_streaming
            .as_ref()
            .map(ShResidencyState::snapshot)
            .ok_or(LevelSetMiss::NotStreaming(set))
    }

    /// Fail the published set's streamed indirect compose from here on, or
    /// let it encode again, as a device that refused it would.
    #[cfg(any(test, feature = "test-seams"))]
    pub fn fail_streamed_sh_compose(&mut self, failing: bool) {
        let state = self.level_mut().sh_streaming.as_mut();
        let passes: &[_] = if failing {
            &[super::compose_plan::ComposePass::Indirect]
        } else {
            &[]
        };
        state
            .expect("the published set streams SH")
            .fail_compose_passes(passes);
    }

    /// The published set's composed indirect atlas, every layer.
    #[cfg(any(test, feature = "test-seams"))]
    pub fn read_streamed_sh_indirect(&self) -> Vec<u8> {
        let state = self.level().sh_streaming.as_ref();
        let gpu = state.and_then(|state| state.gpu.as_ref());
        let gpu = gpu.expect("the published set streams SH");
        super::gpu::pool_readback_test_support::read_pool(&self.device, &self.queue, &gpu.total)
    }

    /// Every probe `set`'s frames sample, by dense index, read off the GPU: the
    /// word the shader follows, which a move changes later than its CPU mirror,
    /// and the tile there.
    #[cfg(any(test, feature = "test-seams"))]
    pub fn read_sampled_sh_tiles(
        &self,
        set: LevelSetId,
    ) -> Result<std::collections::BTreeMap<u32, SampledShTile>, LevelSetMiss> {
        use super::gpu::pool_readback_test_support::{read_pool, tile_texels};
        let level = self.level_set(set)?;
        let state = level.sh_streaming.as_ref();
        let state = state.ok_or(LevelSetMiss::NotStreaming(set))?;
        let gpu = state.gpu.as_ref().expect("streamed SH holds pools");
        let atlas = read_pool(&self.device, &self.queue, &gpu.total);
        let moments = read_pool(&self.device, &self.queue, &gpu.depth_moments);
        // A moment texel's B and A are its probe's word.
        let words = moments.as_chunks::<8>().0.iter();
        let words = words.map(|&[_, _, _, _, a, b, c, d]| u32::from_le_bytes([a, b, c, d]));
        Ok((0..)
            .zip(words)
            .filter(|&(_, word)| word != 0)
            .map(|(dense, word)| {
                let slot = word >> super::PROBE_INDIRECTION_SLOT_SHIFT;
                let texels = tile_texels(&atlas, gpu.shape, slot);
                (dense, SampledShTile { slot, texels })
            })
            .collect())
    }

    /// The content checks `set`'s streamed SH chunks need, for whatever
    /// decodes them to run beside the decode: every chunk handed to
    /// [`Self::drain_sh_residency`] carries its verdict. `Ok(None)` when the
    /// set streams nothing the renderer checks.
    pub fn sh_chunk_checker(
        &self,
        set: LevelSetId,
    ) -> Result<Option<std::sync::Arc<dyn postretro_level_loader::ShChunkChecker>>, LevelSetMiss>
    {
        let level = self.level_set(set)?;
        if level.sh_streaming.is_none() {
            return Err(LevelSetMiss::NotStreaming(set));
        }
        Ok(chunk_check::ShChunkChecks::for_level(
            &level.sh_volume_resources.mover_channel,
        ))
    }

    /// [`Self::sh_chunk_checker`]'s verdict on `chunk` (tests that hand the
    /// renderer chunks they decoded themselves).
    #[cfg(test)]
    pub(crate) fn check_sh_chunk(
        &self,
        set: LevelSetId,
        chunk: &DecodedClusterShPayload,
    ) -> postretro_level_loader::ShChunkVerdict {
        let checker = self.sh_chunk_checker(set).ok().flatten();
        postretro_level_loader::check_sh_chunk(checker.as_deref(), chunk)
    }
}

#[cfg(test)]
mod tests {
    use postretro_level_loader::{PreparedShCluster, load_prl};
    use postretro_render_data::material::TextureMaterial;

    use super::*;
    use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
    use crate::render::{PreviousLevelSet, level_world_to_geometry};

    #[test]
    fn a_landed_cluster_waits_for_frames_on_the_published_set_alone() {
        let test = "a_landed_cluster_waits_for_frames_on_the_published_set_alone";
        let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
            return;
        };
        let (_temp, path) = super::super::write_nine_cluster_prl();
        let mut manifest = None;
        let [unpublished, published] = [(); 2].map(|()| {
            let mut world = load_prl(path.to_str().unwrap()).unwrap();
            manifest = world.sh_stream_manifest().cloned();
            renderer.normalize_world_uvs(&mut world);
            let payloads = world.take_gpu_lighting_payloads();
            let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
            let geometry = level_world_to_geometry(&world, &materials);
            let set = renderer.build_level_set(&geometry, payloads).unwrap();
            renderer.publish_level_set(set, PreviousLevelSet::KeepResident);
            set
        });
        let manifest = manifest.expect("the level streams SH");
        for (set, generation, composed) in [(published, 1, true), (unpublished, 2, false)] {
            renderer.land_sh_synchronously(set).unwrap();
            let chunk = manifest.read_and_decode_cluster(0).unwrap();
            let batch = ShDrainBatch {
                generation,
                content_tag: manifest.content_tag(),
                target_reset: Some(vec![1]),
                mandatory: vec![0],
                ready: vec![PreparedShCluster {
                    verdict: renderer.check_sh_chunk(set, &chunk),
                    generation,
                    content_tag: manifest.content_tag(),
                    chunk,
                }],
                ..ShDrainBatch::default()
            };
            let outcome = renderer.drain_sh_residency(set, batch).unwrap();
            assert_eq!(outcome.installed, [0]);
            assert_eq!(outcome.sampleable, [0u32; 0], "no frame has composed it");
            let level = renderer.level_set(set).unwrap();
            let state = level.sh_streaming.as_ref().unwrap();
            assert_eq!(state.a_cluster_will_turn_sampleable(|_| true), composed);
        }
    }
}
