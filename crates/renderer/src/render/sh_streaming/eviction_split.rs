//! Eviction's frame-thread CPU split into its loops, totalled over a drain
//! and logged once, off the frame thread (`split_log.rs`), when the drain
//! evicted many words: a measurement aid. In
//! a build without `dev-tools` both types are empty and read no clock.
//! See: context/lib/rendering_pipeline.md §12 (CPU Stage Timing)

/// One timed stretch of an eviction or of its batch's capture. Each is a
/// whole loop or call, never one iteration, so the clock adds nothing per
/// word, run or row.
#[derive(Debug, Clone, Copy)]
pub(super) enum EvictionStep {
    /// An eviction begun or resumed, before its records.
    Lookup,
    /// The share-count pass over each stored run of probe words, giving
    /// the runs whose last reference left with their moment pairs.
    ReleaseWords,
    /// `record_evicted_runs`: priors, samples and the request's runs, per
    /// released run.
    Record,
    /// Both word mirrors zeroed, a `fill` per released run.
    Mirrors,
    /// Released words counted per affinity row, stepped along each run,
    /// and the cluster's distinct rows sorted.
    RowCounts,
    /// One `release_row_refs` per distinct affinity row.
    RowRefs,
    /// Referenced stored nodes released; the freed ranges go back joined.
    Nodes,
    /// The per-sparse-row loop: references, row-pair clears and row refs,
    /// then each family's pool frees together.
    SparseRows,
    /// Promotion and sampleable sets, and the compose-wait check.
    ComposeWaits,
    /// The batch capture's word runs merged and their values copied.
    CaptureWords,
    /// `capture_moment_texels`: one texel per word, the tile references
    /// walked along each run.
    CaptureTexels,
    /// The captured piece appended to its request.
    Append,
}

#[cfg(feature = "dev-tools")]
impl EvictionStep {
    const COUNT: usize = 12;
    const ALL: [Self; Self::COUNT] = [
        Self::Lookup,
        Self::ReleaseWords,
        Self::Record,
        Self::Mirrors,
        Self::RowCounts,
        Self::RowRefs,
        Self::Nodes,
        Self::SparseRows,
        Self::ComposeWaits,
        Self::CaptureWords,
        Self::CaptureTexels,
        Self::Append,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Lookup => "lookup",
            Self::ReleaseWords => "release_words",
            Self::Record => "record",
            Self::Mirrors => "mirrors",
            Self::RowCounts => "row_counts",
            Self::RowRefs => "row_refs",
            Self::Nodes => "nodes",
            Self::SparseRows => "sparse_rows",
            Self::ComposeWaits => "compose_waits",
            Self::CaptureWords => "capture_words",
            Self::CaptureTexels => "capture_texels",
            Self::Append => "append",
        }
    }

    const fn is_capture(self) -> bool {
        matches!(
            self,
            Self::CaptureWords | Self::CaptureTexels | Self::Append
        )
    }
}

/// A drain whose evictions released more words than this logs its split:
/// a cohort, not the odd cluster leaving.
#[cfg(feature = "dev-tools")]
const LOG_WORDS: u64 = 10_000;

/// A lap clock: each `charge` bills the time since the previous lap (or the
/// start) to one step, so consecutive laps cover the timed stretch whole.
pub(super) struct SplitLap {
    #[cfg(feature = "dev-tools")]
    at: std::time::Instant,
}

impl SplitLap {
    pub(super) fn start() -> Self {
        Self {
            #[cfg(feature = "dev-tools")]
            at: std::time::Instant::now(),
        }
    }

    pub(super) fn charge(&mut self, split: &mut EvictionSplit, step: EvictionStep) {
        #[cfg(feature = "dev-tools")]
        {
            let now = std::time::Instant::now();
            let ns = u64::try_from(now.duration_since(self.at).as_nanos()).unwrap_or(u64::MAX);
            let total = &mut split.ns[step as usize];
            *total = total.saturating_add(ns);
            self.at = now;
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = (split, step);
    }
}

/// One drain's eviction totals: time per step and what the work was made of.
#[derive(Debug, Default)]
pub(super) struct EvictionSplit {
    #[cfg(feature = "dev-tools")]
    ns: [u64; EvictionStep::COUNT],
    #[cfg(feature = "dev-tools")]
    clusters: u64,
    /// Words whose last reference left.
    #[cfg(feature = "dev-tools")]
    words: u64,
    /// Sparse rows whose last reference left.
    #[cfg(feature = "dev-tools")]
    rows: u64,
    /// Each evicting cluster's released word runs, summed, joined at the
    /// eviction gap.
    #[cfg(feature = "dev-tools")]
    runs: u64,
    /// The captured batches' sampled runs once merged across clusters,
    /// promoted clusters' runs included when a promotion shares the batch.
    #[cfg(feature = "dev-tools")]
    merged_runs: u64,
    /// The tile-reference table the last capture searched: tiles and probe
    /// entries.
    #[cfg(feature = "dev-tools")]
    tiles: u32,
    #[cfg(feature = "dev-tools")]
    tile_entries: usize,
}

impl EvictionSplit {
    /// An eviction released `words` probe words: a batch of its run pieces.
    pub(super) fn count_words(&mut self, words: usize) {
        #[cfg(feature = "dev-tools")]
        {
            self.words += words as u64;
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = words;
    }

    /// An eviction finished: its cluster's last record is done. A cluster a
    /// limit stopped part-way counts in the drain it finishes, its words in
    /// the drains that released them, so each drain's line sums its own work.
    pub(super) fn count_finished_cluster(&mut self) {
        #[cfg(feature = "dev-tools")]
        {
            self.clusters += 1;
        }
    }

    /// An evicting cluster's released words recorded as `runs` runs.
    pub(super) fn count_runs(&mut self, runs: usize) {
        #[cfg(feature = "dev-tools")]
        {
            self.runs += runs as u64;
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = runs;
    }

    pub(super) fn count_row(&mut self) {
        #[cfg(feature = "dev-tools")]
        {
            self.rows += 1;
        }
    }

    /// A captured eviction batch: its merged sampled runs and the
    /// tile-reference table it searched.
    pub(super) fn count_capture(&mut self, merged_runs: usize, tiles: u32, tile_entries: usize) {
        #[cfg(feature = "dev-tools")]
        {
            self.merged_runs += merged_runs as u64;
            self.tiles = tiles;
            self.tile_entries = tile_entries;
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = (merged_runs, tiles, tile_entries);
    }

    /// Add `other`'s times and counts; its tile-reference table replaces
    /// this one's when it searched one.
    pub(super) fn absorb(&mut self, other: Self) {
        #[cfg(feature = "dev-tools")]
        {
            for (total, ns) in self.ns.iter_mut().zip(other.ns) {
                *total = total.saturating_add(ns);
            }
            self.clusters += other.clusters;
            self.words += other.words;
            self.rows += other.rows;
            self.runs += other.runs;
            self.merged_runs += other.merged_runs;
            if other.tile_entries > 0 || other.tiles > 0 {
                self.tiles = other.tiles;
                self.tile_entries = other.tile_entries;
            }
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = other;
    }

    /// Finished clusters and released words so far this drain.
    #[cfg(all(test, feature = "dev-tools"))]
    pub(super) fn totals(&self) -> (u64, u64) {
        (self.clusters, self.words)
    }

    /// A drain ended: log its split if it evicted a cohort, then start over.
    pub(super) fn finish_drain(&mut self) {
        #[cfg(feature = "dev-tools")]
        {
            if self.words > LOG_WORDS {
                super::split_log::info(
                    module_path!(),
                    format!("[SH eviction split] {}", self.line()),
                );
            }
            *self = Self::default();
        }
    }

    #[cfg(feature = "dev-tools")]
    fn line(&self) -> String {
        use std::fmt::Write;
        let ms = |ns: u64| ns as f64 / 1e6;
        let (capture, evict): (Vec<_>, Vec<_>) = EvictionStep::ALL
            .into_iter()
            .partition(|step| step.is_capture());
        let total = |steps: &[EvictionStep]| -> u64 {
            steps.iter().map(|&step| self.ns[step as usize]).sum()
        };
        let per = |count: u64, over: u64| {
            if over == 0 {
                0.0
            } else {
                count as f64 / over as f64
            }
        };
        let mut line = format!(
            "clusters={} words={} rows={} runs={} merged_runs={} words_per_run={:.1} \
             runs_per_cluster={:.1} tiles={} tile_entries={} evict_ms={:.2}",
            self.clusters,
            self.words,
            self.rows,
            self.runs,
            self.merged_runs,
            per(self.words, self.runs),
            per(self.runs, self.clusters),
            self.tiles,
            self.tile_entries,
            ms(total(&evict)),
        );
        for step in evict {
            let _ = write!(line, " {}={:.2}", step.label(), ms(self.ns[step as usize]));
        }
        let _ = write!(line, " capture_ms={:.2}", ms(total(&capture)));
        for step in capture {
            let _ = write!(line, " {}={:.2}", step.label(), ms(self.ns[step as usize]));
        }
        line
    }
}

#[cfg(all(test, feature = "dev-tools"))]
mod tests {
    use super::*;

    // The line names every step once, eviction's before the capture's, and
    // a drain below the threshold resets without a line.
    #[test]
    fn split_line_names_every_step_and_finish_resets() {
        let mut split = EvictionSplit::default();
        let mut lap = SplitLap::start();
        lap.charge(&mut split, EvictionStep::ReleaseWords);
        split.count_finished_cluster();
        split.count_words(20_000);
        split.count_runs(1_000);
        split.count_row();
        split.count_capture(900, 4, 12);
        let line = split.line();
        assert!(line.starts_with("clusters=1 words=20000 rows=1 runs=1000 merged_runs=900"));
        assert!(line.contains("words_per_run=20.0 runs_per_cluster=1000.0 tiles=4"));
        for step in EvictionStep::ALL {
            assert_eq!(
                line.matches(&format!(" {}=", step.label())).count(),
                1,
                "{line}"
            );
        }
        assert!(line.find(" compose_waits=").unwrap() < line.find(" capture_ms=").unwrap());
        split.finish_drain();
        assert_eq!(split.words, 0);
        assert_eq!(split.ns, [0; EvictionStep::COUNT]);
    }
}
