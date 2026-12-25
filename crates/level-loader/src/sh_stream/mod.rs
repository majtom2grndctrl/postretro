//! Metadata-first SH streaming manifest and positional chunk reads.
//! See: context/lib/build_pipeline.md §PRL section IDs

mod boundary;
mod manifest;
mod metadata_base;
mod metadata_sparse;
mod positional_io;
mod projection;

pub use boundary::ShStreamingMode;
pub use boundary::{
    PreparedShCluster, ShChunkChecker, ShChunkVerdict, ShDrainBatch, ShDrainOutcome, ShStorage,
    check_sh_chunk,
};
pub(crate) use manifest::load_manifest_positionally;
pub use manifest::{ShStreamManifest, ShStreamSeamPortal};
#[cfg(test)]
pub(crate) use positional_io::observe_positional_reads;
pub(crate) use positional_io::{
    read_container_positionally, read_section_positionally, read_section_prefix_positionally,
    read_vec_at, read_vec_at_in_chunks, validate_positional_entry_bounds,
};
pub use projection::{
    ShStreamBaseMetadata, ShStreamDirectMetadata, ShStreamSourceMetadata, ShStreamSparseMetadata,
};

use crate::prl::PrlLoadError;

/// The variable naming SH's mode.
pub const SH_STREAMING_VAR: &str = "POSTRETRO_SH_STREAMING";

/// Resolve the developer/test gate only after id-50 structural validation.
/// A PRL without id 50 ignores this setting and loads whole, refused by name
/// if any SH body is omitted.
pub fn requested_streaming_mode() -> Result<ShStreamingMode, PrlLoadError> {
    Ok(explicit_streaming_mode()?.unwrap_or(ShStreamingMode::Async))
}

/// The mode `POSTRETRO_SH_STREAMING` names, or `None` when it is unset. A
/// caller with its own default reads this: static capture runs sync-proof
/// unless the variable names another mode.
pub fn explicit_streaming_mode() -> Result<Option<ShStreamingMode>, PrlLoadError> {
    match std::env::var(SH_STREAMING_VAR) {
        Err(std::env::VarError::NotPresent) => Ok(None),
        Ok(value) => parse_streaming_mode(&value).map(Some),
        Err(std::env::VarError::NotUnicode(_)) => Err(PrlLoadError::InvalidShStreamingMode {
            value: "<non-unicode>".into(),
        }),
    }
}

fn parse_streaming_mode(value: &str) -> Result<ShStreamingMode, PrlLoadError> {
    match value {
        "off" => Ok(ShStreamingMode::Off),
        "sync-proof" => Ok(ShStreamingMode::SyncProof),
        "async" => Ok(ShStreamingMode::Async),
        _ => Err(PrlLoadError::InvalidShStreamingMode {
            value: value.to_owned(),
        }),
    }
}

pub(super) fn stream_error(message: impl Into<String>) -> PrlLoadError {
    PrlLoadError::SectionValidation {
        section: "SH streaming",
        message: message.into(),
    }
}

#[cfg(test)]
mod tests;
