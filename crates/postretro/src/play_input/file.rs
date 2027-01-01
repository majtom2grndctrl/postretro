// The `--play-input` file: a runspec's `commands` beside how long and how often
// they play.
// See: context/lib/development_guide.md §6.4

use std::path::Path;

use serde::Deserialize;

use crate::scripted_input::{
    CommandEntry, MAX_TICKS, validate_commands, warn_unreachable_commands,
};

/// An input timeline, as its file holds it. An unknown key is an error, as in a
/// runspec.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Timeline {
    /// Fixed ticks one pass plays, as a runspec's `ticks`.
    pub(super) ticks: u32,
    /// Passes. A trigger still held as one ends stays held into the next.
    #[serde(default = "once")]
    pub(super) repeat: u32,
    /// Leaves the window open, and the player's own input live, after the last
    /// pass. Absent → the engine exits.
    #[serde(default)]
    pub(super) hold: bool,
    pub(super) commands: Vec<CommandEntry>,
}

fn once() -> u32 {
    1
}

impl Timeline {
    /// The timeline in `file`, or why it cannot play, `file` named.
    pub(super) fn load(file: &Path) -> Result<Self, String> {
        std::fs::read_to_string(file)
            .map_err(|err| err.to_string())
            .and_then(|json| Self::parse(&json))
            .map_err(|reason| format!("input timeline {}: {reason}", file.display()))
    }

    pub(super) fn parse(json: &str) -> Result<Self, String> {
        let timeline: Self = serde_json::from_str(json).map_err(|err| err.to_string())?;
        let Self { ticks, repeat, .. } = timeline;
        if !(1..=MAX_TICKS).contains(&ticks) {
            return Err(format!(
                "ticks must be between 1 and {MAX_TICKS}, got {ticks}"
            ));
        }
        if repeat == 0 {
            return Err("repeat must be at least 1, got 0".to_string());
        }
        validate_commands(&timeline.commands).map_err(|err| err.to_string())?;
        warn_unreachable_commands("Play", &timeline.commands, ticks);
        Ok(timeline)
    }

    /// Ticks in every pass together.
    pub(super) fn total_ticks(&self) -> u64 {
        u64::from(self.ticks) * u64::from(self.repeat)
    }
}
