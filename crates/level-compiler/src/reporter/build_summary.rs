//! The Build Summary a successful build prints.
//! See: `context/lib/build_pipeline.md`.

use std::time::Duration;

use super::{CostCauses, ProgressCounts};
use crate::pipeline::StageId;

/// A successful build's closing summary: stage timings with each stage's
/// unit counts, the cost causes, then detail blocks.
#[derive(Debug)]
pub struct BuildSummary {
    pub timings: Vec<(&'static str, Duration)>,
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
    pub fn new(
        timings: Vec<(&'static str, Duration)>,
        total: Duration,
        details: Vec<String>,
    ) -> Self {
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

    /// Stages whose every unit, of a non-empty published total, was cached.
    pub fn fully_cached_stages(&self) -> Vec<&'static str> {
        self.timings
            .iter()
            .filter(|(name, _)| self.counts_of(name).is_some_and(|c| c.fully_cached()))
            .map(|(name, _)| *name)
            .collect()
    }

    /// The fresh compute time: the summed time of the stages that computed
    /// at least one fresh unit. A fully cached stage, an empty one and a row
    /// that names no stage add nothing.
    pub fn fresh_compute(&self) -> Duration {
        self.timings
            .iter()
            .filter(|(name, _)| self.counts_of(name).is_some_and(|c| c.fresh > 0))
            .map(|(_, duration)| *duration)
            .sum()
    }

    /// A stage row's cached share, `" 97% cached"`; empty for a row with no
    /// published, non-empty total.
    fn cached_share(&self, name: &str) -> String {
        match self.counts_of(name) {
            Some(ProgressCounts {
                cached,
                total: Some(total),
                ..
            }) if total > 0 => format!("  {:>3}% cached", cached.saturating_mul(100) / total),
            _ => String::new(),
        }
    }

    /// The summary's text, line by line.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![String::new(), "Build Summary:".to_owned()];
        for (name, duration) in &self.timings {
            lines.push(format!(
                "  {: <15} {:>6.2}s{}",
                name,
                duration.as_secs_f32(),
                self.cached_share(name)
            ));
        }
        lines.push(format!(
            "  {: <15} {:>6.2}s",
            "Total",
            self.total.as_secs_f32()
        ));
        if !self.stage_counts.is_empty() {
            let cached = self.fully_cached_stages();
            lines.push(format!(
                "  Fully cached: {}",
                if cached.is_empty() {
                    "none".to_owned()
                } else {
                    cached.join(", ")
                }
            ));
            lines.push(format!(
                "  Fresh compute: {:.2}s",
                self.fresh_compute().as_secs_f32()
            ));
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
                ("Parsing", Duration::from_millis(500)),
                ("Lightmap Bake", Duration::from_secs(4)),
                ("  TexelSteps", Duration::from_secs(1)),
                ("SH Bake", Duration::from_secs(2)),
                ("NavMesh", Duration::from_millis(250)),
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

    #[test]
    fn rows_carry_the_cached_share_and_totals_name_fully_cached_stages() {
        let summary = summary();
        let lines = summary.lines();
        assert!(
            lines.contains(&"  Lightmap Bake     4.00s   97% cached".to_owned()),
            "{lines:#?}"
        );
        assert!(
            lines.contains(&"  SH Bake           2.00s  100% cached".to_owned()),
            "{lines:#?}"
        );
        assert!(
            lines.contains(&"  NavMesh           0.25s".to_owned()),
            "a null row: {lines:#?}"
        );
        assert!(
            lines.contains(&"    TexelSteps      1.00s".to_owned()),
            "{lines:#?}"
        );
        assert_eq!(summary.fully_cached_stages(), ["SH Bake"]);
        assert!(lines.contains(&"  Fully cached: SH Bake".to_owned()));
        // Parsing and the lightmap computed fresh units; the sub-line and
        // the fully cached and null stages add nothing.
        assert_eq!(summary.fresh_compute(), Duration::from_millis(4500));
        assert!(lines.contains(&"  Fresh compute: 4.50s".to_owned()));
    }
}
