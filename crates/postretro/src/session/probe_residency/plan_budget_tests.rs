//! The probe plan's time budget through the level's one issuer and drain,
//! over a real streamed PRL (P41, P13, P45): a probe the plan did not reach
//! keeps its permit and record, is never offered, charged or read again, and
//! is planned in a later drain; one that leaves demand first is dropped, its
//! permit released; a settling drain plans lifted.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Reflection-probe residency)

use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_level_format::SectionId;
use postretro_level_format::reflection_probes::ReflectionProbeClass::Water;
use postretro_render_cpu::frame_budget::{BudgetClock, BudgetLimits, ScriptedClock};
use postretro_render_cpu::reflection_probe_pool::ProbePoolWrite;
use postretro_visibility::VisibleCells;

use super::ProbePlanRun;
use super::test_fixture::PROBES;
use super::tests::Harness;
use crate::probe_streaming::plan_budget::{ProbePlanLimits, ProbePlanStep};
use crate::probe_streaming::reads::ReadyRecord;
use crate::streaming::request::StreamResource;

const FRAME: f64 = 1.0 / 60.0;

/// A clock that reads past the budget from the start: each class plans one
/// probe a play drain.
fn spent() -> ProbePlanLimits {
    BudgetLimits {
        time: Duration::ZERO,
        clock: BudgetClock::Scripted(ScriptedClock::new(0)),
        ceilings: ProbePlanStep::CEILINGS,
    }
}

fn every_cell() -> VisibleCells {
    VisibleCells::Culled((0..PROBES).collect())
}

/// Waits until the reads the last frame asked for have all arrived.
fn wait_for_reads(harness: &Harness, bytes: u64) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while harness.probe().ledger().in_memory_bytes() < bytes {
        assert!(Instant::now() < deadline, "the reads never arrived");
        std::thread::sleep(Duration::from_millis(1));
    }
    // A read is charged a moment before its completion is sent.
    std::thread::sleep(Duration::from_millis(20));
}

fn cut_probes(harness: &Harness) -> Vec<u32> {
    let mut cut: Vec<u32> = harness
        .probe()
        .reads()
        .cut()
        .iter()
        .map(ReadyRecord::probe)
        .collect();
    cut.sort_unstable();
    cut
}

/// A play harness on a spent plan budget whose second frame admitted every
/// probe at camera cell 2, which draws all five: the plan installed probe 2,
/// first in capacity order, and cut the other four. Returns the harness and
/// the tile bytes read so far.
fn cut_four(set: u64) -> (Harness, u64) {
    let mut harness = Harness::new(5, set);
    harness
        .level
        .probe_mut()
        .expect("the probe session streams")
        .set_plan_limits(spent());
    let source = Arc::clone(harness.world.reflection_probe_stream.as_ref().unwrap());
    let tile = source.tile_bytes(Water);
    harness.frame_seeing(2, every_cell(), false);
    wait_for_reads(&harness, u64::from(PROBES) * tile);
    harness.time += FRAME;
    let admission = harness.frame_seeing(2, every_cell(), false);
    assert_eq!(
        admission[StreamResource::ReflectionProbe].admitted,
        PROBES as usize,
        "every record admitted and charged in one drain"
    );
    let probe = harness.probe();
    assert_eq!(harness.planned(), [2], "one planned in the class");
    assert_eq!(cut_probes(&harness), [0, 1, 3, 4]);
    assert_eq!(probe.controller().counters(Water).cut, 4);
    for cut in [0, 1, 3, 4] {
        assert!(
            probe.reads().in_hand(Water, cut),
            "probe {cut} keeps its record"
        );
    }
    assert_eq!(
        probe.reads().permits_in_use(),
        PROBES as usize,
        "the planned probe's permit is held to its landing, each cut one's with it"
    );
    let read = source
        .read_counters()
        .section_bytes(SectionId::ReflectionProbes as u32);
    (harness, read)
}

// P41 and P45: on a clock that is always spent, a play drain plans one probe;
// the probes it did not reach keep their permits and records, are never
// offered, charged or read again, and are planned one a drain, in capacity
// order, each planning's time reported once.
#[test]
fn cut_probes_keep_their_permits_and_are_planned_in_later_drains_uncharged() {
    let (mut harness, read) = cut_four(61);
    let source = Arc::clone(harness.world.reflection_probe_stream.as_ref().unwrap());
    let mut order = harness.planned();
    let mut admitted_again = 0;
    let deadline = Instant::now() + Duration::from_secs(10);
    while harness.resident().len() < PROBES as usize {
        assert!(Instant::now() < deadline, "the cut probes never landed");
        harness.time += FRAME;
        let admission = harness.frame_seeing(2, every_cell(), false);
        admitted_again += admission[StreamResource::ReflectionProbe].admitted;
        for probe in harness.planned() {
            if !order.contains(&probe) {
                order.push(probe);
            }
        }
        let session = harness
            .level
            .probe_mut()
            .expect("the probe session streams");
        let planned = session.plan_run.expect("the frame planned");
        assert_eq!(session.take_plan_run(), planned);
        assert_eq!(
            session.take_plan_run(),
            ProbePlanRun::default(),
            "reported once"
        );
    }
    assert_eq!(order, [2, 1, 3, 0, 4], "one a drain, in capacity order");
    assert_eq!(
        admitted_again, 0,
        "a cut probe is not offered or charged again"
    );
    assert_eq!(
        source
            .read_counters()
            .section_bytes(SectionId::ReflectionProbes as u32),
        read,
        "nor read again"
    );
    let mut per_drain = std::collections::BTreeMap::<u32, u32>::new();
    for written in &harness.pools.journal {
        if let ProbePoolWrite::SetEntry { .. } = written.write {
            *per_drain.entry(written.drain).or_default() += 1;
        }
    }
    assert!(per_drain.values().all(|&entries| entries == 1));
    assert_eq!(
        harness.probe().reads().permits_in_use(),
        0,
        "no permit leaks"
    );
}

// P41: a cut probe that leaves demand before a later drain plans it is
// dropped, its permit released: never planned, never read again.
#[test]
fn a_cut_probe_that_leaves_demand_is_dropped_and_frees_its_permit() {
    let (mut harness, read) = cut_four(62);
    let source = Arc::clone(harness.world.reflection_probe_stream.as_ref().unwrap());
    let permits = harness.probe().reads().permits_in_use();
    // From camera cell 0, drawing only it, probes 3 and 4 leave demand;
    // 0 and 1 stay mandatory.
    harness.time += FRAME;
    harness.frame(0, false);
    let probe = harness.probe();
    for left in [3, 4] {
        assert!(probe.controller().target(Water, left).is_none());
        assert!(!probe.reads().in_hand(Water, left), "probe {left} dropped");
    }
    assert_eq!(cut_probes(&harness), [1], "probe 0 planned, 1 still cut");
    assert!(
        probe.reads().permits_in_use() <= permits - 2,
        "the dropped probes' permits are free"
    );
    harness.run_until(0, false, "probes 0 and 1 landed", |h| {
        let controller = h.probe().controller();
        controller.is_landed(Water, 0) && controller.is_landed(Water, 1)
    });
    for left in [3, 4] {
        assert!(!harness.probe().controller().is_planned(Water, left));
        assert!(!harness.pools.journal.iter().any(|written| matches!(
            written.write,
            ProbePoolWrite::Tiles { probe, .. } if probe == left
        )));
    }
    assert_eq!(
        source
            .read_counters()
            .section_bytes(SectionId::ReflectionProbes as u32),
        read,
        "nothing read again"
    );
}

// P13: settling lifts the plan's time budget, so one settling drain plans
// every ready probe whatever the clock reads; the pool's slots still bound
// it.
#[test]
fn a_settling_drain_plans_every_ready_probe_on_a_spent_clock() {
    let mut harness = Harness::new(2, 63);
    assert_eq!(harness.slots, 3);
    harness
        .level
        .probe_mut()
        .expect("the probe session streams")
        .set_plan_limits(spent());
    let tile = harness
        .world
        .reflection_probe_stream
        .as_ref()
        .unwrap()
        .tile_bytes(Water);
    // Camera cell 0 draws all five; its fit set, probes 0..=2, takes the
    // three slots and the other two are refused, never read.
    harness.frame_seeing(0, every_cell(), true);
    wait_for_reads(&harness, 3 * tile);
    harness.time += FRAME;
    harness.frame_seeing(0, every_cell(), true);
    assert_eq!(harness.planned(), [0, 1, 2], "one drain plans all three");
    let controller = harness.probe().controller();
    assert_eq!(controller.counters(Water).cut, 0);
    assert_eq!(controller.refused(Water), [3, 4]);
}

// AC 40 (P18): the session counts what its plans' budgeted steps did, for the
// playback row: their time, the probes the clock cut, and the drains a
// ceiling, not the clock, stopped a step in.
#[test]
fn the_plan_counters_carry_its_steps_time_cuts_and_ceiling_stops() {
    let (harness, _) = cut_four(67);
    let counters = harness.probe().plan_counters();
    assert_eq!(counters.cut, 4);
    assert!(counters.steps_ns > 0, "the steps were timed");
    assert_eq!(counters.ceiling_stops, [0, 0], "the clock stopped the plan");

    // A clock that never advances, and one install a drain: the ceiling
    // stops the installs with work left.
    let mut harness = Harness::new(5, 71);
    harness
        .level
        .probe_mut()
        .expect("the probe session streams")
        .set_plan_limits(BudgetLimits {
            time: Duration::from_secs(1),
            clock: BudgetClock::Scripted(ScriptedClock::new(0)),
            ceilings: [ProbePlanStep::CEILINGS[0], 1],
        });
    let source = Arc::clone(harness.world.reflection_probe_stream.as_ref().unwrap());
    harness.frame_seeing(2, every_cell(), false);
    wait_for_reads(&harness, u64::from(PROBES) * source.tile_bytes(Water));
    harness.time += FRAME;
    harness.frame_seeing(2, every_cell(), false);
    let counters = harness.probe().plan_counters();
    assert_eq!(
        counters.ceiling_stops,
        [0, 1],
        "the installs' ceiling stopped them"
    );
    assert_eq!(counters.cut, 4);
}
