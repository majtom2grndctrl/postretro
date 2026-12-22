// A diffuse's alpha, as far as the class rule reads it, remembered in the
// stage cache by file content so that a warm build decodes no texture.
// See: context/lib/build_pipeline.md §Build Cache

use std::path::Path;

use crate::cache::{CacheKey, StageCache};

/// Cache stage for one diffuse file's [`LowestAlpha`].
pub(crate) const DIFFUSE_ALPHA_STAGE_ID: &str = "diffuse_alpha";
/// Bump when [`LowestAlpha`] changes meaning, or an image decoder update
/// changes the alpha it reads from the same bytes.
pub(crate) const DIFFUSE_ALPHA_STAGE_VERSION: u32 = 1;

/// The largest 8-bit alpha that is a hole: under one half, the pre-pass's cut.
const HOLE_ALPHA_MAX: u8 = 127;

/// The lowest alpha of any texel in an image, at the 8 bits the material bake
/// stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LowestAlpha(pub(crate) u8);

impl LowestAlpha {
    /// Some texel is a hole.
    pub(crate) fn has_hole(self) -> bool {
        self.0 <= HOLE_ALPHA_MAX
    }

    /// Some texel is partly clear, and none is a hole.
    pub(crate) fn is_partial(self) -> bool {
        !self.has_hole() && self.0 < u8::MAX
    }
}

/// Reads diffuse files, through the cache when the build has one.
pub(crate) struct DiffuseAlphas<'a> {
    cache: Option<&'a StageCache>,
    served: usize,
    missed: usize,
}

impl<'a> DiffuseAlphas<'a> {
    pub(crate) fn new(cache: Option<&'a StageCache>) -> Self {
        Self {
            cache,
            served: 0,
            missed: 0,
        }
    }

    /// The lowest alpha of the image at `path`; `None` when it does not read or
    /// decode, which is not remembered.
    pub(crate) fn read(&mut self, path: &Path) -> Option<LowestAlpha> {
        let file = std::fs::read(path).ok()?;
        let Some(cache) = self.cache else {
            return decode(&file);
        };
        let key = CacheKey::new(
            DIFFUSE_ALPHA_STAGE_ID,
            DIFFUSE_ALPHA_STAGE_VERSION,
            blake3::hash(&file).as_bytes(),
        );
        if let Some(&[alpha]) = cache.get(&key).as_deref() {
            self.served += 1;
            return Some(LowestAlpha(alpha));
        }
        self.missed += 1;
        let alpha = decode(&file)?;
        cache.put(&key, &[alpha.0]);
        Some(alpha)
    }

    /// One log line for the whole pass, a map having many textures.
    pub(crate) fn log_cache_use(&self) {
        let read = self.served + self.missed;
        if read > 0 {
            let outcome = if self.missed == 0 { "hit" } else { "miss" };
            log::info!(
                "[cache] {DIFFUSE_ALPHA_STAGE_ID} {outcome}: {} of {read} texture(s) hit",
                self.served
            );
        }
    }
}

fn decode(file: &[u8]) -> Option<LowestAlpha> {
    let image = image::load_from_memory(file).ok()?;
    if !image.color().has_alpha() {
        return Some(LowestAlpha(u8::MAX));
    }
    let lowest = image.to_rgba8().pixels().map(|pixel| pixel.0[3]).min();
    Some(LowestAlpha(lowest.unwrap_or(u8::MAX)))
}
