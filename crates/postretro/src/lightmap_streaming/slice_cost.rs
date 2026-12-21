//! The controller's play slice size: the target units a play batch carries,
//! sized from the renderer's measured cost per applied unit against the
//! slice allotment, so a faster machine sends larger slices and a slower or
//! loaded one stays within lightmap's share.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool: Reset) ·
//! context/plans/in-progress/streaming-frame-bounds--lightmap-and-probes/plan.md
//! (Owner rulings, "Target slices follow the clock")

use super::TARGET_UNITS_PER_DRAIN;

/// Frame-thread nanoseconds the renderer spends applying one target unit on
/// the slower measured target: 67 ns, on this Mac (the slower target, plan.md
/// Measurements), 2026-12-20, release build, in process. Method: the
/// stress map's completed-reads walk (`content/dev/maps/stress-pool-compaction.prl`,
/// `POSTRETRO_LIGHTMAP_WALK_DRAIN_BUDGET=lifted`, its 8 walks at 256 a
/// slice) times the renderer's model applying each play drain's target
/// units on the wall clock (`DrainSteps::target_apply_wall_ns`); the figure
/// is the total time over the total units, about 11.6 million units a run.
/// Three runs read 66.6, 66.1 and 71.8 ns; this is their median, rounded.
/// Logs: `target/measure/runs/task12b/apply-cost-lifted-{1,2,3}.log`. By
/// walk the cost ran from 31 ns (lead 32 m) to 113 ns (lead 0 m), so a mix
/// of units, not one kind, is what a slice is sized against.
pub(crate) const SLOWER_TARGET_NS_PER_TARGET_UNIT: u64 = 67;

/// Frame-thread time a play slice may take to apply: what
/// [`TARGET_UNITS_PER_DRAIN`] units take on the slower measured target, the
/// count the slices started at (the slice Decision's starting point):
/// 17,152 ns. A slice carries this over the measured cost a unit.
pub(crate) const TARGET_SLICE_ALLOTMENT_NS: u64 =
    TARGET_UNITS_PER_DRAIN as u64 * SLOWER_TARGET_NS_PER_TARGET_UNIT;

/// Units an outcome must have applied for its time to price a unit, unless
/// it applied a whole slice: a smaller batch's time is mostly the apply's
/// fixed cost and the clock's granularity, which would overstate the cost a
/// unit.
const MIN_SAMPLE_UNITS: usize = 16;

/// The cost a unit falls by on a cheaper sample: an eighth of the gap.
const FALL_DIVISOR: u64 = 8;

/// The estimate rises at most this many times over on one dearer sample.
const RISE_FACTOR: u64 = 2;

/// The renderer's cost a target unit, as the controller estimates it from
/// each outcome's applied units and time.
///
/// The estimator: the first sample sets it; a dearer sample raises it at
/// once, to at most twice the estimate; a cheaper one lowers it by an eighth
/// of the gap. The wall clock a unit's cost is read on is noisy in one
/// direction: preemption, a cache miss or a busy core stretch a reading,
/// and nothing shortens one. Rising fast keeps a slower or loaded machine
/// within its share within a drain or two of the change. Capping a rise at
/// twice keeps one preempted reading from collapsing every slice to a unit
/// for the many drains a slow fall takes to recover; a real slowdown still
/// arrives in a few doublings. Falling slowly keeps one quick reading from
/// sizing a slice the next ordinary one overruns. Readings of a few units,
/// or of no measurable time, price nothing (see [`MIN_SAMPLE_UNITS`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SliceCost {
    /// Picoseconds a unit; `None` before the first sample.
    ps_per_unit: Option<u64>,
}

impl SliceCost {
    /// An outcome applied `units` in `ns`, of a batch built at `slice` units.
    pub(super) fn observe(&mut self, units: usize, ns: u64, slice: usize) {
        if units == 0 || ns == 0 || units < MIN_SAMPLE_UNITS.min(slice) {
            return;
        }
        let sample = (ns.saturating_mul(1_000) / units as u64).max(1);
        self.ps_per_unit = Some(match self.ps_per_unit {
            None => sample,
            Some(cost) if sample > cost => sample.min(cost.saturating_mul(RISE_FACTOR)),
            Some(cost) => cost - (cost - sample) / FALL_DIVISOR,
        });
    }

    /// The target units a play slice carries: the allotment over the cost a
    /// unit, at least one so slices always progress, and
    /// [`TARGET_UNITS_PER_DRAIN`] until a cost is measured.
    pub(super) fn slice_size(&self) -> usize {
        let Some(cost) = self.ps_per_unit else {
            return TARGET_UNITS_PER_DRAIN;
        };
        let units = TARGET_SLICE_ALLOTMENT_NS.saturating_mul(1_000) / cost;
        usize::try_from(units).unwrap_or(usize::MAX).max(1)
    }

    /// The estimated cost a unit, in picoseconds.
    #[cfg(test)]
    pub(super) fn ps_per_unit(&self) -> Option<u64> {
        self.ps_per_unit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Picoseconds a unit at the slower target's measured cost.
    const MEASURED_PS: u64 = SLOWER_TARGET_NS_PER_TARGET_UNIT * 1_000;

    fn at(units: usize, ps_per_unit: u64) -> u64 {
        units as u64 * ps_per_unit / 1_000
    }

    // Before any measurement a slice carries the starting count; at the
    // slower target's measured cost it carries the same.
    #[test]
    fn a_slice_starts_at_256_and_the_slower_targets_cost_keeps_it_there() {
        let mut cost = SliceCost::default();
        assert_eq!(cost.slice_size(), TARGET_UNITS_PER_DRAIN);
        cost.observe(256, at(256, MEASURED_PS), 256);
        assert_eq!(cost.ps_per_unit(), Some(MEASURED_PS));
        assert_eq!(cost.slice_size(), TARGET_UNITS_PER_DRAIN);
    }

    // A slower cost gives smaller slices, a faster one larger; a cost past
    // the whole allotment still sends one unit.
    #[test]
    fn a_slower_cost_sizes_smaller_slices_and_a_faster_one_larger() {
        let size_at = |ps| {
            let mut cost = SliceCost::default();
            cost.observe(64, at(64, ps), 256);
            cost.slice_size()
        };
        assert_eq!(size_at(MEASURED_PS * 2), TARGET_UNITS_PER_DRAIN / 2);
        assert_eq!(size_at(MEASURED_PS / 2), TARGET_UNITS_PER_DRAIN * 2);
        assert!(size_at(MEASURED_PS * 3) < size_at(MEASURED_PS * 2));
        assert_eq!(size_at(MEASURED_PS * 1_000), 1, "a slice always progresses");
    }

    // A dearer reading raises the cost at once, at most twice over; a
    // cheaper one lowers it an eighth of the gap.
    #[test]
    fn the_cost_rises_fast_to_at_most_twice_and_falls_an_eighth_of_the_gap() {
        let mut cost = SliceCost::default();
        cost.observe(100, at(100, 8_000), 256);
        cost.observe(100, at(100, 12_000), 256);
        assert_eq!(cost.ps_per_unit(), Some(12_000), "rises to the reading");
        cost.observe(100, at(100, 1_000_000), 256);
        assert_eq!(cost.ps_per_unit(), Some(24_000), "one preempted reading");
        cost.observe(100, at(100, 8_000), 256);
        assert_eq!(cost.ps_per_unit(), Some(22_000));
    }

    // A reading of a few units, of no time, or of none prices nothing; a
    // whole slice of a few units does.
    #[test]
    fn small_empty_and_zero_time_readings_price_nothing_but_a_whole_small_slice_does() {
        let mut cost = SliceCost::default();
        cost.observe(3, 900, 256);
        cost.observe(0, 0, 256);
        cost.observe(64, 0, 256);
        assert_eq!(cost.ps_per_unit(), None);
        cost.observe(3, 900, 3);
        assert_eq!(cost.ps_per_unit(), Some(300_000));
    }
}
