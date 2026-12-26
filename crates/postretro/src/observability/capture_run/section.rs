// The runspec's `capture` section: its JSON keys, the checks on them, and the
// typed request a capture run is driven from.
// See: context/lib/rendering_pipeline.md §7.8

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use thiserror::Error;

use super::video::{VideoError, VideoJson, VideoRequest};
use crate::capture::{
    CameraPose, CaptureReflectionQuality, ViewError, validate_camera, validate_resolution,
};

/// The captures a runspec asks for, checked as far as the section alone allows.
/// `parse_runspec` holds each frame's tick to the run's `ticks`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "SectionJson")]
pub(crate) struct CaptureSection {
    pub(crate) mode: CaptureMode,
    /// `None` draws at the player option's default.
    pub(crate) reflection_quality: Option<CaptureReflectionQuality>,
    pub(crate) request: CaptureRequest,
}

/// What a capture run writes: stills or a video, never both.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CaptureRequest {
    /// Never empty, in tick order. Frames of one tick keep their list order.
    /// In a continuous run every frame has one resolution, and the player-view
    /// frames of one tick agree on the viewmodel.
    Frames(Vec<CaptureFrame>),
    /// Only in a continuous run.
    Video(VideoRequest),
}

/// Whether captures share the renderer's history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaptureMode {
    /// Each capture equals a single-capture run at its pose and tick.
    Isolated,
    /// The renderer draws every tick, so its history builds up as in play.
    Continuous { residency: CaptureResidency },
}

/// How a continuous run brings a view's streamed resources in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CaptureResidency {
    /// Every new view settles before it draws.
    #[default]
    Settled,
    /// Streams as play does, so its captures carry no byte identity.
    Streamed,
}

/// One PNG: the state after `tick` ticks, drawn from `pose`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CaptureFrame {
    pub(crate) tick: u32,
    /// Resolves against the working directory, as the runspec's `map` does.
    pub(crate) output: PathBuf,
    pub(crate) resolution: [u32; 2],
    pub(crate) pose: CapturePose,
}

/// Where a capture looks from. The weapon belongs to the player's own view, so
/// only that view can ask for it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CapturePose {
    PlayerView { viewmodel: bool },
    Override(CameraPose),
}

#[derive(Debug, Error)]
enum SectionError {
    #[error(
        "capture.residency needs capture.mode \"continuous\"; an isolated run settles each capture's own view"
    )]
    ResidencyInIsolatedMode,
    #[error("capture needs `frames` or `video`")]
    NothingToCapture,
    #[error(
        "capture.video cannot stand beside capture.frames; take the stills in a run of their own"
    )]
    VideoBesideFrames,
    #[error(
        "capture.video cannot take capture.mode \"isolated\"; a video draws every tick, as \"continuous\" does"
    )]
    IsolatedVideo,
    #[error("capture.frames must not be empty")]
    NoFrames,
    #[error(
        "capture.frames must be in tick order; capture.frames[{index}].tick = {tick} is less than the previous tick {previous}"
    )]
    UnorderedTick {
        index: usize,
        tick: u32,
        previous: u32,
    },
    #[error("capture.frames[{index}].output must not be empty")]
    EmptyOutput { index: usize },
    #[error(
        "capture.frames[{index}].output repeats capture.frames[{earlier}].output `{}`",
        .output.display()
    )]
    RepeatedOutput {
        index: usize,
        earlier: usize,
        output: PathBuf,
    },
    // `refusal`, not `source`: the message already carries it, and an error
    // chain would print it twice.
    #[error("capture.frames[{index}]: {refusal}")]
    Resolution { index: usize, refusal: ViewError },
    #[error("capture.frames[{index}].camera: {refusal}")]
    Camera { index: usize, refusal: ViewError },
    #[error(
        "capture.frames[{index}].viewmodel cannot be true beside `camera`; the weapon belongs to the player's own view"
    )]
    ViewmodelBesideCamera { index: usize },
    #[error(
        "capture.frames[{index}].resolution {width}x{height} differs from capture.frames[0].resolution {shared_width}x{shared_height}; a continuous run draws at one resolution"
    )]
    ContinuousResolution {
        index: usize,
        width: u32,
        height: u32,
        shared_width: u32,
        shared_height: u32,
    },
    #[error(
        "capture.frames[{index}].viewmodel differs from capture.frames[{earlier}].viewmodel on tick {tick}; player-view captures of one tick share its frame in a continuous run"
    )]
    ContinuousViewmodel {
        index: usize,
        earlier: usize,
        tick: u32,
    },
    #[error(transparent)]
    Video(#[from] VideoError),
}

impl CaptureSection {
    /// What the run's renderer starts at, and what a continuous run draws every
    /// tick at.
    pub(super) fn resolution(&self) -> Option<[u32; 2]> {
        match &self.request {
            CaptureRequest::Frames(frames) => frames.first().map(|frame| frame.resolution),
            CaptureRequest::Video(video) => Some(video.resolution),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a `capture` section object")]
struct SectionJson {
    #[serde(default, deserialize_with = "mode")]
    mode: Option<ModeJson>,
    #[serde(default, deserialize_with = "residency")]
    residency: Option<CaptureResidency>,
    #[serde(default, deserialize_with = "reflection_quality")]
    reflection_quality: Option<CaptureReflectionQuality>,
    #[serde(default, deserialize_with = "present")]
    frames: Option<Vec<FrameJson>>,
    #[serde(default, deserialize_with = "present")]
    video: Option<VideoJson>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ModeJson {
    Isolated,
    Continuous,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a `capture.frames` entry")]
struct FrameJson {
    #[serde(deserialize_with = "tick")]
    tick: u32,
    #[serde(deserialize_with = "output")]
    output: PathBuf,
    #[serde(deserialize_with = "resolution")]
    resolution: [u32; 2],
    #[serde(default, deserialize_with = "camera")]
    camera: Option<CameraPose>,
    #[serde(default, deserialize_with = "viewmodel")]
    viewmodel: bool,
}

/// serde names the bad value but not the key it sits under, so put the key in
/// front.
pub(super) fn named<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    key: &str,
    deserializer: D,
) -> Result<T, D::Error> {
    T::deserialize(deserializer).map_err(|error| D::Error::custom(format_args!("{key}: {error}")))
}

/// Reads a key that is there, `null` included, as given.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

fn mode<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<ModeJson>, D::Error> {
    named("capture.mode", deserializer).map(Some)
}

fn residency<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<CaptureResidency>, D::Error> {
    named("capture.residency", deserializer)
}

fn reflection_quality<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<CaptureReflectionQuality>, D::Error> {
    named("capture.reflection_quality", deserializer)
}

fn tick<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    named("capture.frames[].tick", deserializer)
}

fn output<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
    named("capture.frames[].output", deserializer)
}

fn resolution<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u32; 2], D::Error> {
    named("capture.frames[].resolution", deserializer)
}

fn camera<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<CameraPose>, D::Error> {
    named("capture.frames[].camera", deserializer)
}

fn viewmodel<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    named("capture.frames[].viewmodel", deserializer)
}

impl TryFrom<SectionJson> for CaptureSection {
    type Error = SectionError;

    fn try_from(json: SectionJson) -> Result<Self, SectionError> {
        let default_mode = match (&json.frames, &json.video) {
            (None, None) => return Err(SectionError::NothingToCapture),
            (Some(_), Some(_)) => return Err(SectionError::VideoBesideFrames),
            (Some(_), None) => ModeJson::Isolated,
            (None, Some(_)) => ModeJson::Continuous,
        };
        let mode = match (json.mode.unwrap_or(default_mode), json.residency) {
            (ModeJson::Isolated, _) if json.video.is_some() => {
                return Err(SectionError::IsolatedVideo);
            }
            (ModeJson::Isolated, None) => CaptureMode::Isolated,
            (ModeJson::Isolated, Some(_)) => return Err(SectionError::ResidencyInIsolatedMode),
            (ModeJson::Continuous, residency) => CaptureMode::Continuous {
                residency: residency.unwrap_or_default(),
            },
        };
        let request = match json.video {
            Some(video) => CaptureRequest::Video(video.checked()?),
            None => CaptureRequest::Frames(checked_frames(json.frames.unwrap_or_default(), mode)?),
        };
        Ok(Self {
            mode,
            reflection_quality: json.reflection_quality,
            request,
        })
    }
}

fn checked_frames(
    frames: Vec<FrameJson>,
    mode: CaptureMode,
) -> Result<Vec<CaptureFrame>, SectionError> {
    check_ticks(&frames)?;
    check_outputs(&frames)?;
    let frames = frames
        .into_iter()
        .enumerate()
        .map(|(index, frame)| frame.checked(index))
        .collect::<Result<Vec<_>, _>>()?;
    if let CaptureMode::Continuous { .. } = mode {
        check_shared_frames(&frames)?;
    }
    Ok(frames)
}

impl FrameJson {
    fn checked(self, index: usize) -> Result<CaptureFrame, SectionError> {
        validate_resolution(self.resolution)
            .map_err(|refusal| SectionError::Resolution { index, refusal })?;
        let pose = match self.camera {
            Some(_) if self.viewmodel => {
                return Err(SectionError::ViewmodelBesideCamera { index });
            }
            Some(camera) => {
                validate_camera(&camera)
                    .map_err(|refusal| SectionError::Camera { index, refusal })?;
                CapturePose::Override(camera)
            }
            None => CapturePose::PlayerView {
                viewmodel: self.viewmodel,
            },
        };
        Ok(CaptureFrame {
            tick: self.tick,
            output: self.output,
            resolution: self.resolution,
            pose,
        })
    }
}

fn check_ticks(frames: &[FrameJson]) -> Result<(), SectionError> {
    if frames.is_empty() {
        return Err(SectionError::NoFrames);
    }
    for (index, pair) in frames.windows(2).enumerate() {
        if pair[1].tick < pair[0].tick {
            return Err(SectionError::UnorderedTick {
                index: index + 1,
                tick: pair[1].tick,
                previous: pair[0].tick,
            });
        }
    }
    Ok(())
}

/// Catches a repeat as written. `check_capture_outputs` finds one file under
/// two spellings, which takes the file system.
fn check_outputs(frames: &[FrameJson]) -> Result<(), SectionError> {
    let mut claimed: HashMap<&Path, usize> = HashMap::with_capacity(frames.len());
    for (index, frame) in frames.iter().enumerate() {
        if frame.output.to_string_lossy().trim().is_empty() {
            return Err(SectionError::EmptyOutput { index });
        }
        if let Some(earlier) = claimed.insert(&frame.output, index) {
            return Err(SectionError::RepeatedOutput {
                index,
                earlier,
                output: frame.output.clone(),
            });
        }
    }
    Ok(())
}

/// A continuous run draws one frame per tick from the player's view, and every
/// player-view capture of that tick reads it back.
fn check_shared_frames(frames: &[CaptureFrame]) -> Result<(), SectionError> {
    let mut last_player_view: Option<(usize, u32, bool)> = None;
    for (index, frame) in frames.iter().enumerate() {
        let shared = frames[0].resolution;
        if frame.resolution != shared {
            return Err(SectionError::ContinuousResolution {
                index,
                width: frame.resolution[0],
                height: frame.resolution[1],
                shared_width: shared[0],
                shared_height: shared[1],
            });
        }
        let CapturePose::PlayerView { viewmodel } = frame.pose else {
            continue;
        };
        if let Some((earlier, tick, earlier_viewmodel)) = last_player_view
            && tick == frame.tick
            && earlier_viewmodel != viewmodel
        {
            return Err(SectionError::ContinuousViewmodel {
                index,
                earlier,
                tick,
            });
        }
        last_player_view = Some((index, frame.tick, viewmodel));
    }
    Ok(())
}

#[cfg(test)]
#[path = "section_tests.rs"]
mod tests;
