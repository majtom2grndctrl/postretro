// The frames a video run draws, and which of them the video holds.
// See: context/lib/rendering_pipeline.md §7.8

use super::request::VideoRequest;
use super::sheet::FrameLabel;
use super::slow::SlowSpan;

/// One drawn frame. Its place in the video follows from its tick alone, never
/// from how long it took to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::observability::capture_run) struct VideoFrame {
    /// The tick it shows, or the last before the moment it shows.
    tick: u32,
    /// How far past `tick`, as a numerator and a denominator.
    past: Option<(u32, u32)>,
    /// Whether the video holds it. The run draws the others too, so fades and
    /// history stand at the first recorded frame as they would in play.
    pub(in crate::observability::capture_run) recorded: bool,
}

impl VideoFrame {
    /// When it shows the run, in ticks.
    pub(in crate::observability::capture_run) fn time(self) -> f64 {
        f64::from(self.tick) + self.fraction()
    }

    /// How far it is from its tick to the next: 0 on the tick, never 1.
    pub(in crate::observability::capture_run) fn fraction(self) -> f64 {
        self.past
            .map_or(0.0, |(part, whole)| f64::from(part) / f64::from(whole))
    }

    /// What names it on a contact sheet.
    pub(super) fn label(self) -> FrameLabel {
        FrameLabel {
            tick: self.tick,
            past: self.past,
        }
    }
}

/// Every frame of a video run, in the order they draw.
pub(super) struct FrameSchedule {
    first_tick: u32,
    last_tick: u32,
    slow: Vec<SlowSpan>,
}

impl FrameSchedule {
    /// For `request` in a run of `run_ticks`.
    pub(super) fn new(request: &VideoRequest, run_ticks: u32) -> Self {
        Self {
            first_tick: request.from,
            last_tick: request.last_tick(run_ticks),
            slow: request.slow.clone(),
        }
    }

    /// How many frames the video holds.
    pub(super) fn recorded_frames(&self) -> u32 {
        let ticks = u64::from(self.last_tick - self.first_tick) + 1;
        let added = self
            .slow
            .iter()
            .map(|span| u64::from(span.to - span.from) * u64::from(span.factor - 1));
        // No run lasts long enough to draw as many as this.
        u32::try_from(ticks + added.sum::<u64>()).unwrap_or(u32::MAX)
    }

    /// The frame that shows the state after `tick` ticks.
    pub(super) fn frame_on(&self, tick: u32) -> VideoFrame {
        VideoFrame {
            tick,
            past: None,
            recorded: (self.first_tick..=self.last_tick).contains(&tick),
        }
    }

    /// The frames between the tick before `tick` and `tick` itself, the
    /// earliest first. None outside a slow span; within one, every one recorded.
    pub(super) fn frames_before(&self, tick: u32) -> impl Iterator<Item = VideoFrame> + use<> {
        let within = |span: &&SlowSpan| span.from < tick && tick <= span.to;
        let factor = self.slow.iter().find(within).map_or(1, |span| span.factor);
        (1..factor).map(move |part| VideoFrame {
            tick: tick - 1,
            past: Some((part, factor)),
            recorded: true,
        })
    }
}

#[cfg(test)]
#[path = "schedule_tests.rs"]
mod tests;
