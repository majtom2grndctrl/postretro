// The `capture.video` key: its JSON, the checks on it, and the typed request.
// See: context/lib/rendering_pipeline.md §7.8

use std::path::PathBuf;

use serde::{Deserialize, Deserializer};
use thiserror::Error;

use crate::capture::{ViewError, validate_resolution};
use crate::observability::runspec::named;

/// A video of the whole run, seen through the player's eye.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct VideoRequest {
    /// Resolves against the working directory, as the runspec's `map` does.
    pub(crate) output: PathBuf,
    /// Both even: H.264 halves the colour planes.
    pub(crate) resolution: [u32; 2],
    pub(crate) viewmodel: bool,
}

#[derive(Debug, Error)]
pub(in crate::observability::capture_run) enum VideoError {
    // `refusal`, not `source`: the message already carries it.
    #[error("capture.video: {refusal}")]
    Resolution { refusal: ViewError },
    #[error(
        "capture.video.resolution {width}x{height} must be even both ways to encode an `output`"
    )]
    OddResolution { width: u32, height: u32 },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a `capture.video` object")]
pub(in crate::observability::capture_run) struct VideoJson {
    #[serde(deserialize_with = "output")]
    output: PathBuf,
    #[serde(deserialize_with = "resolution")]
    resolution: [u32; 2],
    #[serde(default, deserialize_with = "viewmodel")]
    viewmodel: bool,
}

fn output<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
    named("capture.video.output", deserializer)
}

fn resolution<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u32; 2], D::Error> {
    named("capture.video.resolution", deserializer)
}

fn viewmodel<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    named("capture.video.viewmodel", deserializer)
}

impl VideoJson {
    pub(in crate::observability::capture_run) fn checked(self) -> Result<VideoRequest, VideoError> {
        validate_resolution(self.resolution)
            .map_err(|refusal| VideoError::Resolution { refusal })?;
        let [width, height] = self.resolution;
        if width % 2 != 0 || height % 2 != 0 {
            return Err(VideoError::OddResolution { width, height });
        }
        Ok(VideoRequest {
            output: self.output,
            resolution: self.resolution,
            viewmodel: self.viewmodel,
        })
    }
}
