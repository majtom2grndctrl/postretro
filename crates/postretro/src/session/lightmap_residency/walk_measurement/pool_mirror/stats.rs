//! A residency walk's pool figures: each pool's repacks, growths and peaks,
//! and the run's drains, installs and bytes.
//! See: context/lib/rendering_pipeline.md §4

use postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE;
use postretro_render_cpu::lightmap_pool::{
    DrainStep, PerPool, PlanCounts, PoolKind, PoolPlan, RepackKind,
};

use super::super::payload_hash::PayloadHash;
use super::size_changes::SizeChangeStats;

/// One pool's share of a run.
#[derive(Debug, Default, Clone)]
pub(crate) struct PoolRun {
    pub(crate) repacks: u64,
    pub(crate) repack_copies: u64,
    /// Repacks that escalated to compaction, and those that found no order.
    pub(crate) compactions: u64,
    pub(crate) compaction_rollbacks: u64,
    /// Hops into free space, and target layers built over a layer that would
    /// not empty.
    pub(crate) parks: u64,
    pub(crate) built_over: u64,
    pub(crate) compaction_copies: u64,
    /// Copy bytes of each compaction, spare hops included.
    pub(crate) compaction_copy_bytes: Vec<u64>,
    /// Copy bytes of each downward repack.
    pub(crate) downward_copy_bytes: Vec<u64>,
    /// CPU time of the model's planning on each drain that compacted, nanoseconds.
    pub(crate) compaction_plan_nanos: Vec<u64>,
    pub(crate) largest_compaction_moves: u32,
    pub(crate) growths: u64,
    pub(crate) first_layers: u32,
    /// The first generation's bytes, spare layer included.
    pub(crate) first_bytes: u64,
    pub(crate) peak_layers: u32,
    pub(crate) peak_occupied_layers: u32,
    /// The pool's latest repack was a compaction: a later drain's slice of a
    /// spread repack joins that repack's figures.
    pub(super) last_compacted: bool,
}

impl PoolRun {
    pub(super) fn record_repack(&mut self, plan: &PoolPlan, layer_bytes: u64, plan_nanos: u64) {
        // A repack counts in the drain that plans it; its copies count in
        // whichever drain records them, a spread's slices included.
        self.repacks += u64::from(plan.repack.is_some());
        self.repack_copies += plan.copies.len() as u64;
        self.compaction_rollbacks += u64::from(plan.compaction_rolled_back);
        let copied_texels: u64 = plan
            .copies
            .iter()
            .map(|copy| u64::from(copy.width) * u64::from(copy.height))
            .sum();
        let copied_bytes = copied_texels * layer_bytes / u64::from(LIGHTMAP_POOL_LAYER_EDGE).pow(2);
        match plan.repack {
            Some(RepackKind::Compaction(order)) => {
                self.compactions += 1;
                self.parks += u64::from(order.parked);
                self.built_over += u64::from(order.built_over);
                self.compaction_copies += plan.copies.len() as u64;
                self.largest_compaction_moves =
                    self.largest_compaction_moves.max(order.moved_blocks);
                self.compaction_plan_nanos.push(plan_nanos);
                self.compaction_copy_bytes.push(copied_bytes);
                self.last_compacted = true;
            }
            Some(RepackKind::Downward) => {
                self.downward_copy_bytes.push(copied_bytes);
                self.last_compacted = false;
            }
            None if !plan.copies.is_empty() => {
                let bytes = if self.last_compacted {
                    self.compaction_copies += plan.copies.len() as u64;
                    self.compaction_copy_bytes.last_mut()
                } else {
                    self.downward_copy_bytes.last_mut()
                };
                *bytes.expect("a slice follows the drain that planned its repack") += copied_bytes;
            }
            None => {}
        }
    }
}

#[derive(Debug, Default, Clone)]
pub(crate) struct PoolStats {
    pub(crate) drains: u64,
    pub(crate) submissions: u64,
    /// Pairs made sampleable: every upload, plus ready pairs already resident.
    pub(crate) installs: u64,
    pub(crate) uploads: u64,
    pub(crate) install_bytes: u64,
    pub(crate) deferred: u64,
    pub(crate) evictions: u64,
    pub(crate) refusals: u64,
    pub(crate) failed: u64,
    /// Both pools' active plus retiring bytes, spare layers included, at their
    /// peak.
    pub(crate) peak_pool_bytes: u64,
    /// Largest active-plus-retiring bytes both pools held at once after a growth.
    pub(crate) growth_transient_peak_bytes: u64,
    /// CPU time of the model's planning per submitted drain, nanoseconds.
    pub(crate) plan_nanos: Vec<u64>,
    /// Payload bytes each submitted drain uploaded.
    pub(crate) drain_install_bytes: Vec<u64>,
    /// The settled-entry preload's one drain: pairs uploaded and their bytes.
    pub(crate) preload_uploads: u64,
    pub(crate) preload_install_bytes: u64,
    pub(crate) pools: PerPool<PoolRun>,
    /// Every upload's payload and placement, the settled-entry preload's
    /// included: the identity of what a walk installed, coded or raw.
    pub(crate) payload_hash: PayloadHash,
    /// Repack chains asked for, landed and dropped, the preload's included.
    pub(crate) plans: PlanCounts,
    /// Resizes, level holds by cause, and waits for a swap.
    pub(crate) size_changes: SizeChangeStats,
    /// The play drains' frame-thread nanoseconds and units by reported
    /// drain step (`DrainStep`), over the drains in which that step took a
    /// unit: the walk's ns per unit.
    pub(crate) step_ns: [u64; DrainStep::COUNT],
    pub(crate) step_units: [u64; DrainStep::COUNT],
    /// Units each play drain that took any took, all steps together.
    pub(crate) drain_units: Vec<u64>,
    /// Target units the play drains applied, the wall-clock nanoseconds that
    /// took whatever price the controller was charged, and the most one
    /// drain applied: the measurement of the cost a unit.
    pub(crate) target_units: u64,
    pub(crate) target_apply_wall_ns: u64,
    pub(crate) largest_target_slice: u64,
    /// The settled-entry preload's target units and their wall time.
    pub(crate) preload_target_units: u64,
    pub(crate) preload_target_apply_wall_ns: u64,
    /// Pairs the drains' time budget cut, each time, and band pairs it cut.
    pub(crate) cut_pairs: u64,
    pub(crate) band_cuts: u64,
    /// Every drain's placements and cuts in drain order, the preload's
    /// first: what two runs of one walk compare (P37).
    pub(crate) drain_log: Vec<DrainPlacements>,
}

/// What one drain placed and what its time budget cut, each in the model's
/// order.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct DrainPlacements {
    pub(crate) placed: Vec<u32>,
    pub(crate) cut: Vec<u32>,
    pub(crate) band_cut: Vec<u32>,
}

/// The first drain at which two runs' logs part, with both drains; `None`
/// when they agree drain for drain.
pub(crate) fn first_parting(
    first: &[DrainPlacements],
    second: &[DrainPlacements],
) -> Option<(usize, Option<DrainPlacements>, Option<DrainPlacements>)> {
    let drains = first.len().max(second.len());
    (0..drains).find_map(|drain| {
        let (a, b) = (first.get(drain), second.get(drain));
        (a != b).then(|| (drain, a.cloned(), b.cloned()))
    })
}

impl PoolStats {
    /// Nanoseconds per unit of each reported step, `None` for a step that
    /// took none.
    pub(crate) fn ns_per_unit(&self) -> [Option<f64>; DrainStep::COUNT] {
        std::array::from_fn(|step| {
            (self.step_units[step] > 0)
                .then(|| self.step_ns[step] as f64 / self.step_units[step] as f64)
        })
    }

    /// Wall-clock nanoseconds a target unit took to apply over the play
    /// drains, weighted by units; `None` with none applied.
    pub(crate) fn target_apply_ns_per_unit(&self) -> Option<f64> {
        (self.target_units > 0)
            .then_some(self.target_apply_wall_ns as f64 / self.target_units as f64)
    }

    /// Growths of either pool.
    pub(crate) fn growths(&self) -> u64 {
        PoolKind::ALL
            .iter()
            .map(|&kind| self.pools[kind].growths)
            .sum()
    }
}
