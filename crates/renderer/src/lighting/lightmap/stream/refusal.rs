// What a lightmap drain refuses: the errors it returns, the generation it checks, and pairs whose payload fits no block.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use std::fmt;

use postretro_level_loader::LightmapDrainBatch;
use postretro_render_cpu::lightmap_pool::payload_mismatch;

use super::LightmapStreamState;
use crate::render::LevelSetId;

/// A drain the renderer refused. No variant leaves any of the drain's own
/// plan in the pools, the table or the model, and none of it was asked for,
/// unless the stream itself failed. What the drain did for earlier ones before
/// it planned stands: the batch it landed, with its installs, its table writes
/// or a grown generation's whole swap, and any retirement it released. The
/// next drain that succeeds reports them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LightmapResidencyDrainError {
    /// The set does not stream its lightmap.
    NotStreaming,
    /// No built set holds the key: it was released, or never built. Says
    /// nothing of whether its level streams.
    UnknownSet(LevelSetId),
    /// The batch broke the drain contract: identity, block ids or ordering.
    InvalidBatch(String),
    /// The batch belongs to an older generation: a previous level's, or one
    /// this level has moved past.
    StaleGeneration { current: u64, received: u64 },
    /// A new generation must open with a target reset.
    GenerationResetRequired { current: u64, received: u64 },
    /// Growth needs more array layers (spare included) than the device has.
    /// The model plans within the device limit and defers a pair past it, so
    /// this means the model and the device disagree.
    GpuCapacity {
        required_layers: u32,
        max_layers: u32,
    },
    /// A batch failed to build, or the stream thread is gone. Fatal: no
    /// batch lands after it.
    Stream(String),
}

impl fmt::Display for LightmapResidencyDrainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotStreaming => write!(f, "the level set does not stream its lightmap"),
            Self::UnknownSet(set) => write!(f, "no built level set holds {set:?}"),
            Self::InvalidBatch(reason) => write!(f, "invalid lightmap drain batch: {reason}"),
            Self::StaleGeneration { current, received } => write!(
                f,
                "lightmap drain generation {received} is stale (renderer is at {current})"
            ),
            Self::GenerationResetRequired { current, received } => write!(
                f,
                "lightmap drain generation {received} (renderer at {current}) must open with a \
                 target reset"
            ),
            Self::GpuCapacity {
                required_layers,
                max_layers,
            } => write!(
                f,
                "lightmap pool growth needs {required_layers} array layers, device allows \
                 {max_layers}"
            ),
            Self::Stream(reason) => write!(f, "lightmap stream failed: {reason}"),
        }
    }
}

impl std::error::Error for LightmapResidencyDrainError {}

impl LightmapStreamState {
    pub(super) fn check_generation(
        &self,
        batch: &LightmapDrainBatch,
    ) -> Result<(), LightmapResidencyDrainError> {
        let received = batch.generation;
        let current = self.generation_high_water();
        if received <= self.generation_floor || received < self.generation {
            return Err(LightmapResidencyDrainError::StaleGeneration { current, received });
        }
        if received != self.generation && batch.target_reset.is_none() {
            return Err(LightmapResidencyDrainError::GenerationResetRequired { current, received });
        }
        Ok(())
    }

    /// Fail every planned upload whose payload cannot fill its block, before
    /// anything is recorded, so a pair uploads whole or not at all.
    pub(super) fn fail_mismatched_payloads(&mut self, batch: &LightmapDrainBatch) {
        let mut failed = std::mem::take(&mut self.failed_scratch);
        failed.clear();
        for upload in &self.model.plan().uploads {
            // A linear scan per upload: the drain's byte budget bounds the
            // batch, so this stays small beside the uploads themselves.
            let reason = match batch.ready.iter().find(|p| p.block == upload.block) {
                Some(prepared) => payload_mismatch(
                    &self.header,
                    (upload.width, upload.height),
                    self.model.masks(upload.block),
                    &prepared.payload,
                ),
                None => Some("no payload arrived".to_string()),
            };
            if let Some(reason) = reason {
                log::error!(
                    "[Renderer] Lightmap block {} pair rejected: {reason}; it stays non-resident",
                    upload.block
                );
                failed.push(upload.block);
            }
        }
        for &block in &failed {
            self.model
                .fail_install(block)
                .expect("a failed block is one of this drain's planned uploads");
        }
        self.failed_scratch = failed;
    }
}
