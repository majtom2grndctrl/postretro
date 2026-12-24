//! The waiting budget (AC 66 of `streaming-frame-bounds--sh-pool`) over a
//! CPU-only state's drain settings: base in quiet play, a step a drain up
//! to the cap while a mandatory cluster waits past the trigger, never past
//! what a scripted lightmap drain leaves of the shared 4 ms after SH's
//! scripted fixed work, ceilings and landing bound scaled with it, a step a
//! drain back to base, the first drain of play, a wait that clears mid-step,
//! and Settling unaffected. A test clock shows the raised budget is the
//! deadline the limited steps stop at. The landing bound over real slices is
//! `gpu/stream_tests.rs`.
//! See: context/lib/testing_guide.md §Deterministic time

use std::time::{Duration, Instant};

use super::drain_limits::{
    DrainBudget, DrainCeilings, DrainLimits, LimitedStep, SH_DRAIN_TIME_BUDGET,
};
use super::install_tests::SyntheticMap;
use super::landing::SH_LANDING_BOUND;
use super::waiting_budget::{
    FixedWorkClock, SH_LANDING_GPU_CAP, SH_WAIT_BUDGET_CAP, SH_WAIT_BUDGET_STEP, ShBudgetInForce,
    scaled_ceilings,
};
use super::*;
use crate::render::uploads::SliceBound;
use crate::render::uploads::stream_landing::{LandedSlices, LandingBound, LandingPolicy};
use postretro_level_loader::{DrainBounds, ShLeft};
use postretro_render_cpu::streaming_ledger::STREAMING_DRAINS_CPU_CEILING;

const BASE: Duration = SH_DRAIN_TIME_BUDGET;

fn us(micros: u64) -> Duration {
    Duration::from_micros(micros)
}

/// A CPU-only state under the play limits.
fn play_state() -> ShResidencyState {
    let mut state = SyntheticMap::new([8, 4, 4], [1, 1, 1]).state();
    state.limits = DrainLimits::play();
    state
}

/// One drain's settings with the controller's flag, the frame's lightmap
/// spend and the previous drain's fixed work scripted.
fn drain(
    state: &mut ShResidencyState,
    waiting: bool,
    lightmap: Duration,
    fixed: Duration,
) -> Option<(DrainLimits, SliceBound)> {
    state.set_earlier_spend(lightmap);
    state.meter.fixed = FixedWorkClock::scripted(fixed);
    let in_force = state.budget_in_force(&ShDrainBatch {
        mandatory_wait_past_trigger: waiting,
        ..ShDrainBatch::default()
    });
    in_force.map(|(limits, landing)| {
        assert_eq!(
            landing.landed,
            LandedSlices::default(),
            "no other's landing"
        );
        (limits, landing.bound)
    })
}

/// The time budget a play drain ran under.
fn time(in_force: &Option<(DrainLimits, SliceBound)>) -> Duration {
    in_force
        .as_ref()
        .and_then(|(limits, _)| limits.time)
        .expect("a play drain has a time budget")
}

/// `drains` drains with one flag, nothing spent elsewhere: each budget.
fn run(state: &mut ShResidencyState, waiting: bool, drains: usize) -> Vec<Duration> {
    (0..drains)
        .map(|_| time(&drain(state, waiting, Duration::ZERO, Duration::ZERO)))
        .collect()
}

fn steps(from_us: u64, step_us: i64, count: usize) -> Vec<Duration> {
    (0..count as i64)
        .map(|k| us((from_us as i64 + step_us * k) as u64))
        .collect()
}

#[test]
fn the_provisional_constants_fit_the_shared_ceiling() {
    assert_eq!(SH_WAIT_BUDGET_STEP, us(800));
    assert_eq!(SH_WAIT_BUDGET_CAP, us(3_000));
    assert_eq!(STREAMING_DRAINS_CPU_CEILING, us(4_000));
    assert_eq!(
        SH_LANDING_GPU_CAP,
        SliceBound {
            bytes: 4 << 20,
            copies: 2_048
        }
    );
    // The cap is a whole number of steps above base.
    assert_eq!((SH_WAIT_BUDGET_CAP - BASE).as_micros() % 800, 0);
}

// Quiet play: whatever the lightmap drain spends, every drain runs at the
// base budget, ceilings and landing bound.
#[test]
fn quiet_play_keeps_the_base_budget_ceilings_and_landing_bound() {
    let mut state = play_state();
    for (k, lightmap) in [0, 1_000, 3_000, 4_000, 5_000, 200].into_iter().enumerate() {
        let in_force = drain(&mut state, false, us(lightmap), us(300));
        let (limits, landing) = in_force.expect("a play drain");
        assert_eq!(limits.time, Some(BASE), "drain {k}");
        assert_eq!(limits.ceilings, DrainCeilings::PLAY, "drain {k}");
        assert_eq!(landing, SH_LANDING_BOUND, "drain {k}");
        assert_eq!(
            state.meter.counters().budget,
            Some(ShBudgetInForce {
                time_ns: 600_000,
                raised: false,
                landing_bytes: SH_LANDING_BOUND.bytes,
            })
        );
    }
}

// While a mandatory cluster waits past the trigger, each drain's budget is
// one step above the previous drain's, and stops at the cap.
#[test]
fn a_mandatory_wait_steps_the_budget_up_a_step_a_drain_to_the_cap() {
    let mut state = play_state();
    let mut expected = steps(1_400, 800, 3);
    expected.extend([us(3_000); 3]);
    assert_eq!(run(&mut state, true, 6), expected);
    let budget = state.meter.counters().budget.expect("a play drain");
    assert!(budget.raised);
    assert_eq!(budget.time_ns, 3_000_000);
}

// A raised budget never passes the lightmap drain's leftover of the shared
// 4 ms after SH's fixed work in the previous drain, and never falls below
// base: a lightmap drain that spends all 4 ms leaves SH at base. A clamped
// drain is the next drain's previous.
#[test]
fn a_raised_budget_never_passes_the_lightmap_drains_leftover() {
    let mut state = play_state();
    // (lightmap spend, fixed work, budget in force)
    let script = [
        (0, 500, 1_400),     // a step up; 3.5 ms left
        (2_500, 500, 1_000), // 2.2 stepped, 1.0 left
        (0, 500, 1_800),     // a step above the clamped 1.0
        (4_000, 500, 600),   // the lightmap drain spent all 4 ms
        (3_900, 0, 600),     // 0.1 ms left: base all the same
        (1_000, 0, 1_400),   // a step above base again
        (0, 3_200, 800),     // SH's own fixed work leaves 0.8 ms
        (0, 0, 1_600),
    ];
    for (k, (lightmap, fixed, expected)) in script.into_iter().enumerate() {
        let budget = time(&drain(&mut state, true, us(lightmap), us(fixed)));
        assert_eq!(budget, us(expected), "drain {k}");
        let leftover = STREAMING_DRAINS_CPU_CEILING.saturating_sub(us(lightmap + fixed));
        assert!(budget <= leftover.max(BASE), "drain {k}");
    }
}

// The counted ceilings scale in proportion to the budget, and so does the
// landing bound, which stops at its own GPU cap.
#[test]
fn ceilings_and_the_landing_bound_scale_with_the_budget_up_to_the_landing_cap() {
    let mut state = play_state();
    let mut seen = Vec::new();
    for _ in 0..6 {
        let (limits, landing) = drain(&mut state, true, Duration::ZERO, Duration::ZERO).unwrap();
        seen.push((limits, landing));
    }
    // 1.4 ms: 7/3 of base.
    let (limits, landing) = &seen[0];
    assert_eq!(limits.ceilings.evict_released_words, 18_432 * 7 / 3);
    assert_eq!(limits.ceilings.place_patches, 65_536 * 7 / 3);
    assert_eq!(landing.bytes, (1 << 20) * 7 / 3);
    assert_eq!(landing.copies, 512 * 7 / 3);
    // 2.2 ms: 11/3 of base, under the landing cap.
    let (limits, landing) = &seen[1];
    assert_eq!(limits.time, Some(us(2_200)));
    assert_eq!(
        limits.ceilings,
        scaled_ceilings(DrainCeilings::PLAY, BASE, us(2_200))
    );
    assert_eq!(limits.ceilings.promote_words, 18_432 * 11 / 3);
    assert_eq!(
        (landing.bytes, landing.copies),
        ((1 << 20) * 11 / 3, 512 * 11 / 3)
    );
    // 3.0 ms: five times base, the landing bound at its cap.
    let (limits, landing) = &seen[2];
    assert_eq!(limits.time, Some(SH_WAIT_BUDGET_CAP));
    assert_eq!(limits.ceilings.evict_cleared_rows, 352 * 5);
    assert_eq!(limits.ceilings.place_rows, 8_192 * 5);
    assert_eq!(*landing, SH_LANDING_GPU_CAP, "not 5 MiB / 2,560");
    // Every step between: ceilings in proportion, landing capped.
    for (limits, landing) in &seen {
        let time = limits.time.unwrap();
        assert_eq!(
            limits.ceilings,
            scaled_ceilings(DrainCeilings::PLAY, BASE, time)
        );
        assert!(landing.bytes <= SH_LANDING_GPU_CAP.bytes);
        assert!(landing.copies <= SH_LANDING_GPU_CAP.copies);
    }
}

// Once no mandatory cluster waits past the trigger, the budget, ceilings and
// landing bound step back one step a drain to base, and stay there.
#[test]
fn once_no_wait_passes_the_trigger_the_budget_steps_back_a_step_a_drain() {
    let mut state = play_state();
    run(&mut state, true, 8);
    let mut expected = steps(2_200, -800, 3);
    expected.extend([BASE; 5]);
    assert_eq!(run(&mut state, false, 8), expected);
    let (limits, landing) = drain(&mut state, false, Duration::ZERO, Duration::ZERO).unwrap();
    assert_eq!(limits.ceilings, DrainCeilings::PLAY);
    assert_eq!(landing, SH_LANDING_BOUND);
    assert!(!state.meter.counters().budget.unwrap().raised);
}

// The first play drain of a level steps from base: one step above it when a
// mandatory wait has passed the trigger, base when none has. So does the
// first play drain after Settling or capture's synchronous path, however
// high the budget stood before.
#[test]
fn the_first_play_drain_steps_from_base() {
    assert_eq!(run(&mut play_state(), true, 1), [us(1_400)]);
    assert_eq!(run(&mut play_state(), false, 1), [BASE]);

    let mut state = play_state();
    run(&mut state, true, 8);
    let settling = state.budget_in_force(&ShDrainBatch {
        bounds: DrainBounds::Lifted,
        mandatory_wait_past_trigger: true,
        ..ShDrainBatch::default()
    });
    assert!(settling.is_none());
    assert_eq!(run(&mut state, true, 2), [us(1_400), us(2_200)]);

    run(&mut state, true, 8);
    state.limits_off = true;
    assert!(drain(&mut state, true, Duration::ZERO, Duration::ZERO).is_none());
    state.limits_off = false;
    assert_eq!(run(&mut state, false, 1), [BASE]);
}

// A capture frame that lands as play drains under play's limits whatever an
// earlier one asked for.
#[test]
fn capture_landing_as_play_restores_the_limits_a_whole_landing_lifted() {
    let mut state = play_state();
    // Neither landing's policy here, so each has to set its own.
    state.set_landing_policy(LandingPolicy::Bounded);
    state.set_capture_landing(ShLanding::Whole);
    assert_eq!(state.stream.policy(), LandingPolicy::Synchronous);
    assert!(drain(&mut state, true, Duration::ZERO, Duration::ZERO).is_none());
    state.set_landing_policy(LandingPolicy::Bounded);
    state.set_capture_landing(ShLanding::AsPlay);
    assert_eq!(state.stream.policy(), LandingPolicy::BUILD_DEFAULT);
    assert_eq!(run(&mut state, false, 1), [BASE]);
}

// A wait that clears mid-step falls back a step a drain from where the
// budget stood, a clamped figure included; a wait that returns mid-fall
// climbs again from there.
#[test]
fn a_wait_that_clears_mid_step_falls_back_from_where_it_stood() {
    let mut state = play_state();
    assert_eq!(run(&mut state, true, 2), steps(1_400, 800, 2));
    assert_eq!(run(&mut state, false, 1), [us(1_400)]);
    assert_eq!(
        run(&mut state, true, 1),
        [us(2_200)],
        "a wait returns mid-fall"
    );
    assert_eq!(run(&mut state, false, 4), [us(1_400), BASE, BASE, BASE]);

    // Clamped to 2.0 ms by the lightmap drain's 2.0 ms, then cleared.
    let mut state = play_state();
    for expected in [1_400, 2_000, 2_000] {
        let budget = time(&drain(&mut state, true, us(2_000), Duration::ZERO));
        assert_eq!(budget, us(expected));
    }
    assert_eq!(run(&mut state, false, 2), [us(1_200), BASE]);
}

// A load beside the running level gets the time and the landing that level's
// drain left, never past base, on the base ceilings, and none of it moves the
// waiting budget: once the load commits, its first drain steps from base.
#[test]
fn a_drain_beside_the_running_levels_gets_what_it_left_and_never_raises() {
    let mut state = play_state();
    let bound = state.landing_bound();
    for (left_us, expected) in [(0, Duration::ZERO), (250, us(250)), (3_000, BASE)] {
        let (limits, landing) = state
            .budget_in_force(&ShDrainBatch {
                bounds: DrainBounds::Left(ShLeft {
                    time: us(left_us),
                    landed_bytes: 96,
                    landed_copies: 3,
                }),
                ..ShDrainBatch::default()
            })
            .unwrap();
        assert_eq!(limits.time, Some(expected));
        assert_eq!(limits.ceilings, DrainCeilings::PLAY);
        let landed = LandedSlices {
            slices: 1,
            bytes: 96,
            copies: 3,
        };
        assert_eq!(landing, LandingBound { bound, landed });
    }
    assert_eq!(run(&mut state, true, 1), [us(1_400)]);
}

// Settling drains, and capture's synchronous path, run with no time budget,
// ceiling or landing bound whatever the wait, and report no budget.
#[test]
fn settling_runs_unlimited_whatever_the_wait() {
    let mut state = play_state();
    for waiting in [false, true] {
        let in_force = state.budget_in_force(&ShDrainBatch {
            bounds: DrainBounds::Lifted,
            mandatory_wait_past_trigger: waiting,
            ..ShDrainBatch::default()
        });
        assert!(in_force.is_none(), "unlimited, unbounded");
        assert_eq!(state.meter.counters().budget, None);
    }
}

// On a test clock that moves 1 µs a read, a step's records end where the
// budget in force does: the raised budget, not the base, is the deadline.
#[test]
fn the_raised_budget_is_the_deadline_the_limited_steps_stop_at() {
    let records = |limits: &DrainLimits| {
        let mut budget = DrainBudget::play(limits);
        let mut records = 0u64;
        while budget.may_continue(LimitedStep::Eviction) {
            budget.record(LimitedStep::Eviction);
            records += 1;
        }
        records
    };
    let mut state = play_state();
    let (limits, _) = DrainLimits::on_test_clock(DrainCeilings::PLAY, BASE, 1_000);
    state.limits = limits;
    let (base, _) = drain(&mut state, false, Duration::ZERO, Duration::ZERO).unwrap();
    // The first record, then one a microsecond until the clock passes it.
    assert_eq!(records(&base), 601);
    let (raised, _) = drain(&mut state, true, Duration::ZERO, Duration::ZERO).unwrap();
    assert_eq!(raised.time, Some(us(1_400)));
    assert_eq!(records(&raised), 1_401);
    let (raised, _) = drain(&mut state, true, us(3_000), Duration::ZERO).unwrap();
    assert_eq!(raised.time, Some(us(1_000)), "the leftover clamps 2.2 ms");
    assert_eq!(records(&raised), 1_001);
}

// The frame's mover depth write runs after the drain closed, yet counts in the
// fixed work that bounds the next raised budget.
#[test]
fn work_after_a_drain_closed_adds_to_its_fixed_work() {
    let start = Instant::now();
    let mut clock = FixedWorkClock::default();
    clock.open(start);
    clock.close(start + us(30));
    clock.reopen(start + us(100));
    clock.close(start + us(112));
    assert_eq!(clock.last_fixed(), us(42));

    clock.open(start + us(200));
    clock.close(start + us(205));
    assert_eq!(clock.last_fixed(), us(5), "the next drain starts afresh");
}
