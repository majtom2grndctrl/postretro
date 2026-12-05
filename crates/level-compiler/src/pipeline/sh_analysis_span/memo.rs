// The SH analysis memo: the span's output sections as one build-cache entry, keyed on digests of what it reads.
// See: context/lib/build_pipeline.md §Build Cache (SH analysis)

mod entry;
mod key;

use crate::cache::{CacheKey, StageCache};

pub(crate) use entry::{AnalysisOutputRefs, AnalysisOutputs};
pub(crate) use key::{AnalysisKeyInputs, AnalysisSettings};
#[cfg(test)]
pub(crate) use key::{SH_ANALYSIS_STAGE_ID, SH_ANALYSIS_STAGE_VERSION};

/// The build cache as the SH analysis reads and writes it. The entry holds
/// sections and warnings only: no record, hit list or per-light value. It
/// stands in for no other entry (the bakes before the span read their own
/// every build), so a hit marks only itself used.
pub(crate) struct AnalysisMemo<'a> {
    cache: &'a StageCache,
    key: CacheKey,
}

impl<'a> AnalysisMemo<'a> {
    /// The memo for `inputs`, or `None` when a section refuses its wire
    /// contract, which a digest needs: the span then runs uncached.
    pub(crate) fn open(cache: &'a StageCache, inputs: &AnalysisKeyInputs<'_>) -> Option<Self> {
        match key::analysis_key(inputs) {
            Ok(key) => Some(Self { cache, key }),
            Err(error) => {
                log::warn!("[cache] sh_analysis not keyed, analysing uncached: {error:#}");
                None
            }
        }
    }

    /// The stored outputs, or `None` on a miss. An entry that does not
    /// decode, or whose id 34 is laid on another grid than `grid`, misses
    /// with a warning.
    pub(crate) fn load(&self, grid: [u32; 3]) -> Option<AnalysisOutputs> {
        let loaded = self.cache.get(&self.key).and_then(|bytes| {
            let decoded = entry::decode_entry(&bytes).filter(|outputs| {
                outputs.sh_volume.grid_dimensions == grid
                    && outputs.packed_sh_volume.grid_dimensions == grid
            });
            if decoded.is_none() {
                log::warn!("[cache] corrupt sh_analysis entry, analysing afresh");
            }
            decoded
        });
        log::info!(
            "[cache] sh_analysis {}",
            if loaded.is_some() { "hit" } else { "miss" }
        );
        loaded
    }

    /// Write the span's outputs, streamed from the sections in place.
    pub(crate) fn store(&self, outputs: &AnalysisOutputRefs<'_>) {
        match entry::entry_len(outputs) {
            Ok(len) => self
                .cache
                .put_streamed(&self.key, len, |writer| entry::write_entry(writer, outputs)),
            Err(error) => log::warn!("[cache] sh_analysis not cached: {error:#}"),
        }
    }
}
