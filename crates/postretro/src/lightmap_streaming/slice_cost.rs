//! The controller's play slice size: the target units a play batch carries,
//! sized from the renderer's measured cost per applied unit against the
//! slice allotment, so a faster machine sends larger slices and a slower or
//! loaded one stays within lightmap's share.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool: Reset) ·
//! context/plans/in-progress/streaming-frame-bounds--lightmap-and-probes/plan.md
//! (Owner rulings, "Target slices follow the clock")

use super::TARGET_UNITS_PER_DRAIN;

/// Frame-thread nanoseconds a target unit is taken to cost before one is
/// measured: about the dearest an ordinary teleport's units read on the
/// slower measured target, 0.5 to 1 µs each in a burst after a quiet stretch
/// (the showcase burst, in the engine). A small slice has read 1.5 µs. Warm units cost far less, about
/// 0.1 µs on the stress map, and the estimate falls to what it reads.
/// Readings: context/plans/in-progress/streaming-frame-bounds--lightmap-and-probes/plan.md
/// (Checkpoint 3: the fixed-work spike and the slice allotment).
pub(crate) const STARTING_NS_PER_TARGET_UNIT: u64 = 1_000;

/// Frame-thread time a play slice may take to apply, 0.256 ms: what
/// [`TARGET_UNITS_PER_DRAIN`] units take at the starting cost, drawn from
/// lightmap's measured CPU slack (owner ruling, checkpoint 3). A slice
/// carries this over the estimated cost a unit. The renderer applies every
/// unit it is sent, so this sizes a slice and does not cut one short: units
/// dearer than the estimate overrun it by their ratio. A backlog that fills
/// every slice halves the overrun each drain as the estimate doubles, so one
/// turning cold after a warm 0.1 µs overruns for up to four.
pub(crate) const TARGET_SLICE_ALLOTMENT_NS: u64 =
    TARGET_UNITS_PER_DRAIN as u64 * STARTING_NS_PER_TARGET_UNIT;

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
/// The estimator: it starts at [`STARTING_NS_PER_TARGET_UNIT`], so a
/// slice carries [`TARGET_UNITS_PER_DRAIN`] until a cost is measured. A
/// dearer sample raises it at once, to at most twice the estimate; a cheaper
/// one lowers it by an eighth of the gap. The first sample is no exception:
/// it is usually the level entry's settling reset, read as the level
/// settles, and one slow reading taken whole would shrink slices for the
/// many drains a fall takes. The wall clock a unit's cost is read on is noisy in one
/// direction: preemption, a cache miss or a busy core stretch a reading,
/// and nothing shortens one. Rising fast brings a slower or loaded machine
/// back within the allotment in a few drains, one for each doubling of its
/// cost. Capping a rise at
/// twice keeps one preempted reading from collapsing every slice to a unit
/// for the many drains a slow fall takes to recover; a real slowdown still
/// arrives in a few doublings. Falling slowly keeps one quick reading from
/// sizing a slice the next ordinary one overruns. Readings of a few units,
/// or of no measurable time, price nothing (see [`MIN_SAMPLE_UNITS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SliceCost {
    /// Picoseconds a unit, never zero.
    ps_per_unit: u64,
}

impl Default for SliceCost {
    fn default() -> Self {
        Self {
            ps_per_unit: STARTING_NS_PER_TARGET_UNIT * 1_000,
        }
    }
}

impl SliceCost {
    /// An outcome applied `units` in `ns`, of a batch built at `slice` units.
    pub(super) fn observe(&mut self, units: usize, ns: u64, slice: usize) {
        if units == 0 || ns == 0 || units < MIN_SAMPLE_UNITS.min(slice) {
            return;
        }
        let sample = (ns.saturating_mul(1_000) / units as u64).max(1);
        let cost = self.ps_per_unit;
        self.ps_per_unit = match sample > cost {
            true => sample.min(cost.saturating_mul(RISE_FACTOR)),
            false => cost - (cost - sample) / FALL_DIVISOR,
        };
    }

    /// The target units a play slice carries: the allotment over the cost a
    /// unit, at least one so slices always progress.
    pub(super) fn slice_size(&self) -> usize {
        let units = TARGET_SLICE_ALLOTMENT_NS.saturating_mul(1_000) / self.ps_per_unit;
        usize::try_from(units).unwrap_or(usize::MAX).max(1)
    }

    /// The estimated cost a unit, in picoseconds.
    #[cfg(test)]
    pub(super) fn ps_per_unit(&self) -> u64 {
        self.ps_per_unit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Picoseconds a unit at the starting cost.
    const STARTING_PS: u64 = STARTING_NS_PER_TARGET_UNIT * 1_000;

    fn at(units: usize, ps_per_unit: u64) -> u64 {
        units as u64 * ps_per_unit / 1_000
    }

    /// An estimator that has read `ps_per_unit` long enough to settle on it.
    fn settled_at(ps_per_unit: u64) -> SliceCost {
        let mut cost = SliceCost::default();
        for _ in 0..64 {
            cost.observe(64, at(64, ps_per_unit), 256);
        }
        cost
    }

    // Before any measurement the estimate is the starting cost, so a
    // slice carries the starting count; that cost measured keeps it there.
    #[test]
    fn a_slice_starts_at_256_and_the_starting_cost_measured_keeps_it_there() {
        let mut cost = SliceCost::default();
        assert_eq!(cost.ps_per_unit(), STARTING_PS);
        assert_eq!(cost.slice_size(), TARGET_UNITS_PER_DRAIN);
        cost.observe(256, at(256, STARTING_PS), 256);
        assert_eq!(cost.ps_per_unit(), STARTING_PS);
        assert_eq!(cost.slice_size(), TARGET_UNITS_PER_DRAIN);
    }

    // A slower cost gives smaller slices, a faster one larger; a cost past
    // the whole allotment still sends one unit.
    #[test]
    fn a_slower_cost_sizes_smaller_slices_and_a_faster_one_larger() {
        let size_at = |ps| settled_at(ps).slice_size();
        assert_eq!(size_at(STARTING_PS * 2), TARGET_UNITS_PER_DRAIN / 2);
        // A fall stops within an eighth's rounding of the reading.
        let faster = size_at(STARTING_PS / 2);
        assert!(
            (TARGET_UNITS_PER_DRAIN * 2 - 1..=TARGET_UNITS_PER_DRAIN * 2).contains(&faster),
            "{faster}"
        );
        assert!(size_at(STARTING_PS * 3) < size_at(STARTING_PS * 2));
        assert_eq!(size_at(STARTING_PS * 1_000), 1, "a slice always progresses");
    }

    // The first reading follows the same rules as every later one: a slow
    // one, such as a level entry's settling reset, raises the estimate at
    // most twice over, and a quick one lowers it an eighth of the gap.
    #[test]
    fn the_first_reading_rises_at_most_twice_and_falls_an_eighth_of_the_gap() {
        let mut slow = SliceCost::default();
        slow.observe(256, at(256, STARTING_PS * 1_000), 256);
        assert_eq!(slow.ps_per_unit(), STARTING_PS * 2);
        assert_eq!(slow.slice_size(), TARGET_UNITS_PER_DRAIN / 2);
        let mut quick = SliceCost::default();
        quick.observe(256, at(256, 3_000), 256);
        assert_eq!(quick.ps_per_unit(), STARTING_PS - (STARTING_PS - 3_000) / 8);
    }

    // A dearer reading raises the cost at once, at most twice over; a
    // cheaper one lowers it an eighth of the gap.
    #[test]
    fn the_cost_rises_fast_to_at_most_twice_and_falls_an_eighth_of_the_gap() {
        let mut cost = SliceCost::default();
        cost.observe(100, at(100, 1_500_000), 256);
        assert_eq!(cost.ps_per_unit(), 1_500_000, "rises to the reading");
        cost.observe(100, at(100, 15_000_000), 256);
        assert_eq!(cost.ps_per_unit(), 3_000_000, "one preempted reading");
        cost.observe(100, at(100, 1_000_000), 256);
        assert_eq!(cost.ps_per_unit(), 2_750_000);
    }

    // A reading of a few units, of no time, or of none prices nothing; a
    // whole slice of a few units does.
    #[test]
    fn small_empty_and_zero_time_readings_price_nothing_but_a_whole_small_slice_does() {
        let mut cost = SliceCost::default();
        cost.observe(3, 900, 256);
        cost.observe(0, 0, 256);
        cost.observe(64, 0, 256);
        assert_eq!(cost.ps_per_unit(), STARTING_PS);
        cost.observe(3, 9_000, 3);
        assert_eq!(cost.ps_per_unit(), STARTING_PS * 2, "3 µs a unit, capped");
    }
}
