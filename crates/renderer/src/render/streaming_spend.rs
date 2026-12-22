// Frame-thread time the streaming drains ahead of SH's took this frame: what a raised SH budget must leave out of the drains' one ceiling.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds: Shares, Drain limits)

use std::time::Duration;

use super::Renderer;

/// One frame's sum. Every streaming drain that runs before the SH drain adds
/// its time, planning included; one that did not run adds nothing.
#[derive(Debug, Default)]
pub(super) struct StreamingSpend(Duration);

impl StreamingSpend {
    /// A new frame: what an earlier one spent never reaches this one, even
    /// where that one ran no SH drain to read it.
    fn begin_frame(&mut self) {
        self.0 = Duration::ZERO;
    }

    pub(super) fn add(&mut self, spent: Duration) {
        self.0 = self.0.saturating_add(spent);
    }

    /// The frame's sum, for its SH drain.
    pub(super) fn take(&mut self) -> Duration {
        std::mem::take(&mut self.0)
    }
}

impl Renderer {
    /// Start a frame's streaming drains. Call before the first of them.
    pub fn begin_streaming_drains(&mut self) {
        self.streaming_spend.begin_frame();
    }

    /// Count `spent` against the frame's streaming ceiling: a drain ahead of
    /// the SH drain whose work, or part of it, runs outside the renderer.
    pub fn add_streaming_drain_time(&mut self, spent: Duration) {
        self.streaming_spend.add(spent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // P45: a frame's drains sum; a frame with no SH drain to read them leaves
    // nothing to the next; a drain that did not run counts nothing.
    #[test]
    fn a_frames_drains_sum_and_never_reach_another_frame() {
        let ms = Duration::from_millis;
        let mut spend = StreamingSpend::default();
        spend.begin_frame();
        spend.add(ms(2));
        spend.add(ms(1));
        assert_eq!(spend.take(), ms(3));
        spend.begin_frame();
        spend.add(ms(2));
        spend.begin_frame();
        assert_eq!(spend.take(), Duration::ZERO);
    }
}
