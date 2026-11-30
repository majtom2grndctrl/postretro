//! The TUI's palette: theme-relative named colours.
//! See: `context/lib/build_pipeline.md`.

use ratatui::style::{Color, Modifier, Style};

pub(super) const PRIMARY: Color = Color::Cyan;
pub(super) const SECONDARY: Color = Color::Blue;
const DIVIDER: Color = Color::Gray;
pub(super) const MUTED: Color = Color::DarkGray;

pub(super) fn divider_style() -> Style {
    Style::default().fg(DIVIDER).add_modifier(Modifier::DIM)
}
