//! Compile-steps sidebar rendering.
//! See: `context/lib/build_pipeline.md`.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding, Paragraph};

use crate::pipeline::{self, StageId};

use super::tui_bar::progress_bar_line;
use super::tui_progress::{ReadoutShape, eta_text, readout_text};
use super::tui_theme::{CACHED, MUTED, PRIMARY, SECONDARY, divider_style};
use super::{ACTIVITY_FRAMES, StepState, StepStatus, TuiState};

struct StepSection {
    label: &'static str,
    stages: &'static [StageId],
}

const PARSE_STAGES: &[StageId] = &[StageId::Parsing];
// DataScript sits with the world stages: it runs after partitioning, which
// classifies the buried lights its light table omits.
const WORLD_GEOMETRY_STAGES: &[StageId] = &[
    StageId::Partitioning,
    StageId::DataScript,
    StageId::Visibility,
    StageId::Geometry,
    StageId::BvhBuild,
    StageId::CellVisibility,
    StageId::NavMesh,
];
// Texture validation and the world material bake lead the SH section: SH
// bounce reads each world texture's diffuse mean, so they run just before it.
const SH_LIGHTING_STAGES: &[StageId] = &[
    StageId::TextureValidation,
    StageId::Materials,
    StageId::ShBake,
    StageId::DeltaShBake,
    StageId::DirectShBake,
    StageId::AnimatedDirectShBake,
    StageId::EntityShadowLights,
    StageId::DirectShDeltaBake,
    StageId::MoverPoseLight,
    StageId::BillboardDirectScatterBake,
];
const ATLAS_WORLD_STAGES: &[StageId] = &[
    StageId::ChunkLightList,
    StageId::MoverProbeShadows,
    StageId::AtlasPreparation,
    StageId::CellResidencySet,
];
const LIGHTMAP_LIGHTING_STAGES: &[StageId] = &[
    StageId::LightmapBake,
    StageId::ShadowmaskAtlas,
    StageId::AnimatedLightChunks,
    StageId::AnimatedWeightMaps,
    StageId::MoverAnimatedShadows,
];
const PACK_STAGES: &[StageId] = &[
    StageId::SdfAtlasBake,
    StageId::TextureMips,
    StageId::ReflectionProbes,
    StageId::ClusterDirectory,
    StageId::Packing,
];

const STEP_SECTIONS: &[StepSection] = &[
    StepSection {
        label: "Parse",
        stages: PARSE_STAGES,
    },
    StepSection {
        label: "World",
        stages: WORLD_GEOMETRY_STAGES,
    },
    StepSection {
        label: "Lighting",
        stages: SH_LIGHTING_STAGES,
    },
    StepSection {
        label: "World",
        stages: ATLAS_WORLD_STAGES,
    },
    StepSection {
        label: "Lighting",
        stages: LIGHTMAP_LIGHTING_STAGES,
    },
    StepSection {
        label: "Pack",
        stages: PACK_STAGES,
    },
];

enum StepRow<'a> {
    Spacer,
    Header {
        label: &'static str,
        status: StepStatus,
        done: usize,
        total: usize,
    },
    Step(&'a StepState),
}

impl StepRow<'_> {
    fn line(&self, foreground: Option<StageId>) -> Line<'static> {
        match self {
            Self::Spacer => Line::default(),
            Self::Header {
                label,
                status,
                done,
                total,
            } => {
                let (marker, style) = step_marker(*status, 0);
                Line::from(vec![
                    Span::raw(" "),
                    Span::styled(format!("{marker} "), style),
                    Span::styled(*label, style.add_modifier(Modifier::BOLD)),
                    Span::styled(format!(" {done}/{total}"), Style::default().fg(MUTED)),
                    Span::raw(" "),
                ])
            }
            Self::Step(step) => step_line(step, Some(step.id) == foreground),
        }
    }

    fn is_active_step(&self, active: Option<StageId>) -> bool {
        matches!(self, Self::Step(step) if Some(step.id) == active)
    }
}

pub(super) fn draw_steps(frame: &mut ratatui::Frame<'_>, area: Rect, state: &TuiState) {
    let block = Block::default()
        .title(Span::styled(
            " Compile steps ",
            Style::default().fg(PRIMARY).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::RIGHT)
        .border_style(divider_style())
        .padding(Padding::horizontal(2));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let footer_height = FOOTER_ROWS.min(inner.height);
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(footer_height)])
        .split(inner);
    let rows = step_rows(state);
    let active = state
        .active_index()
        .and_then(|index| state.steps.get(index));
    let active_row = active.and_then(|step| {
        rows.iter()
            .position(|row| row.is_active_step(Some(step.id)))
    });
    let frontier_row = rows
        .iter()
        .enumerate()
        .filter_map(|(row_index, row)| match row {
            StepRow::Step(step) if step.status != StepStatus::Pending => {
                Some((stage_index(step.id), row_index))
            }
            _ => None,
        })
        .max_by_key(|(stage_index, _)| *stage_index)
        .map(|(_, row_index)| row_index);
    let visible = sections[0].height as usize;
    let offset = active_scroll_offset(rows.len(), visible, active_row.or(frontier_row));
    let lines = rows
        .iter()
        .skip(offset)
        .take(visible)
        .map(|row| row.line(active.map(|step| step.id)))
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(lines), sections[0]);

    if let Some(active) = active {
        frame.render_widget(
            Paragraph::new(footer_lines(active, sections[1].width)),
            sections[1],
        );
    }
}

/// The footer's rows: the counts readout in its two rows, the bar, then
/// the estimate. Rows keep their places as the readout thins, so the bar
/// never jumps.
const FOOTER_ROWS: u16 = 4;
/// Rows of the step readout the footer's counts occupy; the readout pads to
/// this so its height never changes. Distinct from `FOOTER_ROWS`, which also
/// counts the bar and estimate rows.
const READOUT_ROWS: usize = 2;

/// The active step's footer at `width` cells.
pub(super) fn footer_lines(step: &StepState, width: u16) -> Vec<Line<'static>> {
    let readout = readout_text(step, usize::from(width), ReadoutShape::Footer);
    let readout_style = if step.nothing_to_do() {
        Style::default().fg(MUTED)
    } else {
        Style::default().fg(PRIMARY)
    };
    let mut lines: Vec<Line<'static>> = readout
        .lines
        .into_iter()
        .map(|line| Line::from(Span::styled(line, readout_style)))
        .collect();
    lines.resize(READOUT_ROWS.max(lines.len()), Line::default());
    lines.push(progress_bar_line(step, width).unwrap_or_default());
    if let Some(eta) = eta_text(step, usize::from(width)) {
        lines.push(Line::from(Span::styled(
            eta,
            Style::default().fg(SECONDARY),
        )));
    }
    lines
}

fn step_rows(state: &TuiState) -> Vec<StepRow<'_>> {
    let open = open_section(state);
    let mut rows = Vec::new();
    for (section_index, section) in STEP_SECTIONS.iter().enumerate() {
        let members = section_members(state, section);
        if members.is_empty() {
            continue;
        }
        if !rows.is_empty() {
            rows.push(StepRow::Spacer);
        }
        rows.push(StepRow::Header {
            label: section.label,
            status: aggregate_status(&members),
            done: members
                .iter()
                .filter(|step| matches!(step.status, StepStatus::Done | StepStatus::Skipped))
                .count(),
            total: members.len(),
        });
        if Some(section_index) == open {
            rows.push(StepRow::Spacer);
            rows.extend(members.into_iter().map(StepRow::Step));
        }
    }
    rows
}

fn section_members<'a>(state: &'a TuiState, section: &StepSection) -> Vec<&'a StepState> {
    section
        .stages
        .iter()
        .filter_map(|id| state.steps.iter().find(|step| step.id == *id))
        .collect()
}

fn open_section(state: &TuiState) -> Option<usize> {
    if let Some(active) = state
        .active_index()
        .and_then(|index| state.steps.get(index))
    {
        return section_index(active.id);
    }
    state
        .steps
        .iter()
        .filter(|step| step.status != StepStatus::Pending)
        .max_by_key(|step| stage_index(step.id))
        .and_then(|step| section_index(step.id))
        .or_else(|| state.steps.first().and_then(|step| section_index(step.id)))
}

fn section_index(id: StageId) -> Option<usize> {
    STEP_SECTIONS
        .iter()
        .position(|section| section.stages.contains(&id))
}

fn stage_index(id: StageId) -> usize {
    pipeline::ORDERED_STAGES
        .iter()
        .position(|candidate| *candidate == id)
        .expect("all displayed stages belong to the ordered pipeline")
}

fn aggregate_status(steps: &[&StepState]) -> StepStatus {
    if steps.iter().any(|step| step.status == StepStatus::Failed) {
        StepStatus::Failed
    } else if steps.iter().any(|step| step.status == StepStatus::Active) {
        StepStatus::Active
    } else if steps
        .iter()
        .all(|step| matches!(step.status, StepStatus::Done | StepStatus::Skipped))
    {
        StepStatus::Done
    } else {
        StepStatus::Pending
    }
}

pub(super) fn active_scroll_offset(total: usize, visible: usize, active: Option<usize>) -> usize {
    if visible == 0 || total <= visible {
        return 0;
    }
    let Some(active) = active else {
        return total.saturating_sub(visible);
    };
    active
        .saturating_sub(visible / 2)
        .min(total.saturating_sub(visible))
}

/// A done step whose every unit was cached: marked by glyph, the bar's
/// cached glyph, as well as colour.
pub(super) const CACHED_MARKER: &str = "\u{2593}  ";

pub(super) fn step_line(step: &StepState, foreground: bool) -> Line<'static> {
    let (marker, style) = step_marker_of(step, foreground);
    Line::from(vec![
        Span::raw("  "),
        Span::styled(format!("{marker} "), style),
        Span::styled(step.label, style),
    ])
}

/// `step`'s marker and style. An active stage that published a zero total
/// looks skipped: it has nothing to do. An active stage out of focus looks
/// pending. A done stage served wholly from cache gets the cached marker.
pub(super) fn step_marker_of(step: &StepState, foreground: bool) -> (&'static str, Style) {
    match step.status {
        StepStatus::Active if step.nothing_to_do() => step_marker(StepStatus::Skipped, 0),
        StepStatus::Active if !foreground => step_marker(StepStatus::Pending, 0),
        StepStatus::Done if step.fully_cached() => (CACHED_MARKER, Style::default().fg(CACHED)),
        status => step_marker(status, step.activity_index),
    }
}

fn step_marker(status: StepStatus, activity_index: usize) -> (&'static str, Style) {
    match status {
        StepStatus::Pending => ("\u{00b7}  ", Style::default().fg(MUTED)),
        StepStatus::Active => (
            ACTIVITY_FRAMES[activity_index],
            Style::default().fg(PRIMARY).add_modifier(Modifier::BOLD),
        ),
        StepStatus::Done => ("\u{2713}  ", Style::default()),
        StepStatus::Skipped => ("\u{2013}  ", Style::default().fg(MUTED)),
        StepStatus::Failed => (
            "!  ",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logger::LogSink;
    use crate::pipeline::StageDescriptor;
    use crate::reporter::{Reporter, StageProgress};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn descriptor(id: StageId) -> StageDescriptor {
        StageDescriptor {
            id,
            label: id.label(),
            predicted_present: true,
        }
    }

    fn state() -> TuiState {
        TuiState::new(
            &pipeline::ORDERED_STAGES
                .iter()
                .copied()
                .map(descriptor)
                .collect::<Vec<_>>(),
        )
    }

    fn rendered(state: &mut TuiState, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| draw_steps(frame, frame.area(), state))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    fn rendered_step_color(state: &TuiState, id: StageId) -> Option<Color> {
        let foreground = state
            .active_index()
            .and_then(|index| state.steps.get(index))
            .map(|step| step.id);
        step_rows(state)
            .into_iter()
            .find(|row| matches!(row, StepRow::Step(step) if step.id == id))
            .expect("stage must be visible in the open section")
            .line(foreground)
            .spans[2]
            .style
            .fg
    }

    #[test]
    fn section_table_is_a_contiguous_total_partition() {
        let flattened = STEP_SECTIONS
            .iter()
            .flat_map(|section| section.stages.iter().copied())
            .collect::<Vec<_>>();
        assert_eq!(flattened, pipeline::ORDERED_STAGES);
        for stage in pipeline::ORDERED_STAGES {
            assert_eq!(
                STEP_SECTIONS
                    .iter()
                    .filter(|section| section.stages.contains(&stage))
                    .count(),
                1,
                "{stage:?} must appear exactly once"
            );
        }
        assert_eq!(
            section_index(StageId::EntityShadowLights),
            section_index(StageId::DirectShDeltaBake)
        );
        assert_eq!(
            STEP_SECTIONS[section_index(StageId::AtlasPreparation).unwrap()].label,
            "World"
        );
    }

    #[test]
    fn p1_overlapping_actives_open_lighting_and_show_both() {
        let mut state = state();
        state.begin_step(StageId::EntityShadowLights);
        state.begin_step(StageId::DirectShDeltaBake);
        let text = rendered(&mut state, 40, 30);
        assert!(text.contains("Lighting 0/10"));
        assert!(text.contains("EntityShadowLights"));
        assert!(text.contains("Direct SH Delta Bake"));
        assert!(!text.contains("Parse 0/1\nParsing"));

        // Only the newest foreground stage is highlighted; its open outer
        // stage stays muted.
        assert_eq!(
            rendered_step_color(&state, StageId::EntityShadowLights),
            Some(MUTED)
        );
        assert_eq!(
            rendered_step_color(&state, StageId::DirectShDeltaBake),
            Some(PRIMARY)
        );

        state.step_mut(StageId::DirectShDeltaBake).unwrap().status = StepStatus::Done;
        let foreground = state.active_index().expect("outer stage regains focus");
        assert_eq!(state.steps[foreground].id, StageId::EntityShadowLights);
    }

    #[test]
    fn collapsed_and_expanded_headers_always_show_summaries() {
        let mut state = state();
        state.begin_step(StageId::LightmapBake);
        let text = rendered(&mut state, 40, 30);
        assert!(text.contains("Parse 0/1"));
        assert!(text.contains("World 0/7"));
        assert!(text.contains("Lighting 0/10"));
        assert!(text.contains("World 0/4"));
        assert!(text.contains("Lighting 0/5"));
        assert!(text.contains("Pack 0/5"));
        assert!(text.contains("Lightmap Bake"));
    }

    #[test]
    fn accordion_rows_space_sections_and_indent_expanded_steps() {
        let mut state = state();
        state.begin_step(StageId::LightmapBake);
        let rows = step_rows(&state);

        assert!(matches!(rows[0], StepRow::Header { label: "Parse", .. }));
        assert!(matches!(rows[1], StepRow::Spacer));
        assert!(matches!(rows[2], StepRow::Header { label: "World", .. }));
        assert!(matches!(rows[3], StepRow::Spacer));
        assert!(matches!(
            rows[4],
            StepRow::Header {
                label: "Lighting",
                ..
            }
        ));
        assert!(matches!(rows[5], StepRow::Spacer));
        assert!(matches!(rows[6], StepRow::Header { label: "World", .. }));
        assert!(matches!(rows[7], StepRow::Spacer));
        assert!(matches!(
            rows[8],
            StepRow::Header {
                label: "Lighting",
                ..
            }
        ));
        assert!(matches!(rows[9], StepRow::Spacer));
        assert!(matches!(rows[10], StepRow::Step(_)));

        let StepRow::Step(step) = &rows[10] else {
            unreachable!("the open section separates its header from the first step");
        };
        assert_eq!(step_line(step, true).spans[0].content, "  ");
    }

    #[test]
    fn fused_background_stage_stays_muted_while_its_progress_is_live() {
        let reporter = super::super::TuiReporter::new(
            &[
                descriptor(StageId::LightmapBake),
                descriptor(StageId::ShadowmaskAtlas),
            ],
            LogSink::default(),
        );
        reporter.begin_stage(StageId::LightmapBake);
        reporter.begin_background_stage(StageId::ShadowmaskAtlas);

        let state = reporter.lock();
        let foreground = state.steps[state.active_index().unwrap()].id;
        let lightmap = state
            .steps
            .iter()
            .find(|step| step.id == StageId::LightmapBake)
            .unwrap();
        let shadowmask = state
            .steps
            .iter()
            .find(|step| step.id == StageId::ShadowmaskAtlas)
            .unwrap();

        assert_eq!(foreground, StageId::LightmapBake);
        assert_eq!(rendered_step_color(&state, lightmap.id), Some(PRIMARY));
        assert_eq!(rendered_step_color(&state, shadowmask.id), Some(MUTED));
    }

    #[test]
    fn zero_present_sections_are_omitted() {
        let mut state =
            TuiState::new(&[descriptor(StageId::Parsing), descriptor(StageId::Packing)]);
        state.begin_step(StageId::Parsing);
        let text = rendered(&mut state, 40, 20);
        assert!(text.contains("Parse 0/1"));
        assert!(text.contains("Pack 0/1"));
        assert!(!text.contains("World"));
        assert!(!text.contains("Lighting"));
    }

    #[test]
    fn p4_skips_advance_the_open_section_monotonically() {
        let mut state = state();
        for stage in [
            StageId::AnimatedDirectShBake,
            StageId::EntityShadowLights,
            StageId::DirectShDeltaBake,
            StageId::BillboardDirectScatterBake,
        ] {
            state.step_mut(stage).unwrap().status = StepStatus::Skipped;
            assert_eq!(open_section(&state), Some(2));
        }
        for stage in [StageId::ChunkLightList, StageId::AtlasPreparation] {
            state.step_mut(stage).unwrap().status = StepStatus::Skipped;
            assert_eq!(open_section(&state), Some(3));
        }
        for stage in [
            StageId::LightmapBake,
            StageId::ShadowmaskAtlas,
            StageId::AnimatedLightChunks,
            StageId::AnimatedWeightMaps,
        ] {
            state.step_mut(stage).unwrap().status = StepStatus::Skipped;
            assert_eq!(open_section(&state), Some(4));
        }
        state.step_mut(StageId::TextureMips).unwrap().status = StepStatus::Skipped;
        assert_eq!(open_section(&state), Some(5));
    }

    #[test]
    fn p5_overflow_keeps_the_active_step_visible() {
        let mut state = state();
        state.step_mut(StageId::NavMesh).unwrap().status = StepStatus::Done;
        assert_eq!(open_section(&state), Some(1));
        state.begin_step(StageId::LightmapBake);
        let rows = step_rows(&state);
        let active = rows
            .iter()
            .position(|row| row.is_active_step(Some(StageId::LightmapBake)));
        let offset = active_scroll_offset(rows.len(), 3, active);
        assert!(offset <= active.unwrap() && active.unwrap() < offset + 3);
        let text = rendered(&mut state, 40, 9);
        assert!(text.contains("Lightmap Bake"));
    }

    #[test]
    fn p7_completion_opens_pack_without_a_spinner() {
        let mut state = state();
        for step in &mut state.steps {
            step.status = StepStatus::Done;
        }
        let text = rendered(&mut state, 40, 30);
        assert_eq!(open_section(&state), Some(5));
        assert!(text.contains("Pack 5/5"));
        assert!(!text.contains(ACTIVITY_FRAMES[0]));
    }

    #[test]
    fn p8_failure_opens_the_failed_frontier_section() {
        let mut state = state();
        state.begin_step(StageId::EntityShadowLights);
        state.begin_step(StageId::DirectShDeltaBake);
        for step in &mut state.steps {
            if step.status == StepStatus::Active {
                step.status = StepStatus::Failed;
            }
        }
        let text = rendered(&mut state, 40, 30);
        assert_eq!(open_section(&state), Some(2));
        assert!(text.contains("EntityShadowLights"));
        assert!(text.contains("Direct SH Delta Bake"));
        assert!(text.contains("!"));
    }

    #[test]
    fn failure_at_minimum_full_layout_keeps_lighting_frontier_visible() {
        let reporter = super::super::TuiReporter::new(
            &pipeline::ORDERED_STAGES
                .iter()
                .copied()
                .map(descriptor)
                .collect::<Vec<_>>(),
            LogSink::default(),
        );
        reporter.begin_stage(StageId::LightmapBake);
        reporter.finalize_failure();

        let mut terminal = Terminal::new(TestBackend::new(68, 18)).unwrap();
        terminal
            .draw(|frame| {
                // The steps pane inside the 68x18 full layout is 32x14 at y=1.
                let state = reporter.lock();
                draw_steps(frame, Rect::new(0, 1, 32, 14), &state);
            })
            .unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();

        assert!(text.contains("Lighting 0/5"));
        assert!(text.contains("!   Lightmap Bake"));
    }

    // A whole-stage hit marks its step cached by glyph, not colour alone:
    // the bar's cached glyph in place of the done tick. A done step with a
    // fresh unit keeps the tick.
    #[test]
    fn a_fully_cached_step_is_marked_by_glyph() {
        let mut state = state();
        let hit = StageProgress::with_total(1);
        hit.advance_cached(1);
        let mixed = StageProgress::with_total(4);
        mixed.advance_cached(3);
        mixed.advance_fresh(1);
        for (id, progress) in [(StageId::ShBake, hit), (StageId::DeltaShBake, mixed)] {
            let step = state.step_mut(id).unwrap();
            step.status = StepStatus::Done;
            step.progress = Some(progress);
        }
        let cached = step_line(state.step_mut(StageId::ShBake).unwrap(), false);
        let fresh = step_line(state.step_mut(StageId::DeltaShBake).unwrap(), false);
        assert_eq!(cached.spans[1].content, format!("{CACHED_MARKER} "));
        assert!(CACHED_MARKER.starts_with(super::super::tui_bar::CACHED_GLYPH));
        assert_eq!(cached.spans[1].style.fg, Some(CACHED));
        assert_eq!(fresh.spans[1].content, "\u{2713}   ");
        assert_ne!(
            cached.spans[1].content.trim(),
            fresh.spans[1].content.trim(),
            "the marks differ by glyph"
        );

        state.begin_step(StageId::DirectShBake);
        let text = rendered(&mut state, 40, 30);
        assert!(text.contains("\u{2593}   SH Bake"), "{text}");
        assert!(text.contains("\u{2713}   Delta SH Bake"), "{text}");
    }

    #[test]
    fn scrolling_keeps_active_step_visible() {
        assert_eq!(active_scroll_offset(21, 5, Some(0)), 0);
        let offset = active_scroll_offset(21, 5, Some(12));
        assert!(offset <= 12 && 12 < offset + 5);
        assert_eq!(active_scroll_offset(21, 5, Some(20)), 16);
    }

    #[test]
    fn no_active_step_scrolls_to_bottom_when_overflowing() {
        assert_eq!(active_scroll_offset(21, 5, None), 16);
        assert_eq!(active_scroll_offset(5, 5, None), 0);
        assert_eq!(active_scroll_offset(3, 5, None), 0);
        assert_eq!(active_scroll_offset(21, 0, None), 0);
    }
}
