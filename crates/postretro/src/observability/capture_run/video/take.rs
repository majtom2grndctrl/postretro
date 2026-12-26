// One recording: the frames it wants of the run, the camera they are drawn
// from, and the file they end in.
// See: context/lib/rendering_pipeline.md §7.8

use std::path::Path;

use anyhow::{Context, Result};

use super::encoder::Encoder;
use super::request::{VideoRequest, VideoView};
use super::schedule::{FrameSchedule, VideoFrame};
use crate::capture::{CameraPose, CaptureTempFile};
use crate::render::FirstPersonPass;

/// Writes its file under a temporary name until [`Self::finish`].
pub(in crate::observability::capture_run) struct VideoTake {
    request: VideoRequest,
    schedule: FrameSchedule,
    // Before `file`, so it is stopped before the file is removed.
    encoder: Encoder,
    file: CaptureTempFile,
}

/// What one frame of a video is drawn from.
pub(in crate::observability::capture_run) enum FrameCamera {
    /// The player's own view, with or without the weapon.
    Player(FirstPersonPass),
    Placed(CameraPose),
}

impl VideoTake {
    /// Records `request` of a run of `run_ticks`, through the encoder `ffmpeg`
    /// names, or the one on `PATH`.
    pub(in crate::observability::capture_run) fn start(
        request: &VideoRequest,
        run_ticks: u32,
        ffmpeg: Option<&Path>,
    ) -> Result<Self> {
        let file = CaptureTempFile::beside(&request.output)?;
        let encoder = Encoder::start(ffmpeg, file.path(), request.resolution)?;
        Ok(Self {
            request: request.clone(),
            schedule: FrameSchedule::new(request, run_ticks),
            encoder,
            file,
        })
    }

    /// The frame that shows the state after `tick` ticks.
    pub(in crate::observability::capture_run) fn frame_on(&self, tick: u32) -> VideoFrame {
        self.schedule.frame_on(tick)
    }

    pub(in crate::observability::capture_run) fn camera_of(
        &self,
        frame: VideoFrame,
    ) -> FrameCamera {
        match &self.request.view {
            VideoView::Player { viewmodel: true } => FrameCamera::Player(FirstPersonPass::Record),
            VideoView::Player { viewmodel: false } => FrameCamera::Player(FirstPersonPass::Omit),
            VideoView::Camera(path) => FrameCamera::Placed(path.pose_at(frame.time())),
        }
    }

    /// Hands over the next recorded frame's pixels.
    pub(in crate::observability::capture_run) fn send(&mut self, rgba: &[u8]) -> Result<()> {
        self.encoder.send(rgba)
    }

    /// Ends the video and gives it its name.
    pub(in crate::observability::capture_run) fn finish(self) -> Result<()> {
        let output = &self.request.output;
        self.encoder
            .finish()
            .and_then(|()| self.file.publish(output))
            .with_context(|| format!("capture.video to `{}` failed", output.display()))
    }

    /// What an error says of a tick whose frame did not draw or was not taken.
    pub(in crate::observability::capture_run) fn failure(&self, completed_ticks: u32) -> String {
        format!(
            "capture.video at tick {completed_ticks} to `{}` failed",
            self.request.output.display()
        )
    }
}
