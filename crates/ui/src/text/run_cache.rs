// Upkeep of cosmic-text's shaped-run cache, which layout and drawing share:
// when it forgets, and which texts may share its entries.
// See: context/lib/ui.md §5

use std::hash::{DefaultHasher, Hash, Hasher};

use unicode_bidi::{BidiClass, bidi_class};

use super::FontSystem;

/// UI frames between clean-ups. An unused run lasts one to two of these.
/// Dropping one too early costs one reshape.
const CLEANUP_CADENCE: u32 = 120;

impl FontSystem {
    /// Count one UI frame, whether or not it drew text. Every
    /// `CLEANUP_CADENCE`th drops the shaped runs unused since the last clean-up:
    /// cosmic-text never evicts, so a changing number would grow the cache
    /// without bound.
    pub fn end_ui_frame(&mut self) {
        self.ui_frames_since_cleanup += 1;
        if self.ui_frames_since_cleanup == CLEANUP_CADENCE {
            self.ui_frames_since_cleanup = 0;
            self.cosmic.shape_run_cache.trim(0);
        }
    }

    /// A cached run names the font file it was shaped in, and a new family can
    /// change that choice for any text.
    pub(super) fn forget_shaped_runs(&mut self) {
        self.cosmic.shape_run_cache = Default::default();
    }
}

/// Glyph metadata for `content`, which nothing reads but the run cache's key.
/// The key leaves out direction, so `>>` shaped in English would draw
/// unmirrored in Hebrew. Text that can hold a right-to-left run therefore
/// shares only with copies of itself, and all other text shares freely.
pub(super) fn sharing_group(content: &str) -> usize {
    if !can_run_right_to_left(content) {
        return 0;
    }
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    // Never 0, the group of all other text.
    hasher.finish() as usize | 1
}

/// Letters, Arabic digits (symbols between two of them run right to left) and
/// the controls that force the direction. No other character starts such a run.
fn can_run_right_to_left(content: &str) -> bool {
    use BidiClass::{AL, AN, R, RLE, RLI, RLO};
    !content.is_ascii()
        && content
            .chars()
            .any(|c| matches!(bidi_class(c), R | AL | AN | RLE | RLI | RLO))
}
