//! The TUI's palette: theme-relative named colours only, never RGB, and
//! none at all under `NO_COLOR`.
//! See: `context/lib/build_pipeline.md` §Progress reporting, controls, and logging

use std::ffi::OsStr;

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier, Style};

pub(super) const PRIMARY: Color = Color::Cyan;
pub(super) const SECONDARY: Color = Color::Blue;
const DIVIDER: Color = Color::Gray;
pub(super) const MUTED: Color = Color::DarkGray;

/// Fresh work is the cost, so it takes the primary accent.
pub(super) const FRESH: Color = PRIMARY;
/// Cached work is free: the secondary accent, so a fully cached stage reads
/// quiet rather than alarming.
pub(super) const CACHED: Color = SECONDARY;
pub(super) const PENDING: Color = MUTED;

pub(super) fn divider_style() -> Style {
    Style::default().fg(DIVIDER).add_modifier(Modifier::DIM)
}

/// Whether the TUI draws colour. `NO_COLOR` set to any non-empty value
/// (no-color.org) turns it off; glyphs and text attributes stay, so
/// nothing the TUI shows depends on colour alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColourMode {
    Named,
    Off,
}

impl ColourMode {
    /// The mode `NO_COLOR` asks for, read once per session.
    pub(crate) fn from_env() -> Self {
        Self::from_no_color(std::env::var_os("NO_COLOR").as_deref())
    }

    fn from_no_color(value: Option<&OsStr>) -> Self {
        match value {
            Some(value) if !value.is_empty() => Self::Off,
            _ => Self::Named,
        }
    }

    /// Apply the mode to a drawn frame: [`Self::Off`] resets every cell's
    /// foreground and background to the terminal's own.
    pub(super) fn apply(self, buffer: &mut Buffer) {
        if self == Self::Off {
            for cell in &mut buffer.content {
                cell.set_fg(Color::Reset);
                cell.set_bg(Color::Reset);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_color_turns_colour_off_for_any_non_empty_value() {
        assert_eq!(ColourMode::from_no_color(None), ColourMode::Named);
        assert_eq!(
            ColourMode::from_no_color(Some(OsStr::new(""))),
            ColourMode::Named
        );
        for value in ["1", "0", "false", "yes"] {
            assert_eq!(
                ColourMode::from_no_color(Some(OsStr::new(value))),
                ColourMode::Off,
                "{value}"
            );
        }
    }
}
