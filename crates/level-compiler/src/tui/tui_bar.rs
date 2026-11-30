//! The active stage's progress bar: cached, then fresh, then pending.
//! See: `context/lib/build_pipeline.md` §Progress reporting, controls, and logging

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::StepState;
use super::tui_theme::{CACHED, FRESH, MUTED, PENDING};
use crate::reporter::ProgressCounts;

/// Segment glyphs. Each differs by shape as well as colour, so the bar
/// reads under `NO_COLOR` and in pasted logs. Starting values; the owner
/// tunes them.
pub(super) const CACHED_GLYPH: &str = "\u{2593}";
pub(super) const FRESH_GLYPH: &str = "\u{2588}";
pub(super) const PENDING_GLYPH: &str = "\u{2591}";

/// The fewest cells a bar takes; a narrower layout drops it.
pub(super) const MIN_BAR_CELLS: usize = 3;
/// A bar this wide or wider keeps its `[` `]` brackets.
const BRACKETED_WIDTH: usize = MIN_BAR_CELLS + 2;

/// How a bar's cells split among its three segments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BarCells {
    pub(super) cached: usize,
    pub(super) fresh: usize,
    pub(super) pending: usize,
}

/// Split `cells` among cached, fresh and pending units by largest
/// remainder; then a nonzero segment that got no cell takes one from the
/// segment holding the most. `None` without a non-empty published total or
/// below [`MIN_BAR_CELLS`].
pub(super) fn bar_cells(counts: ProgressCounts, cells: usize) -> Option<BarCells> {
    let total = counts.total.filter(|&total| total > 0)?;
    if cells < MIN_BAR_CELLS {
        return None;
    }
    let cached = counts.cached.min(total);
    let fresh = counts.fresh.min(total - cached);
    let units = [cached, fresh, total - cached - fresh];

    let total = total as u128;
    let shares = units.map(|units| units as u128 * cells as u128);
    let mut given = shares.map(|share| (share / total) as usize);
    let mut leftover = cells - given.iter().sum::<usize>();
    let mut by_remainder = [0, 1, 2];
    // Stable: equal remainders go in bar order.
    by_remainder.sort_by_key(|&segment| std::cmp::Reverse(shares[segment] % total));
    for segment in by_remainder {
        if leftover == 0 {
            break;
        }
        given[segment] += 1;
        leftover -= 1;
    }
    for segment in 0..3 {
        if units[segment] > 0 && given[segment] == 0 {
            let donor = (0..3)
                .max_by_key(|&donor| (given[donor], units[donor]))
                .expect("three segments");
            debug_assert!(given[donor] > 1, "{cells} cells hold three segments");
            given[donor] -= 1;
            given[segment] = 1;
        }
    }
    Some(BarCells {
        cached: given[0],
        fresh: given[1],
        pending: given[2],
    })
}

/// Whether `width` cells hold `step`'s bar.
pub(super) fn bar_fits(step: &StepState, width: usize) -> bool {
    step.progress
        .as_ref()
        .is_some_and(|progress| bar_cells(progress.counts(), width).is_some())
}

/// `step`'s bar in `width` cells, bracketed when there is room; `None`
/// below [`MIN_BAR_CELLS`], before a total is published, and for a zero
/// total, which reads as nothing to do rather than a full bar.
pub(super) fn progress_bar_line(step: &StepState, width: u16) -> Option<Line<'static>> {
    let width = usize::from(width);
    let bracketed = width >= BRACKETED_WIDTH;
    let track = if bracketed { width - 2 } else { width };
    let cells = bar_cells(step.progress.as_ref()?.counts(), track)?;
    let mut spans = Vec::with_capacity(5);
    if bracketed {
        spans.push(Span::styled("[", Style::default().fg(MUTED)));
    }
    for (glyph, count, colour) in [
        (CACHED_GLYPH, cells.cached, CACHED),
        (FRESH_GLYPH, cells.fresh, FRESH),
        (PENDING_GLYPH, cells.pending, PENDING),
    ] {
        if count > 0 {
            spans.push(Span::styled(
                glyph.repeat(count),
                Style::default().fg(colour),
            ));
        }
    }
    if bracketed {
        spans.push(Span::styled("]", Style::default().fg(MUTED)));
    }
    Some(Line::from(spans))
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

    fn counts(cached: usize, fresh: usize, total: usize) -> ProgressCounts {
        ProgressCounts {
            cached,
            fresh,
            total: Some(total),
        }
    }

    fn cells(cached: usize, fresh: usize, pending: usize) -> Option<BarCells> {
        Some(BarCells {
            cached,
            fresh,
            pending,
        })
    }

    fn step(cached: usize, fresh: usize, total: Option<usize>) -> StepState {
        let progress = StageProgress::indeterminate();
        progress.advance_cached(cached);
        progress.advance_fresh(fresh);
        if let Some(total) = total {
            progress.publish_total(total);
        }
        let mut step = StepState::new(descriptor(StageId::ShBake));
        step.progress = Some(progress);
        step
    }

    fn text(line: &Line<'_>) -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    #[test]
    fn segments_split_by_largest_remainder() {
        assert_eq!(bar_cells(counts(50, 25, 100), 8), cells(4, 2, 2));
        assert_eq!(bar_cells(counts(1, 1, 3), 10), cells(4, 3, 3));
        assert_eq!(bar_cells(counts(0, 0, 4), 6), cells(0, 0, 6));
        assert_eq!(bar_cells(counts(4, 0, 4), 6), cells(6, 0, 0));
        assert_eq!(bar_cells(counts(0, 4, 4), 6), cells(0, 6, 0));
    }

    // S4: one fresh unit in a million keeps one fresh cell, taken from the
    // largest segment; no fresh unit takes no cell.
    #[test]
    fn a_nonzero_segment_always_keeps_a_cell() {
        for width in MIN_BAR_CELLS..=200 {
            let one_fresh = bar_cells(counts(999_998, 1, 1_000_000), width).unwrap();
            assert_eq!(one_fresh.fresh, 1, "{width}");
            assert_eq!(one_fresh.pending, 1, "{width}");
            assert_eq!(one_fresh.cached, width - 2, "{width}");

            let none_fresh = bar_cells(counts(999_999, 0, 1_000_000), width).unwrap();
            assert_eq!(none_fresh.fresh, 0, "{width}");
            assert_eq!(none_fresh.pending, 1, "{width}");

            let only_fresh = bar_cells(counts(0, 1, 1_000_000), width).unwrap();
            assert_eq!((only_fresh.cached, only_fresh.fresh), (0, 1), "{width}");
        }
        assert_eq!(bar_cells(counts(1, 1, 3), 3), cells(1, 1, 1));
        assert_eq!(
            bar_cells(counts(1, 1, usize::MAX), 3),
            cells(1, 1, 1),
            "the largest counts split without overflow"
        );
    }

    // S1: every width from three cells up fills exactly that many cells;
    // a narrower one has no bar. A zero total or no total has none.
    #[test]
    fn the_bar_fills_its_width_from_three_cells_up() {
        let live = step(5, 3, Some(13));
        for width in 0..=120u16 {
            let line = progress_bar_line(&live, width);
            if usize::from(width) < MIN_BAR_CELLS {
                assert!(line.is_none(), "{width}");
                continue;
            }
            let line = line.unwrap_or_else(|| panic!("a bar at {width}"));
            let text = text(&line);
            assert_eq!(text.chars().count(), usize::from(width), "{width}: {text}");
            assert_eq!(text.starts_with('['), usize::from(width) >= BRACKETED_WIDTH);
            for glyph in [CACHED_GLYPH, FRESH_GLYPH, PENDING_GLYPH] {
                assert!(text.contains(glyph), "{width}: {text}");
            }
        }
        assert!(progress_bar_line(&step(0, 0, Some(0)), 40).is_none());
        assert!(progress_bar_line(&step(2, 0, None), 40).is_none());
    }

    // Segments run cached, then fresh, then pending.
    #[test]
    fn segments_run_cached_fresh_pending() {
        let line = progress_bar_line(&step(2, 1, Some(4)), 10).unwrap();
        assert_eq!(
            text(&line),
            format!(
                "[{}{}{}]",
                CACHED_GLYPH.repeat(4),
                FRESH_GLYPH.repeat(2),
                PENDING_GLYPH.repeat(2)
            )
        );
        assert_eq!(line.spans[1].style.fg, Some(CACHED));
        assert_eq!(line.spans[2].style.fg, Some(FRESH));
        assert_eq!(line.spans[3].style.fg, Some(PENDING));
    }
}
