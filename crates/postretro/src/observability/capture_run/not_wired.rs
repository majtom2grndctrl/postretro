// What a `capture` section may ask for that a capture run does not draw yet.
// See: context/lib/rendering_pipeline.md §7.8

use thiserror::Error;

use super::CaptureSection;
use super::section::CaptureMode;

/// A request that parses and has nothing behind it. The message opens with
/// the runspec field to change.
#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum NotWired {
    #[error("capture.mode \"continuous\" is not wired yet; use \"isolated\"")]
    ContinuousMode,
}

/// Refuse, before the map loads, a section this run could not draw in full.
pub(crate) fn refuse_unwired(capture: &CaptureSection) -> Result<(), NotWired> {
    if let CaptureMode::Continuous { .. } = capture.mode {
        return Err(NotWired::ContinuousMode);
    }
    Ok(())
}
