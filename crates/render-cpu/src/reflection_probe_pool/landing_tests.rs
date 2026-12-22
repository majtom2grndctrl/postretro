//! Slots given at placement and entries written at landing: what each order
//! of landings, evictions and reuse leaves in the map and the rows.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency; Streaming frame bounds)

use super::tests::Gpu;
use super::*;

/// A pool whose batches land apart from their placement, with what the GPU
/// holds checked after every write that lands.
struct Streamed {
    slots: ProbeSlotMap,
    gpu: Gpu,
}

impl Streamed {
    fn new(probes: usize, slots: usize) -> Self {
        Self {
            slots: ProbeSlotMap::new(probes, slots),
            gpu: Gpu::new(probes, slots),
        }
    }

    fn write(&mut self, write: ProbePoolWrite) {
        self.gpu.apply(write);
        if let Err(error) = self.gpu.consistent() {
            panic!("after {write:?}: {error}");
        }
    }

    fn land_evictions(&mut self, batch: &ProbePlacements) {
        for &eviction in &batch.evictions {
            for write in self.slots.land_eviction(eviction) {
                self.write(write);
            }
        }
    }

    /// Land `batch`'s tiles and rows, then its entries at `scene_time`; the
    /// probes an entry was written for.
    fn land_installs(&mut self, batch: &ProbePlacements, scene_time: f32) -> Vec<u32> {
        for &ProbePlacement { probe, slot, .. } in &batch.placed {
            self.write(ProbePoolWrite::Tiles { probe, slot });
            self.write(ProbePoolWrite::Row { probe, slot });
        }
        let mode = ProbeInstallMode::Play { scene_time };
        let mut shown = Vec::new();
        for &placement in &batch.placed {
            if let Some(write) = self.slots.land_placement(placement, mode) {
                self.write(write);
                shown.push(placement.probe);
            }
        }
        shown
    }
}

// A placement takes its slot at once and changes no entry: its probe is
// resident, and its fade starts, from its landing.
#[test]
fn a_placement_takes_its_slot_at_once_and_its_entry_only_where_it_lands() {
    let mut pool = Streamed::new(4, 2);
    let first = pool.slots.place(&[], &[3, 1]);
    assert_eq!(first.placed.len(), 2);
    assert_eq!(pool.slots.holder(0), Some(3));
    assert_eq!(pool.slots.given_slot(1), Some(1));
    assert_eq!((pool.slots.slot_of(3), pool.slots.resident()), (None, 0));
    assert_eq!(pool.slots.place(&[], &[0]).refused, [0], "both are given");
    assert!(
        pool.slots.place(&[], &[3]).placed.is_empty(),
        "a probe with a slot takes no other"
    );

    assert_eq!(pool.land_installs(&first, 2.5), [3, 1]);
    assert_eq!((pool.slots.slot_of(3), pool.slots.resident()), (Some(0), 2));
    assert_eq!(pool.slots.entries()[3].installed, 2.5);
    assert_eq!(pool.gpu.map, pool.slots.entries());
}

// AC 31 and 36 (P15, P28): a probe evicted while its batch is out gets no
// entry, whether the eviction is placed before that batch lands or in the
// drain that lands it, and with or without another install into the slot.
// Once everything has landed, an unheld slot reads free and a reused one
// holds its new probe's row.
#[test]
fn a_probe_evicted_before_its_batch_lands_gets_no_entry() {
    for reuse in [false, true] {
        let mut pool = Streamed::new(3, 1);
        let first = pool.slots.place(&[], &[0]);
        let later: &[u32] = if reuse { &[2] } else { &[] };
        let second = pool.slots.place(&[0], later);
        assert!(pool.land_installs(&first, 1.0).is_empty(), "reuse {reuse}");
        assert_eq!(pool.gpu.map[0], ProbeSlotEntry::NON_RESIDENT);
        pool.land_evictions(&second);
        assert_eq!(pool.gpu.rows[0], None, "freed behind its batch");
        assert_eq!(pool.land_installs(&second, 2.0), later);
        assert_eq!(pool.gpu.rows[0], later.first().copied(), "reuse {reuse}");
        assert_eq!(pool.gpu.map, pool.slots.entries());
        assert_eq!(pool.slots.resident(), later.len());
    }
}

// The other order (P28): the batch lands and its entry is written, then the
// eviction is placed, all in one drain. The clear lands after the entry, so
// nothing is left either way.
#[test]
fn a_probe_evicted_after_its_batch_lands_in_one_drain_is_cleared() {
    let mut pool = Streamed::new(2, 1);
    let first = pool.slots.place(&[], &[0]);
    assert_eq!(pool.land_installs(&first, 1.0), [0]);
    let evicted = pool.slots.place(&[0], &[1]);
    assert_eq!(pool.slots.resident(), 0, "its slot is given away");
    assert_eq!(
        pool.slots.slot_of(0),
        Some(0),
        "still drawn, from its own tiles, until the clear lands"
    );
    pool.land_evictions(&evicted);
    assert_eq!(pool.gpu.map[0], ProbeSlotEntry::NON_RESIDENT);
    assert_eq!(pool.gpu.rows[0], None);
    assert_eq!(pool.land_installs(&evicted, 2.0), [1]);
    assert_eq!(pool.gpu.map, pool.slots.entries());
}

// AC 37 (P34): a probe placed, evicted and placed again before the first
// batch lands, into the same slot or another: the first landing writes no
// entry, though the probe holds that very slot again, and the later one
// writes the only entry, on its own clock.
#[test]
fn a_probe_placed_twice_is_shown_by_its_later_placement_alone() {
    for same_slot in [true, false] {
        let mut pool = Streamed::new(3, 2);
        let first = pool.slots.place(&[], &[0]);
        let evicted = pool.slots.place(&[0], &[]);
        let again: &[u32] = if same_slot { &[0] } else { &[1, 0] };
        let second = pool.slots.place(&[], again);
        assert_eq!(
            pool.slots.given_slot(0),
            Some(u32::from(!same_slot)),
            "same slot {same_slot}"
        );
        assert!(pool.land_installs(&first, 1.0).is_empty());
        pool.land_evictions(&evicted);
        assert_eq!(pool.slots.slot_of(0), None);
        assert_eq!(pool.land_installs(&second, 3.0), again);
        assert_eq!(pool.slots.entries()[0].installed, 3.0);
        assert_eq!(pool.gpu.map, pool.slots.entries());
    }
}

// A streamed batch placed and landed at once leaves what `plan` leaves: the
// all-resident load and the stream are one model.
#[test]
fn placing_and_landing_at_once_is_a_plan() {
    let mode = ProbeInstallMode::Play { scene_time: 4.0 };
    let mut planned = ProbeSlotMap::new(5, 3);
    let mut streamed = Streamed::new(5, 3);
    for (evict, install) in [
        (&[][..], &[4u32, 0, 2][..]),
        (&[0][..], &[1, 3][..]),
        (&[4, 1][..], &[0][..]),
    ] {
        let batch = planned.plan(evict, install, mode);
        let placed = streamed.slots.place(evict, install);
        assert_eq!(placed.refused, batch.refused);
        streamed.land_evictions(&placed);
        streamed.land_installs(&placed, 4.0);
        assert_eq!(streamed.slots, planned);
    }
}
