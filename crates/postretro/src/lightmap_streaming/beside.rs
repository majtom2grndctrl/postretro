//! A controller beside the running level: a wait or hold of its is nobody's
//! lateness yet, so it reaches no ceiling and counts no visible miss, and at
//! its promotion every count starts from zero.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency; Streaming frame bounds, Two loads)

use super::*;

impl LightmapResidencyController {
    /// The controller's level streams beside the running one from here on.
    pub(crate) fn stream_beside(&mut self) {
        self.beside = true;
    }

    /// The level is the running one now. A hold, a growth or a cut pair still
    /// waiting waits from here, whatever it waited before.
    pub(crate) fn promote(&mut self) {
        self.beside = false;
        self.hold_frames = 0;
        self.growth_wait_frames = self.growth_wait_frames.map(|_| 0);
        for &block in &self.cut_queue {
            self.slots[block as usize].cut_since = Some(self.counters.drains);
        }
    }
}
