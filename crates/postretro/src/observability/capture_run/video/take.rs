// One recording: the frames it wants of the run, and the file they end in.
// See: context/lib/rendering_pipeline.md §7.8

use anyhow::{Context, Result};

use super::encoder::Encoder;
use super::request::VideoRequest;
use crate::capture::CaptureTempFile;
use crate::render::FirstPersonPass;

/// Writes its file under a temporary name until [`Self::finish`].
pub(in crate::observability::capture_run) struct VideoTake {
    request: VideoRequest,
    // Before `file`, so it is stopped before the file is removed.
    encoder: Encoder,
    file: CaptureTempFile,
}

impl VideoTake {
    pub(in crate::observability::capture_run) fn start(request: &VideoRequest) -> Result<Self> {
        let file = CaptureTempFile::beside(&request.output)?;
        let encoder = Encoder::start(file.path(), request.resolution)?;
        Ok(Self {
            request: request.clone(),
            encoder,
            file,
        })
    }

    pub(in crate::observability::capture_run) fn first_person(&self) -> FirstPersonPass {
        if self.request.viewmodel {
            FirstPersonPass::Record
        } else {
            FirstPersonPass::Omit
        }
    }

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

    /// What an error says of a tick the video has no frame of.
    pub(in crate::observability::capture_run) fn failure(&self, completed_ticks: u32) -> String {
        format!(
            "capture.video at tick {completed_ticks} to `{}` failed",
            self.request.output.display()
        )
    }
}
