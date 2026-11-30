//! The active stage's progress bar.
//! See: `context/lib/build_pipeline.md`.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::StepState;
use super::tui_theme::{MUTED, PRIMARY};

pub(super) const PROGRESS_FILLED: &str = "\u{2588}";
pub(super) const PROGRESS_EMPTY: &str = "\u{2591}";

pub(super) fn progress_bar_line(step: &StepState, width: u16) -> Option<Line<'static>> {
    let progress = step.progress.as_ref()?;
    let total = progress.total()?;
    let track_width = usize::from(width.saturating_sub(2));
    if track_width < 2 {
        return None;
    }

    let done = progress.completed().min(total);
    let filled = if total == 0 {
        track_width
    } else {
        ((done as u128 * track_width as u128) / total as u128) as usize
    };
    let empty = track_width.saturating_sub(filled);
    Some(Line::from(vec![
        Span::styled("[", Style::default().fg(MUTED)),
        Span::styled(PROGRESS_FILLED.repeat(filled), Style::default().fg(PRIMARY)),
        Span::styled(PROGRESS_EMPTY.repeat(empty), Style::default().fg(MUTED)),
        Span::styled("]", Style::default().fg(MUTED)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::{StageDescriptor, StageId};
    use crate::reporter::StageProgress;

    fn descriptor(id: StageId) -> StageDescriptor {
        StageDescriptor {
            id,
            label: id.label(),
            predicted_present: true,
        }
    }

    #[test]
    fn progress_bar_degrades_when_no_track_width_is_available() {
        let progress = StageProgress::with_total(4);
        let mut step = StepState::new(descriptor(StageId::ShBake));
        step.progress = Some(progress);

        assert!(progress_bar_line(&step, 3).is_none());
        assert!(progress_bar_line(&step, 4).is_some());
    }
}
