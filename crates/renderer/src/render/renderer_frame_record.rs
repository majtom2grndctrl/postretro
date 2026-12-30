// What a windowed run's per-frame record asks the renderer: each frame's GPU
// time, from whichever clock the adapter has, the frame's counts, and the long
// GPU calls other threads make.
// See: context/lib/rendering_pipeline.md §12

use std::time::Duration;

use super::gpu_calls::{CallMark, TimedCalls};
use super::uploads::{ClockDoubt, DoneClock, DoneSample, PlaybackGpuSample, PlaybackGpuSpan};
use super::*;

/// Where a frame's GPU time comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameGpuClock {
    /// GPU timing is not asked for.
    Off,
    /// The playback ring's timestamps: a frame's first marked encoder to the end
    /// of its frame encoder.
    Timestamps,
    /// The adapter has no timestamps. How long the GPU had the frame's
    /// submissions in hand, by the CPU's clock.
    SubmitToDone,
}

/// One marked frame's time on the GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameGpuTime {
    pub frame: u64,
    pub nanos: u64,
    /// How far out the reading may be, where the clock was late. Timestamps
    /// leave none.
    pub doubt: Option<ClockDoubt>,
}

/// What the last frame did, as its passes counted it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameCounts {
    /// SH rows composed for the running level, over all three passes; `None`
    /// when its SH does not stream.
    pub rows_composed: Option<u64>,
    /// The same for the levels held beside it.
    pub held_rows_composed: Option<u64>,
    /// Baked lights lit live.
    pub lights_promoted: u32,
}

fn by_clock(sample: DoneSample) -> FrameGpuTime {
    let DoneSample {
        frame,
        nanos,
        doubt,
    } = sample;
    FrameGpuTime {
        frame,
        nanos,
        doubt,
    }
}

fn by_timestamps(sample: &PlaybackGpuSample) -> Option<FrameGpuTime> {
    match sample.whole_frame {
        PlaybackGpuSpan::Nanos(nanos) => Some(FrameGpuTime {
            frame: sample.frame,
            nanos,
            doubt: None,
        }),
        _ => None,
    }
}

impl Renderer {
    /// Starts timing marked frames on the GPU, under per-pass GPU timing's own
    /// gate (`POSTRETRO_GPU_TIMING=1`).
    pub fn enable_frame_gpu_clock(&mut self) -> FrameGpuClock {
        match self.enable_playback_gpu_timing() {
            GpuTimingSupport::NotRequested => FrameGpuClock::Off,
            GpuTimingSupport::Enabled => FrameGpuClock::Timestamps,
            GpuTimingSupport::Unsupported => match self.queue.start_done_clock() {
                Ok(()) => FrameGpuClock::SubmitToDone,
                Err(error) => {
                    log::warn!("[Renderer] frames go untimed on the GPU: {error}");
                    FrameGpuClock::Off
                }
            },
        }
    }

    /// Hands over every marked frame's GPU time that has come back. Never waits.
    /// `Some` why, once, if the clock stopped by itself: no more will come.
    #[must_use]
    pub fn take_frame_gpu_times(&mut self, mut sink: impl FnMut(FrameGpuTime)) -> Option<String> {
        let mut clock = self.queue.done_clock();
        let take = |clock: &mut DoneClock| clock.take(&mut |sample| sink(by_clock(sample)));
        let stopped = clock.as_mut().and_then(take);
        if stopped.is_some() {
            *clock = None;
        }
        drop(clock);
        self.take_playback_gpu_samples(|sample| {
            by_timestamps(&sample).into_iter().for_each(&mut sink)
        });
        stopped
    }

    /// Waits up to `timeout` for the times still out, hands them over and stops
    /// timing. `Some` why, if the clock had stopped by itself.
    #[must_use]
    pub fn finish_frame_gpu_clock(
        &mut self,
        timeout: Duration,
        mut sink: impl FnMut(FrameGpuTime),
    ) -> Option<String> {
        self.set_frame_mark(None);
        let clock = self.queue.done_clock().take();
        let finish = |clock: DoneClock| clock.finish(timeout, &mut |sample| sink(by_clock(sample)));
        let stopped = clock.and_then(finish);
        self.finish_playback_gpu_timing(timeout, |sample| {
            by_timestamps(&sample).into_iter().for_each(&mut sink);
        });
        stopped
    }

    /// Times every long GPU call made off the calling thread, from now on. The
    /// frame thread calls this once; `None` after that.
    pub fn listen_to_calls(&self) -> Option<TimedCalls> {
        self.device.calls().listen()
    }

    /// Tells the calls' listener the stretch from now until the mark drops, as
    /// `what`. `None` with no listener.
    #[track_caller]
    pub fn mark_call(&self, what: &'static str) -> Option<CallMark> {
        self.device.calls().mark(what)
    }

    /// The last frame's counts. Reads what its passes left, and copies nothing.
    pub fn frame_counts(&self) -> FrameCounts {
        let Some(full) = self.full.as_ref() else {
            return FrameCounts::default();
        };
        let streaming = |level: &LevelResourceSet| {
            let streaming = level.sh_streaming.as_ref();
            streaming.map(|streaming| streaming.rows_composed())
        };
        let held = full.resident_levels.iter();
        let held = held.filter(|level| level.held_light.is_some());
        FrameCounts {
            rows_composed: full.level.as_ref().and_then(streaming),
            held_rows_composed: held.filter_map(streaming).reduce(|sum, rows| sum + rows),
            lights_promoted: full.promoted_depth_cache_promoted_count,
        }
    }
}
