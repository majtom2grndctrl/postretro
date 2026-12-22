//! Drain plans against the slot map: install ordering, hysteresis, capacity
//! victims and refusal.

use log::Level;
use postretro_render_cpu::fluid_surface::reflection::FLUID_REFLECTION_NO_PROBE;
use postretro_render_cpu::reflection_probe_pool::{
    ProbeInstallMode, ProbePoolWrite, ProbeSlotEntry, ProbeSlotMap, probe_install_fade,
    resolve_probe_slot,
};
use postretro_test_log_capture::LogCapture;

use super::demand::ProbeTier;
use super::test_fixtures::*;

// Two probes installed in one drain both resolve, each to its own
// slot.
#[test]
fn two_probes_installed_in_one_drain_both_resolve() {
    let fixture = Fixture::new(2, vec![water(&[0]), water(&[0])]);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    let mut pools = Pools::new(&controller, 2);
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    let plan = pools.drain(&mut controller, WATER, &[1, 0]);
    assert_eq!(plan.install, [0, 1]);
    let map = pools.maps.water.entries();
    let slots = [resolve_probe_slot(map, 0), resolve_probe_slot(map, 1)];
    assert!(slots.iter().all(|&slot| slot != FLUID_REFLECTION_NO_PROBE));
    assert_ne!(slots[0], slots[1]);
    assert_eq!(pools.maps.water.holder(slots[1]), Some(1));
}

// A probe that enters and leaves demand before its drain installs
// nothing: it stays non-resident, takes no slot and sets no map entry.
#[test]
fn s2_a_probe_that_enters_and_leaves_demand_before_its_drain_installs_nothing() {
    let fixture = Fixture::new(2, vec![water(&[0]), water(&[1])]);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    let mut map = ProbeSlotMap::new(2, controller.tables().slots(WATER));
    step(&mut controller, &set, &view(0, &[0, 1]), 0.0);
    assert_eq!(controller.wanted(WATER).collect::<Vec<_>>(), [0, 1]);
    // Its read is in flight when cell 1 leaves the view.
    step(&mut controller, &set, &view(0, &[0]), 0.1);
    let plan = controller.plan_drain(WATER, &[0, 1]);
    assert_eq!(
        (plan.install.as_slice(), plan.dropped.as_slice()),
        (&[0][..], &[1][..])
    );
    let batch = map.plan(&plan.evict, &plan.install, ProbeInstallMode::Settled);
    assert!(!batch.writes.iter().any(|write| matches!(
        write,
        ProbePoolWrite::Tiles { probe: 1, .. } | ProbePoolWrite::SetEntry { probe: 1, .. }
    )));
    assert_eq!(map.entries()[1], ProbeSlotEntry::NON_RESIDENT);
    assert!(!controller.is_planned(WATER, 1));
    assert_eq!(map.resident(), 1, "one slot of two still free");
}

/// What a reader can see after each write of a batch: which probe's tiles
/// each slot holds and which slot each map entry names.
struct GpuModel {
    slot_tiles: Vec<Option<u32>>,
    entries: Vec<Option<u32>>,
}

impl GpuModel {
    /// Applies `writes` in order, checking after every one that no entry
    /// names a slot holding another probe's tiles.
    fn apply(&mut self, writes: &[ProbePoolWrite]) {
        for (index, write) in writes.iter().enumerate() {
            match *write {
                ProbePoolWrite::ClearEntry { probe } => self.entries[probe as usize] = None,
                ProbePoolWrite::FreeRow { .. } | ProbePoolWrite::Row { .. } => {}
                ProbePoolWrite::Tiles { probe, slot } => {
                    self.slot_tiles[slot as usize] = Some(probe)
                }
                ProbePoolWrite::SetEntry { probe, entry } => {
                    self.entries[probe as usize] = Some(entry.slot & !(1 << 31))
                }
            }
            for (probe, entry) in self.entries.iter().enumerate() {
                if let Some(slot) = entry {
                    assert_eq!(
                        self.slot_tiles[*slot as usize],
                        Some(probe as u32),
                        "after write {index}: probe {probe}'s entry names slot {slot}"
                    );
                }
            }
        }
    }
}

// A teleport into a cell with nothing resident installs its
// mandatory probes in the next drain, taking the departed probes' slots,
// band first and then hysteresis, before any timer runs out; no write
// prefix lets a reader see a previous probe's tile.
#[test]
fn s5_s13_a_teleport_reuses_departed_slots_at_once_and_never_shows_a_previous_tile() {
    let fixture = Fixture::new(
        6,
        vec![
            water(&[0]),
            water(&[0]),
            water(&[1]),
            water(&[1]),
            water(&[5]),
            water(&[5]),
            water(&[5]),
        ],
    )
    .rows(&[(0, 0, 0), (0, 1, 24), (5, 5, 0), (5, 1, 24)])
    .pools(4, 0);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    assert_eq!(controller.tables().slots(WATER), 4);
    let mut map = ProbeSlotMap::new(7, 4);
    let mut gpu = GpuModel {
        slot_tiles: vec![None; 4],
        entries: vec![None; 7],
    };
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    let plan = controller.plan_drain(WATER, &[0, 1, 2, 3]);
    gpu.apply(
        &map.plan(&plan.evict, &plan.install, ProbeInstallMode::Settled)
            .writes,
    );

    // Teleport: cell 5's three probes are mandatory; band probe 2 keeps its
    // admitted place, band probe 3 is trimmed, probes 0 and 1 departed.
    step(&mut controller, &set, &view(5, &[5]), 0.5);
    assert_eq!(targets(&controller, WATER), [2, 4, 5, 6]);
    let plan = controller.plan_drain(WATER, &[6, 4, 5]);
    assert_eq!(plan.evict, [3, 0, 1], "band first, then hysteresis");
    assert_eq!(plan.install, [4, 5, 6]);
    let batch = map.plan(
        &plan.evict,
        &plan.install,
        ProbeInstallMode::Play { scene_time: 0.5 },
    );
    assert!(batch.refused.is_empty());
    gpu.apply(&batch.writes);
    for probe in [2, 4, 5, 6] {
        assert!(controller.is_planned(WATER, probe), "{probe}");
    }
}

// Mandatory demand past the pool (here a hand-built bound below
// the fit set) refuses the excess as misses with one log line, and never
// evicts a mandatory probe for it.
#[test]
fn s8_mandatory_demand_past_the_pool_refuses_the_excess_and_evicts_no_mandatory_probe() {
    let capture = LogCapture::start();
    let fixture = Fixture::new(1, vec![water(&[0]), water(&[0]), water(&[0])]).pools(2, 0);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    assert_eq!(controller.tables().slots(WATER), 2);
    let mut pools = Pools::new(&controller, 3);
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    assert_eq!(controller.refused(WATER), [2]);
    capture.assert_logged_once(
        Level::Warn,
        "the water pool's 2 slots cannot hold camera cell 0's fit set: 1 probe(s) refused",
    );
    pools.fill(&mut controller);
    let plan = pools.drain(&mut controller, WATER, &[2]);
    assert_eq!(plan.dropped, [2]);
    assert!(plan.evict.is_empty());
    assert_eq!(residents(&controller, WATER), [0, 1]);
}

// A probe leaving demand evicts once its hysteresis runs out,
// with free slots, on a level whose pool holds every probe; on return it
// reads, installs and fades from 0 again.
#[test]
fn s15_a_departed_probe_evicts_after_hysteresis_even_when_the_pool_holds_every_probe() {
    let fixture = Fixture::new(2, vec![water(&[0]), water(&[1])]);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    assert_eq!(
        controller.tables().slots(WATER),
        2,
        "the pool holds every probe"
    );
    let mut map = ProbeSlotMap::new(2, 2);
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    let plan = controller.plan_drain(WATER, &[0]);
    map.plan(&plan.evict, &plan.install, ProbeInstallMode::Settled);
    step(&mut controller, &set, &view(1, &[1]), 1.0);
    let plan = controller.plan_drain(WATER, &[1]);
    assert!(plan.evict.is_empty(), "a free slot takes the arrival");
    map.plan(
        &plan.evict,
        &plan.install,
        ProbeInstallMode::Play { scene_time: 1.0 },
    );
    for (now, evicted) in [(2.9, false), (3.0, true)] {
        step(&mut controller, &set, &view(1, &[1]), now);
        let plan = controller.plan_drain(WATER, &[]);
        assert_eq!(plan.evict == [0], evicted, "at {now} s");
        map.plan(
            &plan.evict,
            &plan.install,
            ProbeInstallMode::Play {
                scene_time: now as f32,
            },
        );
    }
    step(&mut controller, &set, &view(0, &[0]), 4.0);
    assert_eq!(controller.wanted(WATER).collect::<Vec<_>>(), [0]);
    let plan = controller.plan_drain(WATER, &[0]);
    assert_eq!(plan.install, [0]);
    map.plan(
        &plan.evict,
        &plan.install,
        ProbeInstallMode::Play { scene_time: 4.0 },
    );
    let entry = map.entries()[0];
    assert_eq!(
        probe_install_fade(entry.installed, 4.0),
        0.0,
        "fades from 0"
    );
    assert_eq!(controller.counters(WATER).installs, 3);
}

// A band read with no free slot yields: it evicts no hysteresis resident,
// stays untargeted while the camera cell and L stand, and returns when they
// change.
#[test]
fn a_band_install_with_no_free_slot_yields_until_the_horizon_changes() {
    let fixture = Fixture::new(4, vec![water(&[0]), water(&[2]), water(&[1])])
        .rows(&[(0, 0, 0), (0, 1, 24), (3, 3, 0), (3, 1, 24)])
        .pools(2, 0);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    assert_eq!(controller.tables().slots(WATER), 2);
    let mut pools = Pools::new(&controller, 3);
    step(&mut controller, &set, &view(0, &[0, 2]), 0.0);
    pools.fill(&mut controller);
    assert_eq!(residents(&controller, WATER), [0, 1]);
    // Cell 2 leaves the view: probe 1 is in hysteresis, the band admitted.
    step(&mut controller, &set, &view(0, &[0]), 1.0);
    assert_eq!(controller.wanted(WATER).collect::<Vec<_>>(), [2]);
    let plan = pools.drain(&mut controller, WATER, &[2]);
    assert_eq!(
        (plan.yielded.as_slice(), plan.evict.as_slice()),
        (&[2][..], &[][..])
    );
    assert!(controller.target(WATER, 2).is_none());
    // Hysteresis expires; the band stays yielded within the same horizon.
    step(&mut controller, &set, &view(0, &[0]), 3.0);
    assert_eq!(pools.drain(&mut controller, WATER, &[]).evict, [1]);
    assert_eq!(controller.wanted(WATER).count(), 0);
    step(&mut controller, &set, &view(3, &[3]), 4.0);
    assert_eq!(controller.wanted(WATER).collect::<Vec<_>>(), [2]);
}

// Regression: a yielded band probe stayed suppressed after it turned
// mandatory within the same camera cell and L, so it was never read and its
// faces drew unbound.
#[test]
fn a_yielded_band_probe_that_turns_visible_is_read_and_installed() {
    let fixture = Fixture::new(3, vec![water(&[0]), water(&[2]), water(&[1])])
        .rows(&[(0, 0, 0), (0, 1, 24)])
        .pools(2, 0);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    assert_eq!(controller.tables().slots(WATER), 2);
    let mut pools = Pools::new(&controller, 3);
    step(&mut controller, &set, &view(0, &[0, 2]), 0.0);
    pools.fill(&mut controller);
    assert_eq!(residents(&controller, WATER), [0, 1]);
    step(&mut controller, &set, &view(0, &[0]), 1.0);
    assert_eq!(pools.drain(&mut controller, WATER, &[2]).yielded, [2]);
    // A turn within cell 0 draws cell 1: probe 2 is visible and in the fit
    // set, so it is wanted again and takes the hysteresis resident's slot.
    step(&mut controller, &set, &view(0, &[0, 1]), 1.5);
    assert_eq!(controller.tier(WATER, 2), Some(ProbeTier::Visible));
    assert!(controller.target(WATER, 2).is_some());
    assert_eq!(controller.wanted(WATER).collect::<Vec<_>>(), [2]);
    let plan = pools.drain(&mut controller, WATER, &[2]);
    assert_eq!(
        (plan.install.as_slice(), plan.evict.as_slice()),
        (&[2][..], &[1][..])
    );
    assert_eq!(controller.unsettled(), Some(0));
}

// Regression: a band probe yielded off the portal path (drawn cells held,
// not read) stayed suppressed when the portal walk resumed in the same cell
// and made it visible.
#[test]
fn a_yielded_band_probe_is_read_when_the_portal_walk_resumes_in_the_same_cell() {
    let fixture = Fixture::new(3, vec![water(&[0]), water(&[2]), water(&[1])])
        .rows(&[(0, 0, 0), (0, 1, 24)])
        .pools(2, 0);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    let mut pools = Pools::new(&controller, 3);
    step(&mut controller, &set, &view(0, &[0, 2]), 0.0);
    pools.fill(&mut controller);
    let mut held = view(0, &[0, 1]);
    held.path = STEP_LIMIT;
    step(&mut controller, &set, &held, 1.0);
    assert_eq!(controller.tier(WATER, 2), Some(ProbeTier::Band));
    assert_eq!(pools.drain(&mut controller, WATER, &[2]).yielded, [2]);
    step(&mut controller, &set, &view(0, &[0, 1]), 1.5);
    assert_eq!(controller.tier(WATER, 2), Some(ProbeTier::Visible));
    assert_eq!(controller.wanted(WATER).collect::<Vec<_>>(), [2]);
    assert_eq!(pools.drain(&mut controller, WATER, &[2]).install, [2]);
}

// Planned and landed are two states. An install is planned at once and lands
// where the renderer says; only landings settle the level. An eviction ends
// both, and a refused drain restores each evicted probe as it was: one landed,
// one whose batch was still out.
#[test]
fn a_refused_drain_restores_planned_and_landed_apart() {
    let fixture = Fixture::new(4, vec![water(&[0]), water(&[0]), water(&[3]), water(&[3])])
        .rows(&[(0, 0, 0), (3, 3, 0)])
        .pools(2, 0);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    controller.plan_drain(WATER, &[0, 1]);
    assert_eq!(controller.unsettled(), Some(2), "planned settles nothing");
    controller.mark_landed(WATER, 0);
    assert_eq!(controller.unsettled(), Some(1));
    assert_eq!(controller.landed_count(WATER), 1);
    assert_eq!(
        controller.wanted(WATER).count(),
        0,
        "a planned probe is not read"
    );

    // Both leave demand and their hysteresis runs out.
    step(&mut controller, &set, &view(3, &[3]), 1.0);
    step(&mut controller, &set, &view(3, &[3]), 3.0);
    let plan = controller.plan_drain(WATER, &[2, 3]);
    assert_eq!((plan.evict.len(), plan.install.len()), (2, 2));
    assert!(!controller.is_planned(WATER, 0) && !controller.is_landed(WATER, 0));
    controller.roll_back_drain(WATER, &plan);
    assert_eq!(residents(&controller, WATER), [0, 1]);
    assert!(controller.is_landed(WATER, 0), "as it was");
    assert!(!controller.is_landed(WATER, 1), "its batch is still out");
    // That batch lands in the drain that refused.
    controller.mark_landed(WATER, 1);
    assert_eq!(controller.landed_count(WATER), 2);
}
