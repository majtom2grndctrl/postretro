// Lead controller unit rows: the record-to-scale mapping, sequence ordering, the stale window and resets.
// See: context/lib/networking.md §Host input command queue (Lead control)

use std::collections::VecDeque;
use std::time::Duration;

use postretro_foundation::TICK_DURATION;
use postretro_net::wire::{
    INPUT_PLAYOUT_TARGET_CEILING, INPUT_PLAYOUT_TARGET_FLOOR, WireInputPlayout,
};
use postretro_sim::alloc_probe::AllocSnapshot;

use super::{
    LeadController, MAX_TIME_SCALE, MIN_TIME_SCALE, SCALE_BAND, STALE_RECORD_WINDOW,
    scale_for_record,
};

const SCALE_EPSILON: f64 = 1e-9;

fn at_ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn in_band(scale: f64) -> bool {
    (MIN_TIME_SCALE..=MAX_TIME_SCALE).contains(&scale)
}

#[test]
fn lead_controller_band_constants_span_one_plus_or_minus_the_band() {
    assert!((MIN_TIME_SCALE - 0.95).abs() < SCALE_EPSILON);
    assert!((MAX_TIME_SCALE - 1.05).abs() < SCALE_EPSILON);
    assert!((MAX_TIME_SCALE - MIN_TIME_SCALE - 2.0 * SCALE_BAND).abs() < SCALE_EPSILON);
}

#[test]
fn lead_controller_scale_is_one_with_no_record() {
    let mut controller = LeadController::new();
    assert_eq!(controller.scale(), 1.0);
    assert_eq!(controller.tick(at_ms(0)), 1.0);
    assert_eq!(controller.tick(at_ms(10_000)), 1.0);

    // A snapshot without a record (no owned pawn, no resolved stream) holds 1,
    // and drops a scale an earlier record set.
    controller.on_record(1, Some((0.0, 4)), at_ms(0));
    assert!(controller.tick(at_ms(0)) > 1.0);
    controller.on_record(2, None, at_ms(16));
    assert_eq!(controller.tick(at_ms(16)), 1.0);
}

#[test]
fn lead_controller_scale_stays_in_band_for_any_input() {
    let mut depths: Vec<f32> = vec![
        f32::MIN,
        -1.0e9,
        -1.0,
        -0.0,
        0.0,
        f32::MIN_POSITIVE,
        f32::from(u16::MAX) / 256.0,
        1.0e9,
        f32::MAX,
    ];
    depths.extend((-400..=1_200).map(|step| step as f32 / 4.0));
    let mut controller = LeadController::new();
    let mut sequence = 0u32;
    for target in u8::MIN..=u8::MAX {
        for &depth in &depths {
            let scale = scale_for_record(depth, target);
            assert!(in_band(scale), "depth {depth}, target {target}: {scale}");
            sequence += 1;
            controller.on_record(sequence, Some((depth, target)), at_ms(0));
            let ticked = controller.tick(at_ms(0));
            assert!(in_band(ticked), "depth {depth}, target {target}: {ticked}");
        }
    }
}

#[test]
fn lead_controller_depth_below_target_speeds_up_and_above_slows_down() {
    let target = 4;
    let mut controller = LeadController::new();
    controller.on_record(1, Some((2.0, target)), at_ms(0));
    let below = controller.tick(at_ms(0));
    assert!(below > 1.0, "short of the target runs faster: {below}");
    assert!(
        (below - 1.02).abs() < SCALE_EPSILON,
        "two ticks short is +2 %"
    );

    controller.on_record(2, Some((7.0, target)), at_ms(16));
    let above = controller.tick(at_ms(16));
    assert!(above < 1.0, "past the target runs slower: {above}");
    assert!(
        (above - 0.97).abs() < SCALE_EPSILON,
        "three ticks over is −3 %"
    );

    controller.on_record(3, Some((4.0, target)), at_ms(33));
    assert_eq!(
        controller.tick(at_ms(33)),
        1.0,
        "on target runs at wall time"
    );

    // Far from the target the scale sits on the band's edges.
    assert_eq!(
        scale_for_record(0.0, INPUT_PLAYOUT_TARGET_CEILING),
        MAX_TIME_SCALE
    );
    assert_eq!(
        scale_for_record(200.0, INPUT_PLAYOUT_TARGET_FLOOR),
        MIN_TIME_SCALE
    );
}

#[test]
fn lead_controller_holds_the_scale_between_records() {
    let mut controller = LeadController::new();
    controller.on_record(1, Some((1.0, 3)), at_ms(0));
    let held = controller.tick(at_ms(0));
    for frame in 1..30 {
        assert_eq!(controller.tick(at_ms(frame * 16)), held, "frame {frame}");
    }
}

// Pin C5: a reordered or duplicated snapshot never feeds the controller.
#[test]
fn lead_controller_ignores_duplicate_and_reordered_records() {
    let mut controller = LeadController::new();
    controller.on_record(10, Some((2.0, 4)), at_ms(0));
    let held = controller.tick(at_ms(0));

    controller.on_record(10, Some((8.0, 4)), at_ms(16));
    assert_eq!(
        controller.tick(at_ms(16)),
        held,
        "a duplicate changes nothing"
    );
    controller.on_record(9, Some((8.0, 4)), at_ms(33));
    assert_eq!(
        controller.tick(at_ms(33)),
        held,
        "an overtaken snapshot changes nothing"
    );
    controller.on_record(9, None, at_ms(50));
    assert_eq!(
        controller.tick(at_ms(50)),
        held,
        "an overtaken empty one neither"
    );

    // Nor does an old record refresh the stale window.
    controller.on_record(8, Some((2.0, 4)), at_ms(450));
    assert_eq!(controller.tick(at_ms(501)), 1.0);

    controller.on_record(11, Some((8.0, 4)), at_ms(520));
    assert!(
        controller.tick(at_ms(520)) < 1.0,
        "the next newer record moves it"
    );
}

#[test]
fn lead_controller_ignores_a_non_finite_depth() {
    let mut controller = LeadController::new();
    controller.on_record(1, Some((2.0, 4)), at_ms(0));
    let held = controller.tick(at_ms(0));
    for (sequence, depth) in [(2, f32::NAN), (3, f32::INFINITY), (4, f32::NEG_INFINITY)] {
        controller.on_record(sequence, Some((depth, 4)), at_ms(16));
        assert_eq!(controller.tick(at_ms(16)), held, "depth {depth} is ignored");
    }
}

// Pin C11: no record past the stale window returns the scale to 1.
#[test]
fn lead_controller_returns_to_one_after_the_stale_window() {
    let mut controller = LeadController::new();
    controller.on_record(1, Some((1.0, 5)), at_ms(1_000));
    let held = controller.tick(at_ms(1_000));
    assert!(held > 1.0);

    let edge = at_ms(1_000) + STALE_RECORD_WINDOW;
    assert_eq!(controller.tick(edge), held, "the window itself still holds");
    assert_eq!(controller.tick(edge + Duration::from_nanos(1)), 1.0);
    assert_eq!(controller.scale(), 1.0, "the held record is forgotten");
    assert_eq!(controller.tick(edge + at_ms(5_000)), 1.0);

    // After the outage the next newer record steers again.
    controller.on_record(2, Some((9.0, 5)), edge + at_ms(5_000));
    assert!(controller.tick(edge + at_ms(5_000)) < 1.0);
}

// Pins C10, C17: an exit returns the scale to 1, and nothing from before it
// moves the scale afterwards.
#[test]
fn lead_controller_reset_returns_to_one_and_ignores_records_from_before_the_exit() {
    let mut controller = LeadController::new();
    controller.on_record(20, Some((0.0, 8)), at_ms(0));
    assert_eq!(controller.tick(at_ms(0)), MAX_TIME_SCALE);

    controller.reset();
    assert_eq!(controller.scale(), 1.0);
    assert_eq!(controller.tick(at_ms(16)), 1.0);
    for sequence in [3, 19, 20] {
        controller.on_record(sequence, Some((0.0, 8)), at_ms(33));
        assert_eq!(
            controller.tick(at_ms(33)),
            1.0,
            "snapshot {sequence} predates the exit"
        );
    }

    controller.on_record(21, Some((2.0, 4)), at_ms(50));
    assert!((controller.tick(at_ms(50)) - 1.02).abs() < SCALE_EPSILON);
}

#[test]
fn lead_controller_reset_for_connection_accepts_a_restarted_sequence() {
    let mut controller = LeadController::new();
    controller.on_record(500, Some((0.0, 8)), at_ms(0));
    controller.reset_for_connection();
    assert_eq!(controller, LeadController::new());
    assert_eq!(controller.tick(at_ms(16)), 1.0);

    controller.on_record(0, Some((2.0, 4)), at_ms(33));
    assert!(
        controller.tick(at_ms(33)) > 1.0,
        "a new connection numbers from 0"
    );
}

#[test]
fn lead_controller_update_does_not_allocate() {
    let mut controller = LeadController::new();
    let probe = AllocSnapshot::arm();
    for sequence in 0..1_000u32 {
        let now = TICK_DURATION * sequence;
        controller.on_record(sequence, Some((sequence as f32 / 100.0, 4)), now);
        std::hint::black_box(controller.tick(now));
    }
    controller.reset();
    assert_eq!(probe.allocs_since(), 0);
}

/// Host ticks between records, and ticks a record spends in flight.
const RECORD_EVERY_TICKS: u32 = 2;
const RECORD_DELAY_TICKS: u32 = 20;

/// A closed loop on the host's tick axis. Each host tick the client delivers
/// `scale` commands and the host consumes one, so depth integrates
/// `scale − 1`, plus `drift_per_tick` for clock skew. Every second tick the host
/// reports depth, quantized as the wire carries it, and the record lands 20
/// ticks later. `observe` sees each tick's depth error (depth − target).
fn run_closed_loop(
    initial_depth: f64,
    target: u8,
    drift_per_tick: f64,
    ticks: u32,
    mut observe: impl FnMut(u32, f64),
) {
    let mut controller = LeadController::new();
    let mut in_flight: VecDeque<(u32, u32, f32)> = VecDeque::new();
    let mut depth = initial_depth;
    let mut sequence = 0u32;
    for tick in 0..ticks {
        let now = TICK_DURATION * tick;
        while let Some(&(lands_at, record_sequence, reported)) = in_flight.front() {
            if lands_at > tick {
                break;
            }
            in_flight.pop_front();
            controller.on_record(record_sequence, Some((reported, target)), now);
        }
        let scale = controller.tick(now);
        assert!(in_band(scale), "tick {tick}: scale {scale}");
        depth += scale - 1.0 + drift_per_tick;
        if tick % RECORD_EVERY_TICKS == 0 {
            let reported = WireInputPlayout::new(depth as f32, target).depth_ticks();
            in_flight.push_back((tick + RECORD_DELAY_TICKS, sequence, reported));
            sequence += 1;
        }
        observe(tick, depth - f64::from(target));
    }
}

#[test]
fn lead_controller_closed_loop_converges_to_target_without_overshoot() {
    const SETTLED_BY_TICK: u32 = 1_000;
    // (initial depth, target): above and below, inside the linear range and
    // far enough out to start on the band's edge.
    for (initial_depth, target) in [(7.0, 3), (0.0, 4), (16.0, 8), (1.0, 8), (9.0, 1)] {
        let start_error = initial_depth - f64::from(target);
        let mut worst_overshoot = 0.0f64;
        let mut worst_settled = 0.0f64;
        run_closed_loop(initial_depth, target, 0.0, 3_000, |tick, error| {
            // Overshoot: error on the far side of the target from where it began.
            let past_target = -error * start_error.signum();
            worst_overshoot = worst_overshoot.max(past_target);
            if tick >= SETTLED_BY_TICK {
                worst_settled = worst_settled.max(error.abs());
            }
        });
        assert!(
            worst_overshoot < 0.5,
            "start {initial_depth} → {target}: overshoot {worst_overshoot:.4} ticks"
        );
        assert!(
            worst_settled < 0.25,
            "start {initial_depth} → {target}: {worst_settled:.4} ticks off after settling"
        );
    }
}

#[test]
fn lead_controller_closed_loop_holds_depth_under_clock_skew() {
    const SKEW_TICKS: u32 = 36_000; // ten minutes at 60 Hz
    // ±100 ppm: depth drifts by ∓1e-4 per tick without control.
    for drift_per_tick in [1.0e-4, -1.0e-4] {
        let mut worst = 0.0f64;
        run_closed_loop(4.0, 4, drift_per_tick, SKEW_TICKS, |_, error| {
            worst = worst.max(error.abs());
        });
        assert!(
            worst <= 0.05,
            "drift {drift_per_tick:+e}/tick: depth strayed {worst:.4} ticks"
        );
    }
}
