//! Streamed lightmap cell blocks (ids 22/42): mode, manifest, load reads, drain boundary.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

mod boundary;
mod load;
mod manifest;
mod storage;

pub use boundary::{
    LightmapBlockClass, LightmapDrainBatch, LightmapDrainOutcome, LightmapPoolReport,
    LightmapRefusal, LightmapStreamingMode, LightmapTarget, PoolReport, PreparedLightmapBlock,
};
pub(crate) use load::{LightmapResidencyRead, read_lightmap_for_residency};
pub use manifest::{LightmapBlockFileRanges, LightmapStreamManifest};
pub(crate) use storage::LightmapResidencyInputs;
pub use storage::LightmapStorage;

use crate::prl::PrlLoadError;

/// The variable naming the lightmap's mode.
pub const LIGHTMAP_STREAMING_VAR: &str = "POSTRETRO_LIGHTMAP_STREAMING";

/// Resolve the developer/test gate for lightmap residency. Unset, or
/// `stream`, streams a level with a usable id-51 set; a level without one
/// runs all-resident regardless. `all-resident` loads every block at install:
/// the parity baseline, mirroring SH's `off`.
pub fn requested_lightmap_streaming_mode() -> Result<LightmapStreamingMode, PrlLoadError> {
    match std::env::var(LIGHTMAP_STREAMING_VAR) {
        Err(std::env::VarError::NotPresent) => Ok(LightmapStreamingMode::Stream),
        Ok(value) if value == "all-resident" => Ok(LightmapStreamingMode::AllResident),
        Ok(value) if value == "stream" => Ok(LightmapStreamingMode::Stream),
        Ok(value) => Err(lightmap_stream_error(format!(
            "{LIGHTMAP_STREAMING_VAR} must be `all-resident` or `stream`, got `{value}`"
        ))),
        Err(std::env::VarError::NotUnicode(_)) => Err(lightmap_stream_error(format!(
            "{LIGHTMAP_STREAMING_VAR} is not unicode"
        ))),
    }
}

pub(crate) fn lightmap_stream_error(message: impl Into<String>) -> PrlLoadError {
    PrlLoadError::SectionValidation {
        section: "lightmap streaming",
        message: message.into(),
    }
}

#[cfg(test)]
mod tests;
