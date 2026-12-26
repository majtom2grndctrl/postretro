// The frames a video run draws, and which of them the video holds.
// See: context/lib/rendering_pipeline.md §7.8

use super::request::VideoRequest;
use super::sheet::FrameLabel;

/// One drawn frame. Its place in the video follows from its tick alone, never
/// from how long it took to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::observability::capture_run) struct VideoFrame {
    tick: u32,
    /// Whether the video holds it. The run draws the others too, so fades and
    /// history stand at the first recorded frame as they would in play.
    pub(in crate::observability::capture_run) recorded: bool,
}

impl VideoFrame {
    /// When it shows the run, in ticks.
    pub(in crate::observability::capture_run) fn time(self) -> f64 {
        f64::from(self.tick)
    }

    /// What names it on a contact sheet.
    pub(super) fn label(self) -> FrameLabel {
        FrameLabel {
            tick: self.tick,
            past: None,
        }
    }
}

/// Every frame of a video run, in the order they draw.
pub(super) struct FrameSchedule {
    first_tick: u32,
    last_tick: u32,
}

impl FrameSchedule {
    /// For `request` in a run of `run_ticks`.
    pub(super) fn new(request: &VideoRequest, run_ticks: u32) -> Self {
        Self {
            first_tick: request.from,
            last_tick: request.last_tick(run_ticks),
        }
    }

    /// How many frames the video holds.
    pub(super) fn recorded_frames(&self) -> u32 {
        self.last_tick - self.first_tick + 1
    }

    /// The frame that shows the state after `tick` ticks.
    pub(super) fn frame_on(&self, tick: u32) -> VideoFrame {
        VideoFrame {
            tick,
            recorded: (self.first_tick..=self.last_tick).contains(&tick),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::request::VideoView;
    use super::*;

    /// The ticks a video from `from` to `to` holds of a run of `run_ticks`, which
    /// must be as many as the schedule says ahead.
    fn recorded(from: u32, to: Option<u32>, run_ticks: u32) -> Vec<u32> {
        let request = VideoRequest {
            output: Some("a.mp4".into()),
            sheet: None,
            resolution: [64, 48],
            from,
            to,
            view: VideoView::Player { viewmodel: false },
        };
        let schedule = FrameSchedule::new(&request, run_ticks);
        let ticks: Vec<u32> = (0..=run_ticks)
            .map(|tick| schedule.frame_on(tick))
            .filter(|frame| frame.recorded)
            .map(|frame| frame.tick)
            .collect();
        assert_eq!(schedule.recorded_frames() as usize, ticks.len());
        ticks
    }

    #[test]
    fn schedule_records_one_frame_for_each_tick_of_the_span_ends_included() {
        let span = recorded(60, Some(200), 240);
        assert_eq!(span.len(), 141);
        assert_eq!((span[0], span[140]), (60, 200));
    }

    // The installed level is a frame of its own before the first tick runs.
    #[test]
    fn schedule_without_a_span_records_the_installed_level_and_every_tick() {
        assert_eq!(recorded(0, None, 60), (0..=60).collect::<Vec<_>>());
        assert_eq!(recorded(58, None, 60), [58, 59, 60]);
        assert_eq!(recorded(0, Some(1), 60), [0, 1]);
    }
}
