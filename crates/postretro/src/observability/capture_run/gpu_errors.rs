// Errors wgpu raises beside a call instead of from it: a capture run holds them
// and fails the step that raised one, where wgpu would panic without a name.
// See: context/lib/rendering_pipeline.md §7.8

use anyhow::{Result, anyhow};

use super::CaptureRun;
use crate::render::Renderer;

/// The run holds one renderer for its whole life, so one token names it.
const RUN: u64 = 0;

/// Holds `renderer`'s uncaptured errors from here on.
pub(super) fn hold_gpu_errors(renderer: &Renderer) {
    renderer.arm_load_error_capture(RUN);
}

/// `done`, unless `renderer` raised an error since the last step asked.
pub(super) fn or_raised<T>(done: Result<T>, renderer: &Renderer) -> Result<T> {
    or_gpu_error(done, renderer.take_load_error(RUN))
}

/// A raised error fails a step that returned well, and explains one that did not.
fn or_gpu_error<T>(done: Result<T>, raised: Option<String>) -> Result<T> {
    let Some(raised) = raised else {
        return done;
    };
    let raised = format!("wgpu error: {raised}");
    match done {
        Ok(_) => Err(anyhow!(raised)),
        Err(error) => Err(error.context(raised)),
    }
}

impl CaptureRun {
    /// [`or_raised`] over the run's own renderer.
    pub(super) fn or_raised<T>(&self, done: Result<T>) -> Result<T> {
        or_raised(done, &self.renderer)
    }
}

#[cfg(test)]
#[path = "gpu_errors_tests.rs"]
mod tests;
