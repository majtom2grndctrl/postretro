// The captures a run still owes: which are due at a tick, and which of those
// share the frame a continuous run draws from the player's own view.
// See: context/lib/rendering_pipeline.md §7.8

use std::path::Path;

use anyhow::{Context, Result};

use super::section::{CaptureFrame, CapturePose};
use crate::render::FirstPersonPass;

/// A run's captures, in tick order.
pub(super) struct CaptureList {
    frames: Vec<CaptureFrame>,
    /// The first of `frames` not handed out yet.
    next: usize,
}

/// A capture and its place in the runspec's list, which names it in errors.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct DueCapture {
    index: usize,
    pub(super) frame: CaptureFrame,
}

impl CaptureList {
    pub(super) fn new(frames: Vec<CaptureFrame>) -> Self {
        Self { frames, next: 0 }
    }

    /// The captures of the state after `completed_ticks`, in list order. Each
    /// is handed out once.
    pub(super) fn take_due(&mut self, completed_ticks: u32) -> Vec<DueCapture> {
        let due: Vec<_> = self
            .frames
            .iter()
            .enumerate()
            .skip(self.next)
            .take_while(|(_, frame)| frame.tick == completed_ticks)
            .map(|(index, frame)| DueCapture {
                index,
                frame: frame.clone(),
            })
            .collect();
        self.next += due.len();
        due
    }
}

impl DueCapture {
    /// What an error says of a capture that did not draw.
    pub(super) fn failure(&self) -> String {
        format!(
            "capture.frames[{}] at tick {} to `{}` failed",
            self.index,
            self.frame.tick,
            self.frame.output.display()
        )
    }

    pub(super) fn first_person(&self) -> FirstPersonPass {
        match self.frame.pose {
            CapturePose::PlayerView { viewmodel: true } => FirstPersonPass::Record,
            CapturePose::PlayerView { viewmodel: false } | CapturePose::Override(_) => {
                FirstPersonPass::Omit
            }
        }
    }
}

/// One tick's captures in a continuous run, in the order it draws them.
pub(super) struct HeldTick {
    /// Hold the tick's own frame, one between them all.
    player_views: Vec<DueCapture>,
    /// Drawn after it, one frame each, so none can show in it.
    pub(super) overrides: Vec<DueCapture>,
}

impl HeldTick {
    pub(super) fn new(due: Vec<DueCapture>) -> Self {
        let (player_views, overrides) = due
            .into_iter()
            .partition(|due| matches!(due.frame.pose, CapturePose::PlayerView { .. }));
        Self {
            player_views,
            overrides,
        }
    }

    /// Whether any capture holds the tick's own frame; none does on most ticks.
    pub(super) fn has_player_view(&self) -> bool {
        !self.player_views.is_empty()
    }

    /// Hands `write` each path the tick's own frame goes to, in list order. The
    /// first that fails ends it, under its own capture's name.
    pub(super) fn write_player_views(
        &self,
        mut write: impl FnMut(&Path) -> Result<()>,
    ) -> Result<()> {
        for due in &self.player_views {
            write(&due.frame.output).with_context(|| due.failure())?;
        }
        Ok(())
    }

    /// Whether the tick's own frame shows the weapon. The section's checks hold
    /// its captures to one answer.
    pub(super) fn first_person(&self) -> FirstPersonPass {
        self.player_views
            .first()
            .map_or(FirstPersonPass::Omit, DueCapture::first_person)
    }

    /// What an error says of a tick whose own frame did not draw.
    pub(super) fn failure(&self, completed_ticks: u32) -> String {
        self.player_views.first().map_or_else(
            || format!("the frame of tick {completed_ticks} failed"),
            DueCapture::failure,
        )
    }
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;
