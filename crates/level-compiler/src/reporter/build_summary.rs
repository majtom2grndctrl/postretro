//! The Build Summary a successful build prints.
//! See: `context/lib/build_pipeline.md`.

use std::time::Duration;

use super::{CostCauses, ProgressCounts, SiCount, TimingRow};
use crate::pipeline::StageId;

/// The narrowest label column; a longer row label widens it.
const MIN_LABEL_COLUMN: usize = 15;

/// The most fully cached stages the totals name; past it they are counted.
const FULLY_CACHED_NAMED: usize = 5;

/// The indent a sub-row's label takes beneath its parent's.
const SUB_ROW_INDENT: &str = "  ";

/// A successful build's closing summary: stage timings with each stage's
/// unit counts, the cost causes, then detail blocks.
#[derive(Debug)]
pub struct BuildSummary {
    /// In display order: each top-level row, then its sub-rows. The
    /// top-level rows partition `total`, less glue between stages.
    pub timings: Vec<TimingRow>,
    pub total: Duration,
    /// Lines printed after the timings and a blank line, each carrying its
    /// own indent: e.g. the mover-lighting block.
    pub details: Vec<String>,
    /// Each finished stage's final unit counts, in finish order; `total` is
    /// `None` for a stage that published none. The progress ledger fills it
    /// as the build finalizes.
    pub stage_counts: Vec<(StageId, ProgressCounts)>,
    /// What made the re-tracing stages re-trace.
    pub cost_causes: CostCauses,
}

impl BuildSummary {
    /// A summary of timings and details; the counts and causes arrive later.
    pub fn new(timings: Vec<TimingRow>, total: Duration, details: Vec<String>) -> Self {
        Self {
            timings,
            total,
            details,
            stage_counts: Vec::new(),
            cost_causes: CostCauses::default(),
        }
    }

    /// The final counts of the stage whose row is labelled `name`; `None`
    /// for a row that names no stage.
    pub fn counts_of(&self, name: &str) -> Option<ProgressCounts> {
        self.stage_counts
            .iter()
            .find(|(id, _)| id.label() == name)
            .map(|(_, counts)| *counts)
    }

    /// The top-level rows, which partition `total`.
    fn top_level(&self) -> impl Iterator<Item = &TimingRow> {
        self.timings.iter().filter(|row| row.is_top_level())
    }

    /// Stages whose every unit, of a non-empty published total, was cached.
    pub fn fully_cached_stages(&self) -> Vec<&'static str> {
        self.top_level()
            .filter(|row| self.counts_of(row.label).is_some_and(|c| c.fully_cached()))
            .map(|row| row.label)
            .collect()
    }

    /// The fresh compute time: the summed time of the stages that computed
    /// at least one fresh unit. A fully cached stage, an empty one and a row
    /// that names no stage add nothing.
    pub fn fresh_compute(&self) -> Duration {
        self.top_level()
            .filter(|row| self.counts_of(row.label).is_some_and(|c| c.fresh > 0))
            .map(|row| row.duration)
            .sum()
    }

    /// Total less the top-level rows' sum: the glue between stages. `None`
    /// when the rows sum past Total.
    pub fn residual(&self) -> Option<Duration> {
        self.total
            .checked_sub(self.top_level().map(|row| row.duration).sum())
    }

    /// A row's label as printed: a sub-row's indented beneath its parent.
    fn display_label(row: &TimingRow) -> String {
        match row.parent {
            Some(_) => format!("{SUB_ROW_INDENT}{}", row.label),
            None => row.label.to_owned(),
        }
    }

    /// A stage row's counts: `"   97% cached     25 fresh of 896"`, counts
    /// in SI ([`SiCount`]); empty for a sub-row and a row with no published,
    /// non-empty total.
    fn row_counts(&self, row: &TimingRow) -> String {
        if !row.is_top_level() {
            return String::new();
        }
        match self.counts_of(row.label) {
            Some(ProgressCounts {
                cached,
                fresh,
                total: Some(total),
            }) if total > 0 => format!(
                "  {:>3}% cached  {:>5} fresh of {}",
                cached.saturating_mul(100) / total,
                SiCount::of(fresh).to_string(),
                SiCount::of(total)
            ),
            _ => String::new(),
        }
    }

    /// The totals' fully cached line: the stages named when at most
    /// [`FULLY_CACHED_NAMED`], else counted against the stages that
    /// counted units.
    fn fully_cached_line(&self, column: usize) -> String {
        let cached = self.fully_cached_stages();
        let shown = if cached.is_empty() {
            "none".to_owned()
        } else if cached.len() <= FULLY_CACHED_NAMED {
            cached.join(", ")
        } else {
            let counted = self
                .top_level()
                .filter(|row| {
                    self.counts_of(row.label)
                        .is_some_and(|c| c.total.is_some_and(|total| total > 0))
                })
                .count();
            format!("{} of {counted} stages", cached.len())
        };
        format!("  {: <column$} {shown}", "Fully cached")
    }

    /// The label column's width: the widest row label, at least
    /// [`MIN_LABEL_COLUMN`], so every row's figures line up.
    fn label_column(&self) -> usize {
        self.timings
            .iter()
            .map(|row| Self::display_label(row).chars().count())
            .fold(MIN_LABEL_COLUMN, usize::max)
    }

    /// The summary's text, line by line.
    pub fn lines(&self) -> Vec<String> {
        let column = self.label_column();
        let mut lines = vec![String::new(), "Build Summary:".to_owned()];
        for row in &self.timings {
            lines.push(format!(
                "  {: <column$} {:>6.2}s{}",
                Self::display_label(row),
                row.duration.as_secs_f32(),
                self.row_counts(row)
            ));
        }
        lines.push(format!(
            "  {: <column$} {:>6.2}s",
            "Total",
            self.total.as_secs_f32()
        ));
        if !self.stage_counts.is_empty() {
            let fresh_stages = self
                .top_level()
                .filter(|row| self.counts_of(row.label).is_some_and(|c| c.fresh > 0))
                .count();
            lines.push(format!(
                "  {: <column$} {:>6.2}s  in {fresh_stages} {}",
                "Fresh compute",
                self.fresh_compute().as_secs_f32(),
                if fresh_stages == 1 { "stage" } else { "stages" }
            ));
            lines.push(self.fully_cached_line(column));
        }
        if !self.cost_causes.stages.is_empty() {
            lines.push(String::new());
            lines.push("Re-traced because of:".to_owned());
            lines.extend(self.cost_causes.lines());
        }
        if !self.details.is_empty() {
            lines.push(String::new());
            lines.extend(self.details.iter().cloned());
        }
        lines
    }

    /// Print to stdout; every frontend prints the same text.
    pub fn print(&self) {
        for line in self.lines() {
            println!("{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(cached: usize, fresh: usize, total: Option<usize>) -> ProgressCounts {
        ProgressCounts {
            cached,
            fresh,
            total,
        }
    }

    fn summary() -> BuildSummary {
        let mut summary = BuildSummary::new(
            vec![
                TimingRow::top("Parsing", Duration::from_millis(500)),
                TimingRow::top("Lightmap Bake", Duration::from_secs(4)),
                TimingRow::sub("Lightmap Bake", "TexelSteps", Duration::from_secs(1)),
                TimingRow::top("SH Bake", Duration::from_secs(2)),
                TimingRow::top("NavMesh", Duration::from_millis(250)),
            ],
            Duration::from_secs(8),
            Vec::new(),
        );
        summary.stage_counts = vec![
            (StageId::Parsing, counts(0, 1, Some(1))),
            (StageId::LightmapBake, counts(97, 3, Some(100))),
            (StageId::ShBake, counts(40, 0, Some(40))),
            (StageId::NavMesh, counts(0, 0, None)),
        ];
        summary
    }

    // S6 and S7: each stage row carries its cached share and its SI counts;
    // the totals give the fresh compute time and name the fully cached
    // stages. A null row and a sub-line carry nothing.
    #[test]
    fn rows_carry_the_cached_share_and_totals_name_fully_cached_stages() {
        let summary = summary();
        let lines = summary.lines();
        for expected in [
            "  Lightmap Bake     4.00s   97% cached      3 fresh of 100",
            "  SH Bake           2.00s  100% cached      0 fresh of 40",
            "  Parsing           0.50s    0% cached      1 fresh of 1",
            "  NavMesh           0.25s",
            "    TexelSteps      1.00s",
            "  Total             8.00s",
            "  Fresh compute     4.50s  in 2 stages",
            "  Fully cached    SH Bake",
        ] {
            assert!(
                lines.contains(&expected.to_owned()),
                "{expected}: {lines:#?}"
            );
        }
        assert_eq!(summary.fully_cached_stages(), ["SH Bake"]);
        // Parsing and the lightmap computed fresh units; the sub-line and
        // the fully cached and null stages add nothing.
        assert_eq!(summary.fresh_compute(), Duration::from_millis(4500));
        // The residual sums top-level rows only: the TexelSteps sub-row is
        // summed worker time, not a share of Total.
        assert_eq!(summary.residual(), Some(Duration::from_millis(1250)));
    }

    // S6: a row's counts read in SI, and its cached share never reaches
    // 100% while one unit is fresh.
    #[test]
    fn row_counts_read_in_si() {
        let mut summary = summary();
        summary.stage_counts[2] = (StageId::ShBake, counts(999_999, 1, Some(1_000_000)));
        assert!(
            summary.lines().contains(
                &"  SH Bake           2.00s   99% cached      1 fresh of 1.00M".to_owned()
            ),
            "{:#?}",
            summary.lines()
        );
    }

    // A label past 15 characters widens the column for every row, so the
    // figures stay aligned.
    #[test]
    fn a_long_label_widens_the_column_for_every_row() {
        let mut summary = summary();
        summary.timings.push(TimingRow::top(
            "Billboard Direct Scatter Bake",
            Duration::from_secs(1),
        ));
        let lines = summary.lines();
        for expected in [
            "  Billboard Direct Scatter Bake   1.00s",
            "  SH Bake                         2.00s  100% cached      0 fresh of 40",
            "  Total                           8.00s",
            "  Fully cached                  SH Bake",
        ] {
            assert!(
                lines.contains(&expected.to_owned()),
                "{expected}: {lines:#?}"
            );
        }
    }

    // A stage with nothing to do shows no share, never 100% cached.
    #[test]
    fn a_zero_total_row_carries_no_share() {
        let mut summary = summary();
        summary.stage_counts[3] = (StageId::NavMesh, counts(0, 0, Some(0)));
        assert!(
            summary
                .lines()
                .contains(&"  NavMesh           0.25s".to_owned())
        );
        assert!(!summary.fully_cached_stages().contains(&"NavMesh"));
    }

    // S7: past five fully cached stages, the totals count them against
    // the stages that counted units rather than naming them all.
    #[test]
    fn many_fully_cached_stages_are_counted() {
        let ids = [
            StageId::Parsing,
            StageId::Partitioning,
            StageId::Visibility,
            StageId::Geometry,
            StageId::BvhBuild,
            StageId::CellVisibility,
            StageId::LightmapBake,
        ];
        let mut summary = BuildSummary::new(
            ids.iter()
                .map(|id| TimingRow::top(id.label(), Duration::from_millis(100)))
                .collect(),
            Duration::from_secs(1),
            Vec::new(),
        );
        summary.stage_counts = ids
            .iter()
            .map(|&id| {
                let fresh = usize::from(id == StageId::LightmapBake);
                (id, counts(4 - fresh, fresh, Some(4)))
            })
            .collect();
        let lines = summary.lines();
        assert!(
            lines.contains(&"  Fully cached    6 of 7 stages".to_owned()),
            "{lines:#?}"
        );
        assert!(lines.contains(&"  Fresh compute     0.10s  in 1 stage".to_owned()));

        summary.stage_counts.truncate(2);
        assert!(
            summary
                .lines()
                .contains(&"  Fully cached    Parsing, Partitioning".to_owned())
        );
        summary.stage_counts.clear();
        summary
            .stage_counts
            .push((StageId::Parsing, counts(0, 4, Some(4))));
        assert!(
            summary
                .lines()
                .contains(&"  Fully cached    none".to_owned())
        );
    }
}
