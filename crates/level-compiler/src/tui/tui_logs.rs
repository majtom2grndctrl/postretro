//! The build log region: captured records, wrapped and tail-following.
//! See: `context/lib/build_pipeline.md`.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Padding, Paragraph, Wrap};

use crate::logger::CapturedRecord;

use super::tui_theme::{MUTED, PRIMARY};
use super::{LogScroll, TuiState};

pub(super) fn draw_logs(frame: &mut ratatui::Frame<'_>, area: Rect, state: &mut TuiState) {
    let log_block = Block::default()
        .title(Span::styled(
            " Build log ",
            Style::default().fg(PRIMARY).add_modifier(Modifier::BOLD),
        ))
        .padding(Padding::horizontal(2));
    let log_inner = log_block.inner(area);
    let lines = state.logs.iter().map(log_line).collect::<Vec<_>>();
    frame.render_widget(log_block, area);
    let paragraph =
        scrollable_log_paragraph(lines, log_inner, state.log_revision, &mut state.log_scroll);
    frame.render_widget(paragraph, log_inner);
}

pub(super) fn log_line(record: &CapturedRecord) -> Line<'static> {
    let prefix_style = if record.level <= log::Level::Warn {
        Style::default().fg(MUTED).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(MUTED)
    };
    Line::from(vec![
        Span::styled(
            format!("[{} {}] ", record.level, record.target),
            prefix_style,
        ),
        Span::styled(record.message.clone(), Style::default().fg(MUTED)),
    ])
}

pub(super) fn scrollable_log_paragraph(
    lines: Vec<Line<'static>>,
    area: Rect,
    revision: usize,
    scroll_state: &mut LogScroll,
) -> Paragraph<'static> {
    let paragraph = Paragraph::new(lines).wrap(Wrap { trim: true });
    let line_count = paragraph.line_count(area.width);
    let scroll = scroll_state.paragraph_offset(line_count, area.height as usize, revision);
    paragraph.scroll((scroll, 0))
}

#[cfg(test)]
mod tests {
    use super::super::StepState;
    use super::super::tui_steps::step_line;
    use super::*;
    use crate::pipeline::{StageDescriptor, StageId};

    fn descriptor(id: StageId) -> StageDescriptor {
        StageDescriptor {
            id,
            label: id.label(),
            predicted_present: true,
        }
    }

    fn record(message: impl Into<String>) -> CapturedRecord {
        CapturedRecord {
            level: log::Level::Info,
            target: "test".to_owned(),
            message: message.into(),
        }
    }

    fn warning(message: impl Into<String>) -> CapturedRecord {
        CapturedRecord {
            level: log::Level::Warn,
            target: "test".to_owned(),
            message: message.into(),
        }
    }

    #[test]
    fn log_records_match_pending_stage_color_and_emphasize_only_warning_prefixes() {
        let pending = step_line(&StepState::new(descriptor(StageId::Parsing)), false);
        let pending_foreground = pending.spans[1].style.fg;
        let info = log_line(&record("ordinary message"));
        let warn = log_line(&warning("warning message"));

        assert_eq!(pending_foreground, Some(MUTED));
        assert_eq!(info.spans[0].style.fg, pending_foreground);
        assert!(!info.spans[0].style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(info.spans[1].style.fg, pending_foreground);
        assert!(!info.spans[1].style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(warn.spans[0].style.fg, pending_foreground);
        assert!(warn.spans[0].style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(warn.spans[1].content, "warning message");
        assert_eq!(warn.spans[1].style.fg, pending_foreground);
        assert!(!warn.spans[1].style.add_modifier.contains(Modifier::BOLD));
    }
}
