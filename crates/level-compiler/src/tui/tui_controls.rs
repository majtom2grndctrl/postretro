//! The bottom control panel: run status, core capacity and key legend.
//! See: `context/lib/build_pipeline.md`.

use ratatui::layout::{Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding, Paragraph};

use crate::governor::Governor;

use super::tui_render::TuiPhase;
use super::tui_theme::{MUTED, PRIMARY, SECONDARY, divider_style};

const CORE_LEGEND_COLUMN: usize = 17;
pub(super) const CONTROL_LEGEND: &str =
    "[space] pause    [\u{2190}/\u{2192}] cores    [PgUp/PgDn] log    [q] leave UI";

pub(super) fn core_capacity_spans(
    permits: usize,
    max_permits: usize,
    available_width: u16,
) -> Vec<Span<'static>> {
    let max_permits = max_permits.max(1);
    let permits = permits.clamp(1, max_permits);
    let label = "Cores";
    let marker_width = usize::from(available_width)
        .saturating_sub(label.chars().count())
        .saturating_sub(2);
    let marker_slots = (marker_width.saturating_add(1) / 2).min(max_permits);
    let mut spans = vec![Span::raw(label)];
    if marker_slots == 0 {
        return spans;
    }

    let filled = if marker_slots == max_permits {
        permits
    } else {
        ((permits as u128 * marker_slots as u128).div_ceil(max_permits as u128)) as usize
    };
    spans.push(Span::raw("  "));
    for index in 0..marker_slots {
        if index > 0 {
            spans.push(Span::raw(" "));
        }
        let style = if index < filled {
            Style::default()
                .fg(Color::Gray)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(MUTED).add_modifier(Modifier::DIM)
        };
        spans.push(Span::styled(
            if index < filled {
                "\u{25a0}"
            } else {
                "\u{25a1}"
            },
            style,
        ));
    }
    spans
}

pub(super) fn draw_controls(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    governor: &Governor,
    max_permits: usize,
    phase: TuiPhase,
) {
    let status = phase.status_label(governor);
    let block = Block::default()
        .borders(Borders::TOP)
        .border_style(divider_style())
        .padding(Padding::horizontal(2));
    let inner = block.inner(area).inner(Margin {
        horizontal: 0,
        vertical: 0,
    });
    frame.render_widget(block, area);
    let lines = if let Some(message) = phase.completion_message() {
        vec![
            Line::default(),
            Line::from(Span::styled(
                message,
                Style::default().fg(PRIMARY).add_modifier(Modifier::BOLD),
            )),
        ]
    } else {
        let status_text = format!("{status:<CORE_LEGEND_COLUMN$}");
        let mut status_line = vec![Span::styled(
            status_text.clone(),
            Style::default().fg(PRIMARY).add_modifier(Modifier::BOLD),
        )];
        status_line.extend(core_capacity_spans(
            governor.permits(),
            max_permits,
            inner
                .width
                .saturating_sub(status_text.chars().count() as u16),
        ));
        vec![
            Line::from(status_line),
            Line::from(Span::styled(CONTROL_LEGEND, Style::default().fg(SECONDARY))),
        ]
    };
    frame.render_widget(Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core_capacity_text(permits: usize, max_permits: usize, width: u16) -> String {
        core_capacity_spans(permits, max_permits, width)
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    #[test]
    fn control_legend_separates_each_item_with_four_spaces() {
        assert_eq!(
            CONTROL_LEGEND,
            "[space] pause    [\u{2190}/\u{2192}] cores    [PgUp/PgDn] log    [q] leave UI"
        );
    }

    #[test]
    fn core_capacity_indicator_renders_one_partial_and_full_capacity() {
        assert_eq!(
            core_capacity_text(1, 4, 40),
            "Cores  \u{25a0} \u{25a1} \u{25a1} \u{25a1}"
        );
        assert_eq!(
            core_capacity_text(2, 4, 40),
            "Cores  \u{25a0} \u{25a0} \u{25a1} \u{25a1}"
        );
        assert_eq!(
            core_capacity_text(4, 4, 40),
            "Cores  \u{25a0} \u{25a0} \u{25a0} \u{25a0}"
        );

        let spans = core_capacity_spans(2, 4, 40);
        assert_eq!(spans[2].style.fg, Some(Color::Gray));
        assert!(spans[2].style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(spans[6].style.fg, Some(MUTED));
        assert!(spans[6].style.add_modifier.contains(Modifier::DIM));
    }

    #[test]
    fn core_capacity_indicator_compresses_high_counts_and_omits_markers_when_narrow() {
        let compressed = core_capacity_text(64, 128, 18);
        assert_eq!(
            compressed,
            "Cores  \u{25a0} \u{25a0} \u{25a0} \u{25a1} \u{25a1} \u{25a1}"
        );
        assert_eq!(compressed.chars().count(), 18);
        assert_eq!(core_capacity_text(64, 128, 7), "Cores");
    }
}
