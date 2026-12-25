//! A controller beside the running level: its waits are nobody's lateness yet,
//! so they raise no budget, log no ceiling and count no visible miss, and at
//! its promotion every count starts from zero.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds: Settling; Streaming frame bounds, Two loads)

use super::*;

impl ShResidencyController {
    /// The controller's level streams beside the running one from here on.
    pub(crate) fn stream_beside(&mut self) {
        self.beside = true;
    }

    /// The level is the running one now. A cluster still waiting waits from
    /// the next drain on, whatever it waited before.
    pub(crate) fn promote(&mut self) {
        self.beside = false;
        self.stream_waits.clear();
        self.mandatory_waits.clear();
        self.paused_waits.clear();
    }
}
