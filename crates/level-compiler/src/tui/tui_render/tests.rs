use super::super::ACTIVITY_FRAMES;
use super::super::tui_bar::{CACHED_GLYPH, FRESH_GLYPH, MIN_BAR_CELLS, PENDING_GLYPH};
use super::super::tui_controls::CONTROL_LEGEND;
use super::super::tui_steps::step_line;
use super::super::tui_theme::{CACHED, FRESH, PENDING};
use super::super::{StepState, TuiState};
use super::*;
use crate::logger::{CapturedRecord, LogSink};
use crate::pipeline::{StageDescriptor, StageId};
use crate::reporter::{Reporter, StageProgress};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use std::time::Duration;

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

fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
    terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect()
}

fn buffer_row(terminal: &Terminal<TestBackend>, y: u16) -> String {
    let width = terminal.size().unwrap().width;
    (0..width)
        .map(|x| terminal.backend().buffer()[(x, y)].symbol())
        .collect()
}

fn progress_track(text: &str) -> Option<&str> {
    text.lines().find_map(|line| {
        let start = line.find('[')?;
        let end = line[start..].find(']')? + start;
        let track = &line[start + 1..end];
        track
            .chars()
            .all(|symbol| matches!(symbol, '\u{2593}' | '\u{2588}' | '\u{2591}'))
            .then_some(track)
    })
}

fn render_step(step: &StepState) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(30, 1)).unwrap();
    terminal
        .draw(|frame| frame.render_widget(Paragraph::new(step_line(step, true)), frame.area()))
        .unwrap();
    terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol().to_owned())
        .collect()
}

fn render_progress(total: Option<usize>, completed: usize, compact: bool) -> String {
    let (width, height) = if compact { (30, 10) } else { (80, 18) };
    let terminal = render_counts(
        0,
        completed,
        total,
        (width, height),
        compact,
        ColourMode::Named,
    );
    rows(&terminal).join("\n")
}

/// A single active SH Bake step with these counts, drawn in one layout at
/// `size`, then `colour` applied as `draw` applies it.
fn render_counts(
    cached: usize,
    fresh: usize,
    total: Option<usize>,
    (width, height): (u16, u16),
    compact: bool,
    colour: ColourMode,
) -> Terminal<TestBackend> {
    let progress = StageProgress::indeterminate();
    progress.advance_cached(cached);
    progress.advance_fresh(fresh);
    if let Some(total) = total {
        progress.publish_total(total);
    }

    let mut state = TuiState::new(&[descriptor(StageId::ShBake)]);
    state.steps[0].status = StepStatus::Active;
    state.steps[0].progress = Some(progress);
    state.steps[0].started = Some(Instant::now());
    let governor = Governor::new(1, false);
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| {
            if compact {
                draw_compact(
                    frame,
                    frame.area(),
                    &mut state,
                    0,
                    &governor,
                    8,
                    TuiPhase::Running,
                );
            } else {
                draw_full(
                    frame,
                    frame.area(),
                    &mut state,
                    &governor,
                    8,
                    TuiPhase::Running,
                );
            }
            colour.apply(frame.buffer_mut());
        })
        .unwrap();
    terminal
}

fn rows(terminal: &Terminal<TestBackend>) -> Vec<String> {
    (0..terminal.size().unwrap().height)
        .map(|y| buffer_row(terminal, y))
        .collect()
}

/// The bar's cells on its row: every cell holding a segment glyph, with
/// its colour.
fn bar_glyphs(terminal: &Terminal<TestBackend>) -> Vec<(String, Option<Color>)> {
    let buffer = terminal.backend().buffer();
    let area = buffer.area;
    for y in 0..area.height {
        let cells: Vec<_> = (0..area.width)
            .map(|x| &buffer[(x, y)])
            .filter(|cell| [CACHED_GLYPH, FRESH_GLYPH, PENDING_GLYPH].contains(&cell.symbol()))
            .map(|cell| (cell.symbol().to_owned(), Some(cell.fg)))
            .collect();
        if !cells.is_empty() {
            return cells;
        }
    }
    Vec::new()
}

fn glyph_count(cells: &[(String, Option<Color>)], glyph: &str) -> usize {
    cells.iter().filter(|(symbol, _)| symbol == glyph).count()
}

#[test]
fn activity_pulse_moves_only_when_progress_moves_and_keeps_fixed_width() {
    let progress = StageProgress::with_total(10);
    let mut step = StepState::new(descriptor(StageId::ShBake));
    step.status = StepStatus::Active;
    step.progress = Some(progress.clone());
    let now = Instant::now();
    step.observe_liveness(now, Duration::ZERO);
    assert_eq!(step.activity_index, 0);
    assert_eq!(ACTIVITY_FRAMES[step.activity_index].chars().count(), 3);
    let initial = render_step(&step);
    progress.advance_fresh(1);
    step.observe_liveness(now, Duration::ZERO);
    assert_eq!(step.activity_index, 1);
    assert_eq!(ACTIVITY_FRAMES[step.activity_index].chars().count(), 3);
    let advanced = render_step(&step);
    assert_ne!(&initial[2..5], &advanced[2..5]);
    assert_eq!(&initial[6..], &advanced[6..]);
    step.observe_liveness(now, Duration::ZERO);
    assert_eq!(step.activity_index, 1);
    assert_eq!(advanced, render_step(&step));
}

#[test]
fn determinate_progress_bars_render_empty_partial_and_full_in_both_layouts() {
    for compact in [false, true] {
        let empty = render_progress(Some(4), 0, compact);
        let empty_track = progress_track(&empty).expect("empty progress track");
        assert!(empty_track.chars().all(|symbol| symbol == '\u{2591}'));

        let partial = render_progress(Some(4), 2, compact);
        let partial_track = progress_track(&partial).expect("partial progress track");
        assert!(partial_track.contains('\u{2588}'));
        assert!(partial_track.contains('\u{2591}'));

        let full = render_progress(Some(4), 4, compact);
        let full_track = progress_track(&full).expect("full progress track");
        assert!(full_track.chars().all(|symbol| symbol == '\u{2588}'));
    }
}

#[test]
fn progress_bars_use_full_cell_glyphs_for_vertical_weight() {
    for compact in [false, true] {
        let rendered = render_progress(Some(4), 2, compact);
        let track = progress_track(&rendered).expect("determinate progress track");

        assert!(track.contains(FRESH_GLYPH));
        assert!(track.contains(PENDING_GLYPH));
        assert!(!track.contains('\u{2500}'));
        assert!(!track.contains('\u{2501}'));
    }
}

#[test]
fn indeterminate_progress_omits_track_in_both_layouts() {
    for compact in [false, true] {
        let rendered = render_progress(None, 2, compact);
        assert!(progress_track(&rendered).is_none());
        assert!(rendered.contains("working  --%"));
    }
}

#[test]
fn compact_layout_activates_below_either_minimum() {
    assert_eq!(layout_mode(Rect::new(0, 0, 67, 30)), LayoutMode::Compact);
    assert_eq!(layout_mode(Rect::new(0, 0, 100, 17)), LayoutMode::Compact);
    assert_eq!(layout_mode(Rect::new(0, 0, 68, 18)), LayoutMode::Full);
}

#[test]
fn completed_builds_render_honest_exit_prompts_in_both_layouts() {
    for (phase, expected, rejected) in [
        (
            TuiPhase::Done,
            "DONE - Press any key to exit",
            "FAILED - Press any key to exit",
        ),
        (
            TuiPhase::Failed,
            "FAILED - Press any key to exit",
            "DONE - Press any key to exit",
        ),
    ] {
        let governor = Governor::new(1, false);
        let mut full_state = TuiState::new(&[descriptor(StageId::Parsing)]);
        full_state.steps[0].status = StepStatus::Done;
        let mut full = Terminal::new(TestBackend::new(80, 18)).unwrap();
        full.draw(|frame| {
            draw_full(frame, frame.area(), &mut full_state, &governor, 8, phase);
        })
        .unwrap();
        let full_text = buffer_text(&full);
        assert!(full_text.contains(expected));
        assert!(!full_text.contains(rejected));
        assert!(buffer_row(&full, 17).contains(expected));

        let mut compact_state = TuiState::new(&[descriptor(StageId::Parsing)]);
        compact_state.steps[0].status = StepStatus::Done;
        let mut compact = Terminal::new(TestBackend::new(40, 10)).unwrap();
        compact
            .draw(|frame| {
                draw_compact(
                    frame,
                    frame.area(),
                    &mut compact_state,
                    0,
                    &governor,
                    8,
                    phase,
                );
            })
            .unwrap();
        let compact_text = buffer_text(&compact);
        assert!(compact_text.contains(expected));
        assert!(!compact_text.contains(rejected));
        let bottom_row = (0..40)
            .map(|x| compact.backend().buffer()[(x, 9)].symbol())
            .collect::<String>();
        assert!(bottom_row.contains(expected));
    }
}

#[test]
fn full_layout_pads_headings_and_uses_the_bottom_row_for_the_control_legend() {
    let governor = Governor::new(2, false);
    let mut state = TuiState::new(&[descriptor(StageId::Parsing)]);
    let mut terminal = Terminal::new(TestBackend::new(80, 18)).unwrap();
    terminal
        .draw(|frame| {
            draw_full(
                frame,
                frame.area(),
                &mut state,
                &governor,
                4,
                TuiPhase::Running,
            );
        })
        .unwrap();

    assert!(buffer_row(&terminal, 0).trim().is_empty());
    let heading_row = buffer_row(&terminal, 1);
    assert!(heading_row.contains("Compile steps"));
    assert!(heading_row.contains("Build log"));

    let status_row = buffer_row(&terminal, 16);
    let legend_row = buffer_row(&terminal, 17);
    assert_eq!(legend_row.find(CONTROL_LEGEND), Some(2));
    assert_eq!(
        status_row.find("Cores"),
        legend_row.find("[\u{2190}/\u{2192}] cores")
    );
    assert!(!legend_row.trim().is_empty());
}

#[test]
fn compact_layout_core_row_uses_boxes_without_a_numeric_indicator() {
    let governor = Governor::new(2, false);
    let mut state = TuiState::new(&[]);
    let mut terminal = Terminal::new(TestBackend::new(40, 10)).unwrap();
    terminal
        .draw(|frame| {
            draw_compact(
                frame,
                frame.area(),
                &mut state,
                0,
                &governor,
                4,
                TuiPhase::Running,
            );
        })
        .unwrap();

    let core_row = buffer_row(&terminal, 1);
    assert!(core_row.contains("Cores  \u{25a0} \u{25a0} \u{25a1} \u{25a1}"));
    assert!(!core_row.contains("2/4"));
}

#[test]
fn wrapped_log_tail_stays_visible_in_full_and_compact_layouts() {
    let mut state = TuiState::new(&[]);
    state
        .logs
        .extend((0..10).map(|index| record(format!("old-{index} {}", "x".repeat(90)))));
    state.logs.push(record("NEWEST-LOG-RECORD"));
    let governor = Governor::new(1, false);

    let mut full = Terminal::new(TestBackend::new(80, 18)).unwrap();
    full.draw(|frame| {
        draw_full(
            frame,
            frame.area(),
            &mut state,
            &governor,
            8,
            TuiPhase::Running,
        );
    })
    .unwrap();
    assert!(buffer_text(&full).contains("NEWEST-LOG-RECORD"));

    let mut compact = Terminal::new(TestBackend::new(30, 10)).unwrap();
    compact
        .draw(|frame| {
            draw_compact(
                frame,
                frame.area(),
                &mut state,
                0,
                &governor,
                8,
                TuiPhase::Running,
            );
        })
        .unwrap();
    assert!(buffer_text(&compact).contains("NEWEST-LOG-RECORD"));
}

#[test]
fn compact_layout_keeps_active_progress_fixed_above_scrolling_logs() {
    let mut state = TuiState::new(&[descriptor(StageId::LightmapBake)]);
    state.steps[0].status = StepStatus::Active;
    state.steps[0].progress = Some(StageProgress::with_total(100));
    state.steps[0].progress.as_ref().unwrap().advance_fresh(40);
    state
        .logs
        .extend((0..20).map(|index| record(format!("log-{index:02} {}", "x".repeat(40)))));
    state.logs.push(record("NEWEST-COMPACT-LOG"));
    let governor = Governor::new(2, false);
    let mut terminal = Terminal::new(TestBackend::new(40, 10)).unwrap();

    terminal
        .draw(|frame| {
            draw_compact(
                frame,
                frame.area(),
                &mut state,
                0,
                &governor,
                4,
                TuiPhase::Running,
            );
        })
        .unwrap();

    let rendered = buffer_text(&terminal);
    assert!(rendered.contains("RUNNING"));
    assert!(rendered.contains("Lightmap Bake"));
    assert!(rendered.contains("0/40/100  40%"), "{rendered}");
    assert!(rendered.contains("NEWEST-COMPACT-LOG"));

    state.log_scroll.scroll(super::super::LogScrollAction::Home);
    terminal
        .draw(|frame| {
            draw_compact(
                frame,
                frame.area(),
                &mut state,
                0,
                &governor,
                4,
                TuiPhase::Running,
            );
        })
        .unwrap();
    let scrolled = buffer_text(&terminal);
    assert!(scrolled.contains("Lightmap Bake"));
    assert!(scrolled.contains("0/40/100  40%"));
    assert!(!scrolled.contains("NEWEST-COMPACT-LOG"));
}

#[test]
fn compact_layout_tolerates_a_one_cell_viewport() {
    let mut state = TuiState::new(&[descriptor(StageId::LightmapBake)]);
    state.steps[0].status = StepStatus::Active;
    state.logs.push(record("clipped log"));
    let governor = Governor::new(1, false);
    let mut terminal = Terminal::new(TestBackend::new(1, 1)).unwrap();

    terminal
        .draw(|frame| {
            draw_compact(
                frame,
                frame.area(),
                &mut state,
                0,
                &governor,
                1,
                TuiPhase::Running,
            );
        })
        .unwrap();
}

#[test]
fn full_layout_gives_build_log_the_former_warning_panel_region() {
    let mut state = TuiState::new(&[]);
    state
        .logs
        .extend((0..13).map(|index| record(format!("log-{index:02}"))));
    let governor = Governor::new(1, false);
    let mut terminal = Terminal::new(TestBackend::new(80, 18)).unwrap();

    terminal
        .draw(|frame| {
            draw_full(
                frame,
                frame.area(),
                &mut state,
                &governor,
                8,
                TuiPhase::Running,
            )
        })
        .unwrap();
    let rendered = buffer_text(&terminal);

    assert!(!rendered.contains("Warnings ("));
    assert!(rendered.contains("log-00"));
    assert!(rendered.contains("log-12"));
}

#[test]
fn scrolled_log_holds_position_when_new_records_arrive_and_end_restores_tail() {
    let mut state = TuiState::new(&[]);
    state.append_logs(
        (0..20)
            .map(|index| record(format!("old-{index:02}")))
            .collect(),
    );
    let governor = Governor::new(1, false);
    let mut terminal = Terminal::new(TestBackend::new(80, 18)).unwrap();

    terminal
        .draw(|frame| {
            draw_full(
                frame,
                frame.area(),
                &mut state,
                &governor,
                8,
                TuiPhase::Running,
            )
        })
        .unwrap();
    assert!(buffer_text(&terminal).contains("old-19"));

    state
        .log_scroll
        .scroll(super::super::LogScrollAction::PageUp);
    terminal
        .draw(|frame| {
            draw_full(
                frame,
                frame.area(),
                &mut state,
                &governor,
                8,
                TuiPhase::Running,
            )
        })
        .unwrap();
    let before_append = state.log_scroll.lines_from_tail;

    state.append_logs(vec![record("NEWEST-AFTER-SCROLL")]);
    terminal
        .draw(|frame| {
            draw_full(
                frame,
                frame.area(),
                &mut state,
                &governor,
                8,
                TuiPhase::Running,
            )
        })
        .unwrap();
    assert!(state.log_scroll.lines_from_tail >= before_append);
    assert!(!buffer_text(&terminal).contains("NEWEST-AFTER-SCROLL"));

    state.log_scroll.scroll(super::super::LogScrollAction::End);
    terminal
        .draw(|frame| {
            draw_full(
                frame,
                frame.area(),
                &mut state,
                &governor,
                8,
                TuiPhase::Running,
            )
        })
        .unwrap();
    assert!(buffer_text(&terminal).contains("NEWEST-AFTER-SCROLL"));
}

#[test]
fn failure_finalization_marks_the_active_step_failed_and_stops_animation() {
    let reporter = TuiReporter::new(
        &[
            descriptor(StageId::Parsing),
            descriptor(StageId::LightmapBake),
        ],
        LogSink::default(),
    );
    reporter.begin_stage(StageId::LightmapBake);

    reporter.finalize_failure();

    let state = reporter.lock();
    assert!(state.active_index().is_none());
    let failed = state
        .steps
        .iter()
        .find(|step| step.id == StageId::LightmapBake)
        .unwrap();
    assert_eq!(failed.status, StepStatus::Failed);
    let rendered = step_line(failed, false);
    assert_eq!(rendered.spans[0].content, "  ");
    assert_eq!(rendered.spans[1].content, "!   ");
    assert_eq!(rendered.spans[2].content, "Lightmap Bake");
    drop(state);

    let governor = Governor::new(1, false);
    let mut terminal = Terminal::new(TestBackend::new(40, 10)).unwrap();
    terminal
        .draw(|frame| {
            draw_compact(
                frame,
                frame.area(),
                &mut reporter.lock(),
                0,
                &governor,
                4,
                TuiPhase::Failed,
            );
        })
        .unwrap();
    let completion = buffer_text(&terminal);
    assert!(completion.contains("!    Lightmap Bake"));
    assert!(!completion.contains(ACTIVITY_FRAMES[1]));
}

/// The bar's expected cell count in `width` cells: bracketed from five.
fn expected_track(width: usize) -> usize {
    match width {
        0..MIN_BAR_CELLS => 0,
        3 | 4 => width,
        _ => width - 2,
    }
}

// S1 (full layout): the step pane's footer draws the bar at every width
// from three cells up, filling exactly its track, and drops it below.
#[test]
fn the_full_layout_footer_draws_the_bar_from_three_cells_up() {
    let progress = StageProgress::with_total(13);
    progress.advance_cached(5);
    progress.advance_fresh(3);
    let mut state = TuiState::new(&[descriptor(StageId::ShBake)]);
    state.begin_step(StageId::ShBake);
    state.steps[0].progress = Some(progress);
    for pane_width in 1..=60u16 {
        let mut terminal = Terminal::new(TestBackend::new(pane_width, 20)).unwrap();
        terminal
            .draw(|frame| super::super::tui_steps::draw_steps(frame, frame.area(), &state))
            .unwrap();
        // The pane's right border and two-cell padding either side.
        let footer = usize::from(pane_width.saturating_sub(5));
        let cells = bar_glyphs(&terminal);
        assert_eq!(cells.len(), expected_track(footer), "pane {pane_width}");
        if footer >= MIN_BAR_CELLS {
            for glyph in [CACHED_GLYPH, FRESH_GLYPH, PENDING_GLYPH] {
                assert!(glyph_count(&cells, glyph) > 0, "pane {pane_width}");
            }
        }
    }
}

// S1 (compact layout): every terminal width below the full layout's
// minimum draws the bar from three content cells up, and none below.
#[test]
fn the_compact_layout_draws_the_bar_from_three_cells_up() {
    for width in 1..MIN_FULL_WIDTH {
        let terminal = render_counts(5, 3, Some(13), (width, 12), true, ColourMode::Named);
        let content = usize::from(width.saturating_sub(4));
        assert_eq!(
            bar_glyphs(&terminal).len(),
            expected_track(content),
            "width {width}\n{}",
            rows(&terminal).join("\n")
        );
    }
}

// S1 (both layouts at their real sizes): the full footer labels its counts
// over two rows; the compact line drops labels to fit.
#[test]
fn both_layouts_show_the_labelled_readout_where_it_fits() {
    let full = rows(&render_counts(
        12_430,
        670,
        Some(13_200),
        (80, 18),
        false,
        ColourMode::Named,
    ))
    .join("\n");
    assert!(full.contains("12.4k cached  670 fresh"), "{full}");
    assert!(full.contains("of 13.2k  99%"), "{full}");
    assert!(full.contains("Est. remaining  --"), "{full}");

    let wide_compact = rows(&render_counts(
        12_430,
        670,
        Some(13_200),
        (67, 12),
        true,
        ColourMode::Named,
    ))
    .join("\n");
    assert!(
        wide_compact.contains("12.4k cached  670 fresh  of 13.2k  99%  Est. remaining  --"),
        "{wide_compact}"
    );
    let narrow_compact = rows(&render_counts(
        12_430,
        670,
        Some(13_200),
        (34, 12),
        true,
        ColourMode::Named,
    ))
    .join("\n");
    assert!(
        narrow_compact.contains("12.4k/670/13.2k  99%  ETA --"),
        "{narrow_compact}"
    );
}

// S2: under NO_COLOR no cell keeps a colour, and the three segments stay
// distinct by glyph alone; with colour on, each segment takes its own.
#[test]
fn without_colour_the_segments_stay_distinct_by_glyph() {
    for (compact, size) in [(false, (80, 18)), (true, (40, 12))] {
        let off = render_counts(5, 3, Some(13), size, compact, ColourMode::Off);
        let buffer = off.backend().buffer();
        assert!(
            buffer
                .content()
                .iter()
                .all(|cell| cell.fg == Color::Reset && cell.bg == Color::Reset),
            "compact {compact}: a cell kept its colour"
        );
        let cells = bar_glyphs(&off);
        for glyph in [CACHED_GLYPH, FRESH_GLYPH, PENDING_GLYPH] {
            assert!(glyph_count(&cells, glyph) > 0, "compact {compact}: {glyph}");
        }
        let mut glyphs = vec![CACHED_GLYPH, FRESH_GLYPH, PENDING_GLYPH];
        glyphs.dedup();
        assert_eq!(glyphs.len(), 3, "three distinct glyph shapes");

        let named = bar_glyphs(&render_counts(
            5,
            3,
            Some(13),
            size,
            compact,
            ColourMode::Named,
        ));
        for (glyph, colour) in [
            (CACHED_GLYPH, CACHED),
            (FRESH_GLYPH, FRESH),
            (PENDING_GLYPH, PENDING),
        ] {
            assert!(
                named
                    .iter()
                    .filter(|(symbol, _)| symbol == glyph)
                    .all(|(_, fg)| *fg == Some(colour)),
                "compact {compact}: {glyph}"
            );
        }
    }
}

// S4: one fresh unit in a million shows one fresh cell in either layout;
// none fresh shows none.
#[test]
fn one_fresh_unit_in_a_million_shows_one_fresh_cell() {
    for (compact, size) in [(false, (80, 18)), (true, (40, 12))] {
        let one = bar_glyphs(&render_counts(
            999_998,
            1,
            Some(1_000_000),
            size,
            compact,
            ColourMode::Named,
        ));
        assert_eq!(glyph_count(&one, FRESH_GLYPH), 1, "compact {compact}");
        assert_eq!(glyph_count(&one, PENDING_GLYPH), 1, "compact {compact}");

        let none = bar_glyphs(&render_counts(
            999_999,
            0,
            Some(1_000_000),
            size,
            compact,
            ColourMode::Named,
        ));
        assert!(!none.is_empty(), "compact {compact}");
        assert_eq!(glyph_count(&none, FRESH_GLYPH), 0, "compact {compact}");
    }
}

// A stage that publishes a zero total reads as nothing to do with the
// skipped marker: never a 100% bar.
#[test]
fn a_zero_total_reads_as_nothing_to_do_never_a_full_bar() {
    for (compact, size) in [(false, (80, 18)), (true, (40, 12))] {
        let terminal = render_counts(0, 0, Some(0), size, compact, ColourMode::Named);
        let text = rows(&terminal).join("\n");
        assert!(text.contains("nothing to do"), "compact {compact}\n{text}");
        assert!(!text.contains("100%"), "compact {compact}\n{text}");
        assert!(bar_glyphs(&terminal).is_empty(), "compact {compact}");
        assert!(
            text.lines()
                .any(|row| row.contains("SH Bake") && row.contains('\u{2013}')),
            "the skipped marker, compact {compact}\n{text}"
        );
        assert!(
            !text.contains("Est. remaining"),
            "compact {compact}\n{text}"
        );
    }
}
