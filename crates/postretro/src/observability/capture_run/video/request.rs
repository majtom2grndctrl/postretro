// The `capture.video` key: its JSON, the checks on it, and the typed request.
// See: context/lib/rendering_pipeline.md §7.8

use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer};
use thiserror::Error;

use super::camera_json::{CameraError, CameraJson};
use super::camera_path::CameraPath;
use crate::capture::{ViewError, validate_resolution};
use crate::observability::runspec::named;

/// A video of a span of the run.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct VideoRequest {
    /// Resolves against the working directory, as the runspec's `map` does.
    pub(crate) output: PathBuf,
    /// Both even: H.264 halves the colour planes.
    pub(crate) resolution: [u32; 2],
    /// The tick of the first recorded frame.
    pub(crate) from: u32,
    /// The tick of the last. `None` records to the run's end.
    pub(crate) to: Option<u32>,
    pub(crate) view: VideoView,
}

/// Where a video looks from, on every tick of its run. The weapon belongs to
/// the player's own view, so only that view can ask for it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum VideoView {
    Player { viewmodel: bool },
    Camera(CameraPath),
}

#[derive(Debug, Error)]
pub(in crate::observability::capture_run) enum VideoError {
    #[error("capture.video.output must name an .mp4 file, got `{}`", .output.display())]
    NotMp4 { output: PathBuf },
    // `refusal`, not `source`: the message already carries it.
    #[error("capture.video: {refusal}")]
    Resolution { refusal: ViewError },
    #[error(
        "capture.video.resolution {width}x{height} must be even both ways to encode an `output`"
    )]
    OddResolution { width: u32, height: u32 },
    #[error(transparent)]
    Camera(#[from] CameraError),
    #[error(
        "capture.video.viewmodel cannot be true beside `camera`; the weapon belongs to the player's own view"
    )]
    ViewmodelBesideCamera,
}

/// A tick of the video that its run does not have.
#[derive(Debug, Error)]
pub(crate) enum VideoTickError {
    #[error("capture.video.to = {to} is past the run's end; ticks is {ticks}")]
    ToPastEnd { to: u32, ticks: u32 },
    #[error(
        "capture.video.from = {from} must be less than capture.video.to = {to}, which is the run's `ticks` when left out"
    )]
    EmptySpan { from: u32, to: u32 },
    #[error("capture.video.camera[{index}].tick = {tick} is past the run's end; ticks is {ticks}")]
    CameraPastEnd { index: usize, tick: u32, ticks: u32 },
}

impl VideoRequest {
    /// The tick of the last recorded frame, in a run of `run_ticks`.
    pub(super) fn last_tick(&self, run_ticks: u32) -> u32 {
        self.to.unwrap_or(run_ticks)
    }

    /// Holds every tick the request names to a run of `run_ticks`.
    pub(crate) fn check_ticks(&self, run_ticks: u32) -> Result<(), VideoTickError> {
        let (from, to) = (self.from, self.last_tick(run_ticks));
        if to > run_ticks {
            return Err(VideoTickError::ToPastEnd {
                to,
                ticks: run_ticks,
            });
        }
        if from >= to {
            return Err(VideoTickError::EmptySpan { from, to });
        }
        let VideoView::Camera(path) = &self.view else {
            return Ok(());
        };
        match path
            .keys()
            .iter()
            .enumerate()
            .find(|(_, key)| key.tick > run_ticks)
        {
            Some((index, key)) => Err(VideoTickError::CameraPastEnd {
                index,
                tick: key.tick,
                ticks: run_ticks,
            }),
            None => Ok(()),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a `capture.video` object")]
pub(in crate::observability::capture_run) struct VideoJson {
    #[serde(deserialize_with = "output")]
    output: PathBuf,
    #[serde(deserialize_with = "resolution")]
    resolution: [u32; 2],
    #[serde(default, deserialize_with = "from")]
    from: u32,
    #[serde(default, deserialize_with = "to")]
    to: Option<u32>,
    #[serde(default, deserialize_with = "camera")]
    camera: Option<CameraJson>,
    #[serde(default, deserialize_with = "viewmodel")]
    viewmodel: bool,
}

fn output<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
    named("capture.video.output", deserializer)
}

fn resolution<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u32; 2], D::Error> {
    named("capture.video.resolution", deserializer)
}

fn from<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    named("capture.video.from", deserializer)
}

fn to<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    named("capture.video.to", deserializer).map(Some)
}

fn camera<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<CameraJson>, D::Error> {
    named("capture.video.camera", deserializer).map(Some)
}

fn viewmodel<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    named("capture.video.viewmodel", deserializer)
}

impl VideoJson {
    pub(in crate::observability::capture_run) fn checked(self) -> Result<VideoRequest, VideoError> {
        if !names_mp4(&self.output) {
            return Err(VideoError::NotMp4 {
                output: self.output,
            });
        }
        validate_resolution(self.resolution)
            .map_err(|refusal| VideoError::Resolution { refusal })?;
        let [width, height] = self.resolution;
        if width % 2 != 0 || height % 2 != 0 {
            return Err(VideoError::OddResolution { width, height });
        }
        let view = match self.camera {
            Some(_) if self.viewmodel => return Err(VideoError::ViewmodelBesideCamera),
            Some(camera) => VideoView::Camera(camera.checked()?),
            None => VideoView::Player {
                viewmodel: self.viewmodel,
            },
        };
        Ok(VideoRequest {
            output: self.output,
            resolution: self.resolution,
            from: self.from,
            to: self.to,
            view,
        })
    }
}

fn names_mp4(output: &Path) -> bool {
    output
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
}

#[cfg(test)]
#[path = "request_tests.rs"]
mod tests;
