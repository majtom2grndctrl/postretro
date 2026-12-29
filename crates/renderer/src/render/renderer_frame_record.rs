// What a windowed run's per-frame record asks the renderer: each frame's GPU
// time, from whichever clock the adapter has, and the frame's counts.
// See: context/lib/rendering_pipeline.md §12

use std::time::Duration;

use super::uploads::PlaybackGpuSpan;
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

    /// Hands over every frame's GPU time that has come back, by its mark, in
    /// nanoseconds. Never waits.
    pub fn take_frame_gpu_times(&mut self, mut sink: impl FnMut(u64, u64)) {
        if let Some(clock) = self.queue.done_clock().as_mut() {
            clock.take(&mut |sample| sink(sample.frame, sample.nanos));
        }
        self.take_playback_gpu_samples(|sample| {
            if let PlaybackGpuSpan::Nanos(nanos) = sample.whole_frame {
                sink(sample.frame, nanos);
            }
        });
    }

    /// Waits up to `timeout` for the times still out, hands them over and stops
    /// timing.
    pub fn finish_frame_gpu_clock(&mut self, timeout: Duration, mut sink: impl FnMut(u64, u64)) {
        self.set_frame_mark(None);
        let clock = self.queue.done_clock().take();
        if let Some(clock) = clock {
            clock.finish(timeout, &mut |sample| sink(sample.frame, sample.nanos));
        }
        self.finish_playback_gpu_timing(timeout, |sample| {
            if let PlaybackGpuSpan::Nanos(nanos) = sample.whole_frame {
                sink(sample.frame, nanos);
            }
        });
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
