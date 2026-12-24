// What a `capture` section may ask for that a capture run does not draw yet.
// See: context/lib/rendering_pipeline.md §7.8

use thiserror::Error;

use super::CaptureSection;
use super::section::{CaptureMode, CapturePose};

/// A request that parses and has nothing behind it. The message opens with
/// the runspec field to change.
#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum NotWired {
    #[error("capture.mode \"continuous\" is not wired yet; use \"isolated\"")]
    ContinuousMode,
    #[error("capture.frames[{index}].viewmodel is not wired yet; leave it false")]
    Viewmodel { index: usize },
    #[error(
        "capture.frames[{index}].camera is missing, and the player's own view is not wired yet; \
         give the capture a `camera`"
    )]
    PlayerView { index: usize },
}

/// Refuse, before the map loads, a section this run could not draw in full.
pub(crate) fn refuse_unwired(capture: &CaptureSection) -> Result<(), NotWired> {
    if let CaptureMode::Continuous { .. } = capture.mode {
        return Err(NotWired::ContinuousMode);
    }
    for (index, frame) in capture.frames.iter().enumerate() {
        match frame.pose {
            CapturePose::PlayerView { viewmodel: true } => {
                return Err(NotWired::Viewmodel { index });
            }
            CapturePose::PlayerView { viewmodel: false } => {
                return Err(NotWired::PlayerView { index });
            }
            CapturePose::Override(_) => {}
        }
    }
    Ok(())
}
