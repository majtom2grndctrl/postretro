//! The Build Summary's timing rows: top-level rows that partition Total,
//! and sub-rows that detail one of them.
//! See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

use std::time::{Duration, Instant};

/// The most Total may exceed the top-level rows' sum by on a build: glue
/// between stages, never a stage's work.
///
/// Provisional, from the gate fixtures and the dev maps at Task 5 of
/// `warm-build-fixed-costs`. Task 6 re-sets it from the phase-1
/// measurement: the largest observed residual plus 25%, floored at 50 ms.
#[cfg(test)]
pub(crate) const SUMMARY_RESIDUAL_BOUND: Duration = Duration::from_millis(50);

/// A stretch of wall time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallSpan {
    pub start: Instant,
    pub end: Instant,
}

impl WallSpan {
    /// From `start` until now.
    pub fn since(start: Instant) -> Self {
        Self {
            start,
            end: Instant::now(),
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.end.saturating_duration_since(self.start)
    }

    #[cfg(test)]
    fn overlaps(&self, other: &Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

/// One timing row of the Build Summary.
#[derive(Debug, Clone, PartialEq)]
pub struct TimingRow {
    pub label: &'static str,
    pub duration: Duration,
    /// The top-level row this sub-row details; `None` for a top-level row.
    pub parent: Option<&'static str>,
    /// The wall time a top-level row was timed over. Rows that split one
    /// span between them both hold it. Empty for a sub-row, whose time is
    /// part of its parent's or summed over workers, and for a row built
    /// by hand.
    pub spans: Vec<WallSpan>,
}

impl TimingRow {
    /// A top-level row with no recorded span.
    #[cfg(test)]
    pub fn top(label: &'static str, duration: Duration) -> Self {
        Self {
            label,
            duration,
            parent: None,
            spans: Vec::new(),
        }
    }

    /// A sub-row of the top-level row `parent`.
    pub fn sub(parent: &'static str, label: &'static str, duration: Duration) -> Self {
        Self {
            label,
            duration,
            parent: Some(parent),
            spans: Vec::new(),
        }
    }

    pub fn is_top_level(&self) -> bool {
        self.parent.is_none()
    }
}

/// The rows a build collects as its stages finish, in finish order.
#[derive(Debug, Default)]
pub struct Timings {
    rows: Vec<TimingRow>,
}

impl Timings {
    pub fn new() -> Self {
        Self::default()
    }

    /// A top-level row timed over `span`.
    pub fn row(&mut self, label: &'static str, span: WallSpan) {
        self.row_over(label, vec![span]);
    }

    /// A top-level row timed over disjoint `spans`: work whose stretches
    /// other rows separate.
    pub fn row_over(&mut self, label: &'static str, spans: Vec<WallSpan>) {
        self.rows.push(TimingRow {
            label,
            duration: spans.iter().map(WallSpan::elapsed).sum(),
            parent: None,
            spans,
        });
    }

    /// Two top-level rows splitting `span`: `second` takes `second_share`,
    /// its own work interleaved through the span, and `first` the rest.
    pub fn split(
        &mut self,
        span: WallSpan,
        first: &'static str,
        second: &'static str,
        second_share: Duration,
    ) {
        for (label, duration) in [
            (first, span.elapsed().saturating_sub(second_share)),
            (second, second_share),
        ] {
            self.rows.push(TimingRow {
                label,
                duration,
                parent: None,
                spans: vec![span],
            });
        }
    }

    /// A sub-row of the top-level row `parent`.
    pub fn sub_row(&mut self, parent: &'static str, label: &'static str, duration: Duration) {
        self.rows.push(TimingRow::sub(parent, label, duration));
    }

    /// The rows in display order: each top-level row in finish order,
    /// then its sub-rows in theirs.
    pub fn into_rows(self) -> Vec<TimingRow> {
        let (top, subs): (Vec<_>, Vec<_>) =
            self.rows.into_iter().partition(|row| row.is_top_level());
        debug_assert!(
            subs.iter()
                .all(|sub| top.iter().any(|row| Some(row.label) == sub.parent)),
            "every sub-row details a top-level row: {subs:?}"
        );
        let mut ordered = Vec::with_capacity(top.len() + subs.len());
        for row in top {
            let label = row.label;
            ordered.push(row);
            ordered.extend(subs.iter().filter(|sub| sub.parent == Some(label)).cloned());
        }
        ordered
    }
}

/// The pairs of top-level rows whose spans overlap, where the two do not
/// split one span between them; and the split spans their rows' times
/// overrun. Empty when the top-level rows partition their time.
#[cfg(test)]
pub(crate) fn overlapping_rows(rows: &[TimingRow]) -> Vec<String> {
    let top: Vec<&TimingRow> = rows.iter().filter(|row| row.is_top_level()).collect();
    let mut problems = Vec::new();
    for (index, row) in top.iter().enumerate() {
        for other in &top[index + 1..] {
            let overlap = row
                .spans
                .iter()
                .any(|span| other.spans.iter().any(|o| span.overlaps(o)));
            if overlap && row.spans != other.spans {
                problems.push(format!("{} overlaps {}", row.label, other.label));
            }
        }
        // The first row of a split span: the split rows' times together
        // fit inside it.
        if row.spans.is_empty() || top[..index].iter().any(|r| r.spans == row.spans) {
            continue;
        }
        let shared: Duration = top
            .iter()
            .filter(|other| other.spans == row.spans)
            .map(|other| other.duration)
            .sum();
        if shared > row.spans.iter().map(WallSpan::elapsed).sum() {
            problems.push(format!(
                "{} and the rows splitting its span overrun it",
                row.label
            ));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: Instant, from_ms: u64, to_ms: u64) -> WallSpan {
        WallSpan {
            start: start + Duration::from_millis(from_ms),
            end: start + Duration::from_millis(to_ms),
        }
    }

    // Sub-rows print under their parent whatever order they finished in.
    #[test]
    fn sub_rows_follow_their_parent() {
        let t = Instant::now();
        let mut timings = Timings::new();
        timings.split(
            span(t, 0, 10),
            "Lightmap Bake",
            "ShadowmaskAtlas",
            Duration::from_millis(3),
        );
        timings.sub_row("Lightmap Bake", "TexelSteps", Duration::from_millis(40));
        timings.row("Packing", span(t, 10, 12));
        timings.sub_row("Packing", "SH bound", Duration::from_millis(1));
        let rows = timings.into_rows();
        let shape: Vec<_> = rows
            .iter()
            .map(|r| (r.parent, r.label, r.duration))
            .collect();
        assert_eq!(
            shape,
            [
                (None, "Lightmap Bake", Duration::from_millis(7)),
                (
                    Some("Lightmap Bake"),
                    "TexelSteps",
                    Duration::from_millis(40)
                ),
                (None, "ShadowmaskAtlas", Duration::from_millis(3)),
                (None, "Packing", Duration::from_millis(2)),
                (Some("Packing"), "SH bound", Duration::from_millis(1)),
            ]
        );
        assert!(
            overlapping_rows(&rows).is_empty(),
            "{:?}",
            overlapping_rows(&rows)
        );
    }

    // A row whose span holds another top-level row's is caught; a row
    // timed over the stretches around it is not.
    #[test]
    fn a_nested_top_level_span_is_caught() {
        let t = Instant::now();
        let mut nested = Timings::new();
        nested.row("SH Gates", span(t, 0, 10));
        nested.row("EntityShadowLights", span(t, 2, 4));
        assert_eq!(
            overlapping_rows(&nested.into_rows()),
            ["SH Gates overlaps EntityShadowLights"]
        );

        let mut around = Timings::new();
        around.row_over("SH Gates", vec![span(t, 0, 2), span(t, 4, 10)]);
        around.row("EntityShadowLights", span(t, 2, 4));
        let rows = around.into_rows();
        assert!(overlapping_rows(&rows).is_empty());
        assert_eq!(rows[0].duration, Duration::from_millis(8));
    }
}
