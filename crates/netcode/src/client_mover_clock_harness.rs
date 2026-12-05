// The dual-clock jittered harness's rows: determinism, the measured report
// (AC 33) and AC 1's correction-versus-host-re-time check.
// See: context/plans/in-progress/E17--client-mover-clock-alignment/index.md
// §Acceptance · context/lib/networking.md §Testing the conditioned link

#![cfg(test)]

use super::client_mover_clock_harness_test_fixtures::{
    ClientMoverClockHarness, ClockHarnessConfig, ClockRunReport, Side, zero_delay_link,
};
use super::predict_reconcile_harness_test_fixtures::light_link;
use super::predict_reconcile_relay_link_test_fixtures::dev_links;

/// Client frames the client may take to have its input acked.
const JOIN_FRAMES_MAX: u64 = 600;
/// The measured window after the first ack: AC 1's 600 steps.
const MEASURED_FRAMES: u64 = 600;
/// Each side's frame period draws from 16.667 ms ± this.
const FRAME_JITTER_US: u64 = 1_500;
/// The mandated profile's seed (`predict_reconcile_harness_test_fixtures::mandated_link`).
const MANDATED_SEED: u64 = 0x1502;
const CLOCK_SEED: u64 = 0xE17C;

fn run(config: ClockHarnessConfig, frames: u64) -> ClientMoverClockHarness {
    let mut harness = ClientMoverClockHarness::new(config);
    harness.join(JOIN_FRAMES_MAX);
    harness.run_client_frames(frames);
    harness
}

fn zero_delay() -> ClockHarnessConfig {
    ClockHarnessConfig::jittered(
        zero_delay_link(0x2E50),
        zero_delay_link(0x2E51),
        FRAME_JITTER_US,
        CLOCK_SEED,
    )
}

fn light() -> ClockHarnessConfig {
    ClockHarnessConfig::jittered(light_link(), light_link(), FRAME_JITTER_US, CLOCK_SEED)
}

fn mandated() -> ClockHarnessConfig {
    let (to_server, to_client) = dev_links(MANDATED_SEED);
    ClockHarnessConfig::jittered(to_server, to_client, FRAME_JITTER_US, CLOCK_SEED)
}

// The harness is deterministic: the same seeds give the same frame grids, the
// same link fates and so the same counters. Each side runs its own grid: frames
// interleave and run zero, one or two ticks.
#[test]
fn client_mover_clock_harness_same_seed_gives_same_counters() {
    let a = run(mandated(), 180);
    let b = run(mandated(), 180);
    let (report_a, report_b) = (a.report(), b.report());
    assert_eq!(report_a, report_b, "same seeds, same counters");
    assert_eq!(a.ac1_rows(), b.ac1_rows());

    assert!(report_a.applied_snapshots > 0, "{report_a}");
    assert_eq!(report_a.client_frames, 180);
    assert!(
        report_a.ping_pong.applied > 0 && report_a.rotator.applied > 0,
        "both movers replicate: {report_a}"
    );
    assert!(
        !a.lift_samples.is_empty(),
        "the client draws the lift rider against its deck"
    );

    let mut grids = run(zero_delay(), 0);
    let mut host = 0;
    let mut client = 0;
    for _ in 0..240 {
        match grids.step() {
            Side::Host => host += 1,
            Side::Client => client += 1,
        }
    }
    assert!(host > 100 && client > 100, "both clocks run: {host} host, {client} client");

    let different = run(
        ClockHarnessConfig::jittered(
            dev_links(MANDATED_SEED).0,
            dev_links(MANDATED_SEED).1,
            FRAME_JITTER_US,
            CLOCK_SEED + 1,
        ),
        180,
    );
    assert_ne!(
        different.host_clock.next_frame_us(),
        a.host_clock.next_frame_us(),
        "another clock seed draws another frame grid"
    );
}

fn print_report(label: &str, report: &ClockRunReport) {
    println!("--- {label} ---\n{report}");
}

// AC 33, pre-change half (and the measurement the finished change repeats):
// corrections per snapshot for the ping-pong mover and the rotator, local pawn
// reconciles, host held/yield/trim counts, the client's lead and the
// enemy-on-lift offset, at zero delay, light_link and the mandated profile.
#[test]
#[ignore = "measurement: prints the dual-clock figures table (run with --ignored --nocapture)"]
fn client_mover_clock_measure_report() {
    for (label, config) in [
        ("zero delay", zero_delay()),
        ("light_link (32 ms one-way, no jitter or loss)", light()),
        ("mandated (dev profile 45 ms + 0..60 ms, 5% loss, seed 0x1502)", mandated()),
    ] {
        let harness = run(config, MEASURED_FRAMES);
        print_report(label, &harness.report());
        for row in harness.ac1_violations().iter().take(12) {
            println!(
                "    AC1 violation: frame {} tick {} mover {} correction {:.2} ticks, host held {} trimmed {}",
                row.client_frame,
                row.server_tick,
                row.mover_id,
                row.correction_ticks,
                row.held,
                row.trimmed
            );
        }
    }
}

// AC 1, pre-change baseline: on the jittered harness the client's movers take
// whole-tick corrections that no host hold or trim explains, because each apply
// re-predicts them to the wall-clock server-tick estimate while between applies
// they advance on the client's own ticks. Task 2's predicted-tick clock flips
// this row: it then asserts no violations.
#[test]
#[ignore = "pre-change baseline; flipped by task 2"]
fn pre_change_client_mover_corrections_include_ones_no_host_hold_or_trim_explains() {
    let mut violations = 0;
    for (label, config) in [("zero delay", zero_delay()), ("mandated", mandated())] {
        let harness = run(config, MEASURED_FRAMES);
        let report = harness.report();
        print_report(label, &report);
        violations += harness.ac1_violations().len();
    }
    assert!(
        violations > 0,
        "the pre-change client corrects movers with no host hold or trim behind them"
    );
}
