//! The probe plan's time budget on a test clock (P41): the plan stops at the
//! first probe boundary past it, each class planning at least one; what it
//! did not reach is not committed and evicts nothing; its ceilings and the
//! pool's slots hold on a clock that never advances.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Reflection-probe residency)

use std::time::Duration;

use postretro_level_loader::{DrainBounds, ProbeLeft};
use postretro_render_cpu::frame_budget::{BudgetClock, BudgetLimits, ScriptedClock};
use postretro_render_cpu::streaming_gpu_limits::streaming_gpu_limits;
use postretro_render_cpu::streaming_ledger::PROBE_DRAIN_SHARE;

use super::MAX_PROBE_STREAM_PERMITS;
use super::plan_budget::{
    PROBE_PLAN_TIME_BUDGET, ProbePlanBudget, ProbePlanStep, probe_plan_budget, probe_plan_limits,
};
use super::test_fixtures::*;

/// A budget whose clock reads past it from the start: every pass takes its
/// first probe and stops.
fn spent() -> ProbePlanBudget {
    ProbePlanBudget::open(&BudgetLimits {
        time: Duration::ZERO,
        clock: BudgetClock::Scripted(ScriptedClock::new(0)),
        ceilings: ProbePlanStep::CEILINGS,
    })
}

/// A budget whose clock never advances: only the ceilings and the pool stop
/// the plan.
fn frozen() -> ProbePlanBudget {
    ProbePlanBudget::open(&BudgetLimits {
        time: Duration::from_nanos(1),
        clock: BudgetClock::Scripted(ScriptedClock::new(0)),
        ceilings: ProbePlanStep::CEILINGS,
    })
}

/// A budget spent once the probes planned so far, both classes and both
/// steps together, cost `time_ns`, each probe 10 ns.
fn priced(time_ns: u64) -> ProbePlanBudget {
    ProbePlanBudget::open(&BudgetLimits {
        time: Duration::from_nanos(time_ns),
        clock: BudgetClock::UnitPriced([10, 10]),
        ceilings: ProbePlanStep::CEILINGS,
    })
}

// A plan on another load's leftover: with no time it takes nothing, not even
// the first departure or install, and every ready probe keeps for a later
// plan; with time it plans, within the installs left.
#[test]
fn a_leftover_plan_takes_no_probe_on_a_spent_clock_and_no_install_past_the_count_left() {
    let play = BudgetLimits {
        clock: BudgetClock::Scripted(ScriptedClock::new(0)),
        ..probe_plan_limits()
    };
    let left = |time, installs| {
        let bounds = DrainBounds::Left(ProbeLeft {
            time,
            lands: true,
            installs,
        });
        probe_plan_budget(&play, &bounds)
    };
    // Two probes past their hysteresis, and two ready in the cell now drawn.
    let probes = [0, 0, 1, 1].map(|cell| water(&[cell]));
    let fixture = Fixture::new(2, probes.into());
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    controller.plan_drain(WATER, &[0, 1]);
    step(&mut controller, &set, &view(1, &[1]), 1.0);
    step(&mut controller, &set, &view(1, &[1]), 3.0);
    let plan = controller.plan_drain_on(WATER, &[2, 3], &mut left(Duration::ZERO, 8));
    assert_eq!((plan.evict, plan.install), (vec![], vec![]));
    assert_eq!(plan.cut, [2, 3]);
    let plan = controller.plan_drain_on(WATER, &[2, 3], &mut left(PROBE_PLAN_TIME_BUDGET, 1));
    assert_eq!(plan.evict, [0, 1], "time enough for both departures");
    assert_eq!((plan.install, plan.cut), (vec![2], vec![3]));
}

// The budget follows from the probes' share less the drain's work outside
// the plan (plan.md, *Figures for part 2*).
#[test]
fn the_plan_budget_is_the_probe_share_less_the_drains_other_work() {
    assert_eq!(PROBE_DRAIN_SHARE.cpu, Duration::from_micros(1_300));
    assert_eq!(
        PROBE_DRAIN_SHARE.fixed_allowance(),
        Duration::from_micros(820)
    );
    assert_eq!(PROBE_PLAN_TIME_BUDGET, Duration::from_micros(480));
    let limits = probe_plan_limits();
    assert_eq!(limits.time, PROBE_PLAN_TIME_BUDGET);
    assert!(matches!(limits.clock, BudgetClock::Wall));
    assert_eq!(
        limits.ceilings[ProbePlanStep::Installs.index()],
        MAX_PROBE_STREAM_PERMITS as u64
    );
    // The install ceiling reads the GPU-sized probe installs a drain through
    // the one limits seam; today that count is the permit count.
    assert_eq!(
        streaming_gpu_limits().probe_installs_per_drain,
        MAX_PROBE_STREAM_PERMITS
    );
}

/// One camera cell drawing four water probes (0..=3) and four world probes
/// (4..=7), every one visible.
fn both_classes() -> Fixture {
    let mut probes: Vec<FixtureProbe> = (0..4).map(|_| water(&[0])).collect();
    probes.extend((0..4).map(|_| world(&[0])));
    Fixture::new(1, probes)
}

// P41: a spent budget stops each class's plan at its next probe, with one
// planned in each class that has a ready probe. The rest come back cut, in
// capacity order, uncommitted: not planned, no slot, no entry, no eviction.
#[test]
fn a_spent_budget_plans_one_probe_a_class_and_commits_nothing_it_did_not_reach() {
    let fixture = both_classes();
    let mut controller = fixture.controller();
    step(
        &mut controller,
        &fixture.residency_set(),
        &view(0, &[0]),
        0.0,
    );
    let mut budget = spent();
    let water_plan = controller.plan_drain_on(WATER, &[3, 1, 0, 2], &mut budget);
    let world_plan = controller.plan_drain_on(WORLD, &[7, 4, 6, 5], &mut budget);
    assert_eq!(water_plan.install, [0]);
    assert_eq!(water_plan.cut, [1, 2, 3], "capacity order");
    assert_eq!(world_plan.install, [4]);
    assert_eq!(world_plan.cut, [5, 6, 7]);
    for (class, plan) in [(WATER, &water_plan), (WORLD, &world_plan)] {
        assert!(plan.evict.is_empty() && plan.yielded.is_empty());
        for &probe in &plan.cut {
            assert!(!controller.is_planned(class, probe), "{class} {probe}");
            assert!(
                controller.target(class, probe).is_some(),
                "a cut probe stays a target"
            );
        }
    }
    assert_eq!(residents(&controller, WATER), [0]);
    assert_eq!(residents(&controller, WORLD), [4]);
    assert_eq!(controller.counters(WATER).cut, 3);
    assert_eq!(budget.units(), [0, 2]);

    // A later drain plans the cut probes it reaches.
    let plan = controller.plan_drain_on(WATER, &water_plan.cut, &mut spent());
    assert_eq!(
        (plan.install.as_slice(), plan.cut.as_slice()),
        (&[1][..], &[2, 3][..])
    );
    let plan = controller.plan_drain(WATER, &plan.cut);
    assert_eq!(plan.install, [2, 3], "lifted, the rest go at once");
    assert!(plan.cut.is_empty());
    assert_eq!(residents(&controller, WATER), [0, 1, 2, 3]);
}

// P41: the classes share one budget. A clock that reaches it after N probes
// stops at N; the class planned after it still plans one.
#[test]
fn a_budget_reached_after_n_probes_stops_at_n_and_the_next_class_still_plans_one() {
    for (time_ns, water_installs) in [(30, 3), (31, 4), (5, 1)] {
        let fixture = both_classes();
        let mut controller = fixture.controller();
        step(
            &mut controller,
            &fixture.residency_set(),
            &view(0, &[0]),
            0.0,
        );
        let mut budget = priced(time_ns);
        let water_plan = controller.plan_drain_on(WATER, &[0, 1, 2, 3], &mut budget);
        let world_plan = controller.plan_drain_on(WORLD, &[4, 5, 6, 7], &mut budget);
        assert_eq!(water_plan.install.len(), water_installs, "{time_ns} ns");
        assert_eq!(water_plan.cut.len(), 4 - water_installs, "{time_ns} ns");
        assert_eq!(world_plan.install, [4], "{time_ns} ns");
        assert_eq!(world_plan.cut, [5, 6, 7], "{time_ns} ns");
    }
}

// P41: departures past hysteresis are probes the plan reaches. One it did not
// reach stays planned and leaves in a later drain; at least one leaves a
// class a drain.
#[test]
fn a_departure_the_budget_did_not_reach_stays_planned_and_leaves_later() {
    let fixture = Fixture::new(2, (0..4).map(|_| water(&[0])).collect());
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    controller.plan_drain(WATER, &[0, 1, 2, 3]);
    step(&mut controller, &set, &view(1, &[1]), 1.0);
    step(&mut controller, &set, &view(1, &[1]), 3.0);
    let plan = controller.plan_drain_on(WATER, &[], &mut spent());
    assert_eq!(plan.evict, [0], "one departure a drain");
    assert_eq!(residents(&controller, WATER), [1, 2, 3]);
    let plan = controller.plan_drain_on(WATER, &[], &mut priced(20));
    assert_eq!(plan.evict, [1, 2]);
    let plan = controller.plan_drain_on(WATER, &[], &mut spent());
    assert_eq!(plan.evict, [3]);
    assert!(residents(&controller, WATER).is_empty());
}

// P41: no eviction is committed for a probe the plan did not reach, capacity
// victims included. A full pool's mandatory installs each take a victim; on
// a spent budget only the one it reached does.
#[test]
fn a_probe_the_budget_did_not_reach_takes_no_capacity_victim() {
    let fixture = Fixture::new(
        2,
        vec![
            water(&[0]),
            water(&[0]),
            water(&[0]),
            water(&[1]),
            water(&[1]),
            water(&[1]),
        ],
    )
    .rows(&[(0, 0, 0), (1, 1, 0)])
    .pools(3, 0);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    assert_eq!(controller.tables().slots(WATER), 3);
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    controller.plan_drain(WATER, &[0, 1, 2]);
    // A teleport: cell 0's probes left demand, their hysteresis still
    // running, so each install needs a victim.
    step(&mut controller, &set, &view(1, &[1]), 1.0);
    let plan = controller.plan_drain_on(WATER, &[3, 4, 5], &mut spent());
    assert_eq!(plan.install, [3]);
    assert_eq!(plan.evict.len(), 1, "one victim, for the one install");
    assert_eq!(plan.cut, [4, 5]);
    assert_eq!(residents(&controller, WATER).len(), 3);
    let victim = plan.evict[0];
    for probe in [0, 1, 2].into_iter().filter(|&probe| probe != victim) {
        assert!(controller.is_planned(WATER, probe), "{probe} still planned");
    }
}

// A cut departure leaves the clock spent, so the install pass takes its first
// probe alone, and the first departure, which always goes, freed a slot for
// it: the budget never makes a band read yield.
#[test]
fn a_band_read_after_a_cut_departure_takes_the_slot_the_first_departure_freed() {
    let fixture = Fixture::new(3, vec![water(&[0]), water(&[0]), water(&[1])])
        .rows(&[(0, 0, 0), (0, 1, 24), (2, 2, 0), (2, 1, 24)])
        .pools(2, 0);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    assert_eq!(controller.tables().slots(WATER), 2);
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    controller.plan_drain(WATER, &[0, 1]);
    // Camera cell 2: both residents leave demand, probe 2 is band.
    step(&mut controller, &set, &view(2, &[2]), 1.0);
    step(&mut controller, &set, &view(2, &[2]), 3.0);
    let plan = controller.plan_drain_on(WATER, &[2], &mut spent());
    assert_eq!(
        (plan.evict.as_slice(), plan.install.as_slice()),
        (&[0][..], &[2][..])
    );
    assert!(plan.yielded.is_empty() && plan.cut.is_empty());
    assert_eq!(residents(&controller, WATER), [1, 2]);
    // The departure it did not reach leaves in the next drain.
    assert_eq!(
        controller.plan_drain_on(WATER, &[], &mut spent()).evict,
        [1]
    );
}

// P41: on a clock that never advances, the install ceiling (the permit
// count) and the pool's slots bound the plan. Probes past the ceiling come
// back cut; band reads past the slots are not admitted; nothing else stops
// it.
#[test]
fn the_permit_count_and_slot_ceilings_hold_on_a_clock_that_never_advances() {
    let count = MAX_PROBE_STREAM_PERMITS as u32 + 4;
    let fixture = Fixture::new(1, (0..count).map(|_| water(&[0])).collect());
    let mut controller = fixture.controller();
    assert!(controller.tables().slots(WATER) >= count as usize);
    step(
        &mut controller,
        &fixture.residency_set(),
        &view(0, &[0]),
        0.0,
    );
    let ready: Vec<u32> = (0..count).collect();
    let mut budget = frozen();
    let plan = controller.plan_drain_on(WATER, &ready, &mut budget);
    assert_eq!(plan.install.len(), MAX_PROBE_STREAM_PERMITS);
    assert_eq!(plan.cut.len(), 4);
    assert!(!budget.spent(), "the ceiling stopped it, not the clock");
    assert!(budget.at_ceiling()[ProbePlanStep::Installs.index()]);

    // Band reads past a two-slot pool, on the same frozen clock.
    let fixture = Fixture::new(2, (0..6).map(|_| water(&[1])).collect())
        .rows(&[(0, 0, 0), (0, 1, 24), (1, 1, 0)])
        .pools(2, 0);
    let mut controller = fixture.controller();
    assert_eq!(controller.tables().slots(WATER), 2);
    step(
        &mut controller,
        &fixture.residency_set(),
        &view(0, &[0]),
        0.0,
    );
    let plan = controller.plan_drain_on(WATER, &[0, 1, 2, 3, 4, 5], &mut frozen());
    assert_eq!(plan.install.len(), 2, "the slots bound it");
    assert_eq!(plan.dropped.len(), 4, "the pool admits no more");
    assert!(plan.cut.is_empty());
    assert_eq!(residents(&controller, WATER).len(), 2);
}

// P10, P41: the install ceiling counts both classes' passes. A class planned
// after the ceiling is spent takes no first install: on a clock that never
// advances, a drain plans exactly the ceiling across the classes, and the
// stop is the ceiling's.
#[test]
fn the_install_ceiling_holds_across_both_classes_passes() {
    const CEILING: u64 = 3;
    let fixture = both_classes();
    let mut controller = fixture.controller();
    step(
        &mut controller,
        &fixture.residency_set(),
        &view(0, &[0]),
        0.0,
    );
    let mut ceilings = ProbePlanStep::CEILINGS;
    ceilings[ProbePlanStep::Installs.index()] = CEILING;
    let mut budget = ProbePlanBudget::open(&BudgetLimits {
        time: Duration::from_nanos(1),
        clock: BudgetClock::Scripted(ScriptedClock::new(0)),
        ceilings,
    });
    let water_plan = controller.plan_drain_on(WATER, &[0, 1, 2, 3], &mut budget);
    let world_plan = controller.plan_drain_on(WORLD, &[4, 5, 6, 7], &mut budget);
    assert_eq!(water_plan.install, [0, 1, 2]);
    assert_eq!(water_plan.cut, [3]);
    assert!(
        world_plan.install.is_empty(),
        "no first install past the ceiling"
    );
    assert_eq!(world_plan.cut, [4, 5, 6, 7]);
    assert_eq!(budget.units()[ProbePlanStep::Installs.index()], CEILING);
    assert!(!budget.spent(), "the ceiling stopped it, not the clock");
    assert!(budget.at_ceiling()[ProbePlanStep::Installs.index()]);
    assert!(residents(&controller, WORLD).is_empty());
}
