//! Placement's frame-thread CPU split into its loops, totalled over a drain
//! and logged once when the drain placed for long or undid a placement: a
//! measurement aid. The line is written off the frame thread
//! (`split_log.rs`). The drain meter runs the clock: it is live only while
//! `install_placement` is the meter's running phase, so the steps sum to
//! that phase's time however a placement interleaves with victims, growth
//! and sends, and wherever a limit stops it. In a build without `dev-tools`
//! the split is empty and reads no clock.
//! See: context/lib/rendering_pipeline.md §12 (CPU Stage Timing)

#[cfg(feature = "dev-tools")]
use std::time::Instant;

/// One stretch of the drain's `install_placement` phase. A step runs from
/// its mark to the next, and a mark sits around a whole loop or call, so
/// the clock adds nothing per patch, run or node; a sparse row is two marks,
/// its loop already reading the budget's clock per row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum PlacementStep {
    /// A placement opened: the empty-cluster path, the isolated atlases
    /// checked, the open placement built.
    Begin,
    /// Sparse row headers read (`place_row_headers`).
    RowHeaders,
    /// The patches walked once for their runs, nodes and closure bases
    /// (`place_walk`).
    Walk,
    /// The survey's demand built and checked against the pools, and the
    /// victim walk's own checks; the victims' evictions, captures and sends
    /// and any growth are their own phases.
    Fit,
    /// Each node referenced and allocated (`place_node_refs`).
    NodeRefs,
    /// The closure checked in prefix order (`place_closure_order`).
    ClosureOrder,
    /// Each run of probe words referenced and, where first, written
    /// (`place_writes`).
    Writes,
    /// The first-written probes' affinity rows counted, then each row's
    /// dirty sets and row references.
    PatchRows,
    /// Each sparse row's reference and allocation (`allocate_sparse_row`),
    /// with its header copied out.
    SparseAllocate,
    /// Each allocated sparse row checked (`validate_planned_row`).
    SparseValidate,
    /// The whole placement's checks (`finish_placement_checks`).
    Finish,
    /// The staged placement committed: its compose words captured and the
    /// cluster installed. Its mover cells are payload packing.
    Commit,
    /// A placement undone: abandoned, or rolled back to the fit at its end;
    /// either resumes across drains under the placement limit. Charged
    /// wherever the undo runs, `install_placement` running for it.
    Undo,
    /// The rest: each ready cluster's admission checks, the outcome's
    /// bookkeeping and pool high-water after each, and the pass's tail.
    #[default]
    Other,
}

#[cfg(feature = "dev-tools")]
impl PlacementStep {
    const COUNT: usize = 14;
    const ALL: [Self; Self::COUNT] = [
        Self::Begin,
        Self::RowHeaders,
        Self::Walk,
        Self::Fit,
        Self::NodeRefs,
        Self::ClosureOrder,
        Self::Writes,
        Self::PatchRows,
        Self::SparseAllocate,
        Self::SparseValidate,
        Self::Finish,
        Self::Commit,
        Self::Undo,
        Self::Other,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Begin => "begin",
            Self::RowHeaders => "row_headers",
            Self::Walk => "walk",
            Self::Fit => "fit",
            Self::NodeRefs => "node_refs",
            Self::ClosureOrder => "closure_order",
            Self::Writes => "writes",
            Self::PatchRows => "patch_rows",
            Self::SparseAllocate => "sparse_allocate",
            Self::SparseValidate => "sparse_validate",
            Self::Finish => "finish",
            Self::Commit => "commit",
            Self::Undo => "undo",
            Self::Other => "other",
        }
    }
}

/// A drain whose placement ran longer than this logs its split: about half
/// the drain's shared 0.6 ms budget (`drain_limits.rs`).
#[cfg(feature = "dev-tools")]
const LOG_NS: u64 = 300_000;

/// One drain's placement totals: time per step and what the work was made
/// of. Each count is the drain's own share of a placement that resumes
/// across drains.
#[derive(Debug, Default)]
pub(super) struct PlacementSplit {
    /// When the running step's stretch began; `None` while
    /// `install_placement` is not the meter's running phase.
    #[cfg(feature = "dev-tools")]
    at: Option<Instant>,
    #[cfg(feature = "dev-tools")]
    step: PlacementStep,
    #[cfg(feature = "dev-tools")]
    ns: [u64; PlacementStep::COUNT],
    /// Clusters whose placement completed, and their decoded payload bytes.
    #[cfg(feature = "dev-tools")]
    placed: u64,
    #[cfg(feature = "dev-tools")]
    payload_bytes: u64,
    /// Probe patches written.
    #[cfg(feature = "dev-tools")]
    patches: u64,
    /// Runs among them: consecutive dense indices and node-local ranks of
    /// one node and closure base (`PatchRun`). A run crossing drains counts
    /// in the drain it began.
    #[cfg(feature = "dev-tools")]
    patch_runs: u64,
    /// Distinct affinity rows the first-written probes fall in.
    #[cfg(feature = "dev-tools")]
    affinity_rows: u64,
    /// Sparse rows referenced or allocated, and their entries.
    #[cfg(feature = "dev-tools")]
    sparse_rows: u64,
    #[cfg(feature = "dev-tools")]
    entries: u64,
    /// Nodes referenced.
    #[cfg(feature = "dev-tools")]
    nodes: u64,
    /// Open placements undone: their cluster left the targets or the
    /// hand-off, or a check refused them.
    #[cfg(feature = "dev-tools")]
    abandons: u64,
    /// Undo records taken (`roll_back_within`): a node, a run of probe
    /// words or a sparse row each, an abandoned placement's or a restart's.
    #[cfg(feature = "dev-tools")]
    undo_records: u64,
}

impl PlacementSplit {
    /// Charge the running stretch to the running step, then run `step`.
    /// Outside `install_placement` it only names the step a resume runs.
    pub(super) fn step(&mut self, step: PlacementStep) {
        #[cfg(feature = "dev-tools")]
        {
            if self.at.is_some() {
                self.charge(Instant::now());
            }
            self.step = step;
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = step;
    }

    /// `install_placement` became the meter's running phase at `now` (the
    /// meter's own read when it is timed, so both clocks share the edge).
    #[cfg(feature = "dev-tools")]
    pub(super) fn resume(&mut self, now: Option<Instant>) {
        if self.at.is_none() {
            self.at = Some(now.unwrap_or_else(Instant::now));
        }
    }

    /// `install_placement` stopped being the meter's running phase at `now`.
    #[cfg(feature = "dev-tools")]
    pub(super) fn pause(&mut self, now: Option<Instant>) {
        if self.at.is_some() {
            self.charge(now.unwrap_or_else(Instant::now));
            self.at = None;
        }
    }

    #[cfg(feature = "dev-tools")]
    fn charge(&mut self, now: Instant) {
        if let Some(at) = self.at {
            let ns =
                u64::try_from(now.saturating_duration_since(at).as_nanos()).unwrap_or(u64::MAX);
            let total = &mut self.ns[self.step as usize];
            *total = total.saturating_add(ns);
            self.at = Some(now);
        }
    }

    /// A placement completed: `payload_bytes` decoded bytes placed.
    pub(super) fn count_placed(&mut self, payload_bytes: usize) {
        #[cfg(feature = "dev-tools")]
        {
            self.placed += 1;
            self.payload_bytes += payload_bytes as u64;
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = payload_bytes;
    }

    /// `patches` probe patches written, the first of a run when
    /// `starts_run`.
    pub(super) fn count_patch_piece(&mut self, patches: u32, starts_run: bool) {
        #[cfg(feature = "dev-tools")]
        {
            self.patches += u64::from(patches);
            self.patch_runs += u64::from(starts_run);
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = (patches, starts_run);
    }

    pub(super) fn count_affinity_rows(&mut self, rows: usize) {
        #[cfg(feature = "dev-tools")]
        {
            self.affinity_rows += rows as u64;
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = rows;
    }

    pub(super) fn count_sparse_row(&mut self, entries: u32) {
        #[cfg(feature = "dev-tools")]
        {
            self.sparse_rows += 1;
            self.entries += u64::from(entries);
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = entries;
    }

    pub(super) fn count_node(&mut self) {
        #[cfg(feature = "dev-tools")]
        {
            self.nodes += 1;
        }
    }

    /// An open placement was undone.
    pub(super) fn count_abandon(&mut self) {
        #[cfg(feature = "dev-tools")]
        {
            self.abandons += 1;
        }
    }

    /// `records` undo records taken.
    pub(super) fn count_undo_records(&mut self, records: u64) {
        #[cfg(feature = "dev-tools")]
        {
            self.undo_records += records;
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = records;
    }

    /// Placement time so far this drain, every step summed.
    #[cfg(all(test, feature = "dev-tools"))]
    pub(super) fn total_ns(&self) -> u64 {
        self.ns.iter().sum()
    }

    /// Each step's time so far this drain, by label.
    #[cfg(all(test, feature = "dev-tools"))]
    pub(super) fn step_totals(&self) -> Vec<(&'static str, u64)> {
        PlacementStep::ALL
            .iter()
            .map(|&step| (step.label(), self.ns[step as usize]))
            .collect()
    }

    /// Placements undone and undo records taken so far this drain.
    #[cfg(all(test, feature = "dev-tools"))]
    pub(super) fn undo_totals(&self) -> (u64, u64) {
        (self.abandons, self.undo_records)
    }

    /// Patches and patch runs so far this drain.
    #[cfg(all(test, feature = "dev-tools"))]
    pub(super) fn patch_totals(&self) -> (u64, u64) {
        (self.patches, self.patch_runs)
    }

    /// A drain ended, `open` when a placement stays open: log its split if
    /// it placed for long or undid a placement, then start over. The step and the clock carry
    /// over.
    pub(super) fn finish_drain(&mut self, open: bool) {
        #[cfg(feature = "dev-tools")]
        {
            if self.ns.iter().sum::<u64>() > LOG_NS || self.abandons > 0 {
                super::split_log::info(
                    module_path!(),
                    format!("[SH placement split] {}", self.line(open)),
                );
            }
            *self = Self {
                at: self.at,
                step: self.step,
                ..Self::default()
            };
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = open;
    }

    #[cfg(feature = "dev-tools")]
    fn line(&self, open: bool) -> String {
        use std::fmt::Write;
        let ms = |ns: u64| ns as f64 / 1e6;
        let per = |count: u64, over: u64| {
            if over == 0 {
                0.0
            } else {
                count as f64 / over as f64
            }
        };
        let mut line = format!(
            "placed={} open={} payload_bytes={} patch_records={} patch_runs={} \
             patches_per_run={:.1} affinity_rows={} sparse_rows={} entries={} nodes={} \
             abandons={} undo_records={} place_ms={:.3}",
            self.placed,
            u8::from(open),
            self.payload_bytes,
            self.patches,
            self.patch_runs,
            per(self.patches, self.patch_runs),
            self.affinity_rows,
            self.sparse_rows,
            self.entries,
            self.nodes,
            self.abandons,
            self.undo_records,
            ms(self.ns.iter().sum()),
        );
        for step in PlacementStep::ALL {
            let _ = write!(line, " {}={:.3}", step.label(), ms(self.ns[step as usize]));
        }
        line
    }
}

#[cfg(all(test, feature = "dev-tools"))]
mod tests {
    use super::*;

    // Outside `install_placement` a mark charges nothing; inside, each
    // stretch goes to the step running it, a pause ends the last one, and
    // patches and runs count by the piece.
    #[test]
    fn steps_charge_only_while_resumed_and_runs_break_on_any_change() {
        let mut split = PlacementSplit::default();
        split.step(PlacementStep::Writes);
        std::thread::sleep(std::time::Duration::from_millis(1));
        assert_eq!(split.total_ns(), 0, "paused: nothing charged");
        split.resume(None);
        std::thread::sleep(std::time::Duration::from_millis(1));
        split.step(PlacementStep::PatchRows);
        split.pause(None);
        split.pause(None);
        assert!(split.ns[PlacementStep::Writes as usize] >= 1_000_000);
        assert_eq!(split.total_ns(), split.ns.iter().sum::<u64>());

        for (patches, starts_run) in [(3, true), (1, true), (1, false), (1, true)] {
            split.count_patch_piece(patches, starts_run);
        }
        assert_eq!(split.patch_totals(), (6, 3));
        split.count_placed(1_000);
        split.count_sparse_row(7);
        split.count_node();
        split.count_abandon();
        split.count_undo_records(5);
        let line = split.line(true);
        assert!(
            line.starts_with(
                "placed=1 open=1 payload_bytes=1000 patch_records=6 patch_runs=3 \
             patches_per_run=2.0 affinity_rows=0 sparse_rows=1 entries=7 nodes=1 \
             abandons=1 undo_records=5 place_ms="
            ),
            "{line}"
        );
        for step in PlacementStep::ALL {
            assert_eq!(
                line.matches(&format!(" {}=", step.label())).count(),
                1,
                "{line}"
            );
        }
        split.finish_drain(false);
        assert_eq!(split.total_ns(), 0);
        assert_eq!(split.patch_totals(), (0, 0));
        // A run resuming across drains counts in the drain it began.
        split.count_patch_piece(2, false);
        assert_eq!(split.patch_totals(), (2, 0));
    }
}
