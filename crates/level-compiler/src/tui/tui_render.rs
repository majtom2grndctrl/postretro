//! Ratatui layout and compositor for the compiler TUI; the logs, controls,
//! bar and theme are delegated to `tui_logs`, `tui_controls`, `tui_bar` and
//! `tui_theme`.
//! See: `context/lib/build_pipeline.md`.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Padding, Paragraph};

use std::time::Instant;

use crate::governor::Governor;

use super::tui_bar::progress_bar_line;
use super::tui_controls::{core_capacity_spans, draw_controls};
use super::tui_logs::{draw_logs, log_line, scrollable_log_paragraph};
use super::tui_progress::{ReadoutShape, readout_text};
use super::tui_steps::{draw_steps, step_marker_of};
use super::tui_theme::{ColourMode, MUTED, PRIMARY};
use super::{StepStatus, TuiReporter, TuiState};

const MIN_FULL_WIDTH: u16 = 68;
const MIN_FULL_HEIGHT: u16 = 18;

pub(super) fn draw(
    frame: &mut ratatui::Frame<'_>,
    reporter: &TuiReporter,
    governor: &Governor,
    max_permits: usize,
    phase: TuiPhase,
    colour: ColourMode,
) {
    let area = frame.area();
    let mut state = reporter.lock();
    let now = Instant::now();
    let paused = governor.paused_time(now);
    for step in &mut state.steps {
        if step.status == StepStatus::Active {
            step.observe_liveness(now, paused);
        }
    }

    if layout_mode(area) == LayoutMode::Compact {
        draw_compact(
            frame,
            area,
            &mut state,
            reporter.logs.warning_count(),
            governor,
            max_permits,
            phase,
        );
    } else {
        draw_full(frame, area, &mut state, governor, max_permits, phase);
    }
    colour.apply(frame.buffer_mut());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TuiPhase {
    Running,
    Done,
    Failed,
}

impl TuiPhase {
    pub(super) fn status_label(self, governor: &Governor) -> &'static str {
        match self {
            Self::Running if governor.is_paused() => "PAUSED",
            Self::Running => "RUNNING",
            Self::Done => "DONE",
            Self::Failed => "FAILED",
        }
    }

    pub(super) fn completion_message(self) -> Option<&'static str> {
        match self {
            Self::Running => None,
            Self::Done => Some("DONE - Press any key to exit"),
            Self::Failed => Some("FAILED - Press any key to exit"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LayoutMode {
    Full,
    Compact,
}

fn layout_mode(area: Rect) -> LayoutMode {
    if area.width < MIN_FULL_WIDTH || area.height < MIN_FULL_HEIGHT {
        LayoutMode::Compact
    } else {
        LayoutMode::Full
    }
}

fn draw_full(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    state: &mut TuiState,
    governor: &Governor,
    max_permits: usize,
    phase: TuiPhase,
) {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(8),
            Constraint::Length(3),
        ])
        .split(area);
    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(32), Constraint::Min(24)])
        .split(vertical[1]);

    draw_steps(frame, body[0], state);
    draw_logs(frame, body[1], state);
    draw_controls(frame, vertical[2], governor, max_permits, phase);
}

fn draw_compact(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    state: &mut TuiState,
    warning_count: usize,
    governor: &Governor,
    max_permits: usize,
    phase: TuiPhase,
) {
    let (content_area, completion_area) = if phase.completion_message().is_some() {
        let sections = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(1), Constraint::Length(1)])
            .split(area);
        (sections[0], Some(sections[1]))
    } else {
        (area, None)
    };
    let focused = state
        .active_index()
        .or_else(|| {
            state
                .steps
                .iter()
                .position(|step| step.status == StepStatus::Failed)
        })
        .and_then(|index| state.steps.get(index));
    let mut header_lines = Vec::new();
    header_lines.push(Line::from(vec![
        Span::styled(
            "prl-build  ",
            Style::default().fg(PRIMARY).add_modifier(Modifier::BOLD),
        ),
        Span::raw(phase.status_label(governor)),
        Span::raw(format!("  warnings {warning_count}")),
    ]));
    header_lines.push(Line::from(core_capacity_spans(
        governor.permits(),
        max_permits,
        content_area.width.saturating_sub(4),
    )));
    if let Some(step) = focused {
        // The sidebar's marker for the focused step: a failure, a stage
        // with nothing to do, or the live activity pulse.
        let (marker, marker_style) = step_marker_of(step, true);
        header_lines.push(Line::from(vec![
            Span::styled(format!("{marker}  "), marker_style),
            Span::styled(step.label, Style::default().add_modifier(Modifier::BOLD)),
        ]));
        if step.status == StepStatus::Active {
            let width = content_area.width.saturating_sub(4);
            let readout = readout_text(step, usize::from(width), ReadoutShape::Line);
            let style = if step.nothing_to_do() {
                Style::default().fg(MUTED)
            } else {
                Style::default()
            };
            header_lines.extend(
                readout
                    .lines
                    .into_iter()
                    .map(|line| Line::from(Span::styled(line, style))),
            );
            if let Some(bar) = progress_bar_line(step, width) {
                header_lines.push(bar);
            }
        }
    }
    let block = Block::default().padding(Padding::horizontal(2));
    let inner = block.inner(content_area);
    frame.render_widget(block, content_area);

    // Compact mode keeps operational state fixed while only the log viewport
    // scrolls. Reserve a separator row when both regions fit; tiny terminals
    // simply clip the fixed header rather than mixing it into log scrolling.
    let header_height = (header_lines.len() as u16).min(inner.height);
    let separator_height = u16::from(inner.height > header_height.saturating_add(1));
    let regions = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_height),
            Constraint::Length(separator_height),
            Constraint::Min(0),
        ])
        .split(inner);
    frame.render_widget(Paragraph::new(header_lines), regions[0]);
    if regions[2].height > 0 && regions[2].width > 0 {
        let log_lines = state.logs.iter().map(log_line).collect::<Vec<_>>();
        let paragraph = scrollable_log_paragraph(
            log_lines,
            regions[2],
            state.log_revision,
            &mut state.log_scroll,
        );
        frame.render_widget(paragraph, regions[2]);
    }
    if let (Some(message), Some(completion_area)) = (phase.completion_message(), completion_area) {
        frame.render_widget(
            Paragraph::new(Span::styled(
                message,
                Style::default().fg(PRIMARY).add_modifier(Modifier::BOLD),
            )),
            completion_area,
        );
    }
}

#[cfg(test)]
mod tests;
