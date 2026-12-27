// The frame ledger's arithmetic, on written figures: no clock is read.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use super::*;
use StreamedDrain::{Lightmap, Probes, Sh};

const B: u32 = 7;

fn us(micros: u64) -> Duration {
    Duration::from_micros(micros)
}

fn spend(total: u64, budgeted: u64) -> DrainSpend {
    DrainSpend {
        total: us(total),
        budgeted: us(budgeted),
    }
}

fn frame(running: &[(StreamedDrain, DrainSpend)]) -> StreamingLedger<u32> {
    let mut ledger = StreamingLedger::default();
    ledger.begin_frame();
    for &(drain, spend) in running {
        ledger.record_running(drain, spend);
    }
    ledger
}

/// The next frame of `ledger`, the running level idle in it.
fn idle(mut ledger: StreamingLedger<u32>) -> StreamingLedger<u32> {
    ledger.begin_frame();
    ledger
}

// P45: SH's raised budget reads these, and nothing of a load beside.
#[test]
fn the_running_levels_drains_ahead_of_sh_sum_and_never_reach_another_frame() {
    let mut ledger = frame(&[(Lightmap, spend(700, 200)), (Probes, spend(300, 100))]);
    ledger.record_running(Sh, spend(500, 400));
    ledger.record_beside(B, Lightmap, spend(50, 10));
    assert_eq!(ledger.ahead_of_sh(), us(1_000));
    assert_eq!(idle(ledger).ahead_of_sh(), Duration::ZERO);
}

// With the running level idle, a load beside has the base budget: it is the
// least of the three from the first drain, before any fixed work is measured.
#[test]
fn an_idle_running_level_leaves_each_resources_base_budget() {
    let ledger = frame(&[]);
    for drain in StreamedDrain::ALL {
        assert_eq!(ledger.time_left(B, drain), Some(drain.share().budget));
    }
}

#[test]
fn the_time_left_is_what_the_running_level_left_of_the_budget() {
    let mut ledger = frame(&[]);
    ledger.record_beside(B, Lightmap, spend(500, 100));
    let mut ledger = idle(ledger);
    ledger.record_running(Lightmap, spend(450, 400));
    assert_eq!(ledger.time_left(B, Lightmap), Some(us(560 - 400)));
}

#[test]
fn the_time_left_is_what_the_running_level_left_of_the_share_past_the_fixed_work() {
    let mut ledger = frame(&[]);
    ledger.record_beside(B, Lightmap, spend(500, 100));
    let mut ledger = idle(ledger);
    ledger.record_running(Lightmap, spend(1_200, 100));
    assert_eq!(ledger.time_left(B, Lightmap), Some(us(1_700 - 1_200 - 400)));
}

// The ceiling counts every drain of the frame, the load beside's own too.
#[test]
fn the_time_left_is_what_the_frame_left_of_its_ceiling_past_the_fixed_work() {
    let mut ledger = frame(&[]);
    ledger.record_beside(B, Sh, spend(150, 50));
    let mut ledger = idle(ledger);
    ledger.record_running(Lightmap, spend(3_000, 0));
    ledger.record_beside(B, Probes, spend(700, 0));
    assert_eq!(ledger.time_left(B, Sh), Some(us(4_000 - 3_700 - 100)));
}

#[test]
fn no_room_for_the_fixed_work_leaves_no_drain() {
    // Of the share: 1,700 less 600 leaves 1,100, under the 1,140 allowance.
    let ledger = frame(&[(Lightmap, spend(600, 0))]);
    assert_eq!(ledger.time_left(B, Lightmap), None);
    assert!(
        ledger.time_left(B, Probes).is_some(),
        "each on its own share"
    );
    // Of the ceiling, the share untouched.
    let ledger = frame(&[(Lightmap, spend(3_700, 0))]);
    assert_eq!(ledger.time_left(B, Sh), None);
    // Room for exactly the fixed work runs it on a spent budget.
    let ledger = frame(&[(Lightmap, spend(560, 0))]);
    assert_eq!(ledger.time_left(B, Lightmap), Some(Duration::ZERO));
}

// One drain far past its share, and even past the ceiling, keeps none of the
// load's drains out of the next idle frame, nor of the rest of its own.
#[test]
fn a_slow_drain_never_locks_the_load_out_of_a_frame_the_running_level_leaves_idle() {
    let mut ledger = frame(&[]);
    for drain in StreamedDrain::ALL {
        assert!(ledger.time_left(B, drain).is_some(), "{drain:?}");
        ledger.record_beside(B, drain, spend(9_000, 0));
    }
    let ledger = idle(ledger);
    for drain in StreamedDrain::ALL {
        assert_eq!(ledger.time_left(B, drain), Some(drain.share().budget));
    }
}

#[test]
fn fixed_work_is_remembered_for_the_load_it_was_measured_on() {
    let mut ledger = frame(&[]);
    ledger.record_beside(B, Lightmap, spend(100, 0));
    let mut ledger = idle(ledger);
    ledger.record_running(Lightmap, spend(1_500, 0));
    assert_eq!(ledger.time_left(B, Lightmap), Some(us(100)));
    assert_eq!(ledger.time_left(B + 1, Lightmap), None, "never measured");
}

// GPU-sized counts and landings: the running level's first, the load beside
// the rest.
#[test]
fn the_running_levels_gpu_work_comes_out_of_the_frames_one_set_of_counts() {
    let limits = streaming_gpu_limits();
    let mut ledger = frame(&[]);
    let whole = ledger.lightmap_left(B).unwrap();
    assert!(whole.lands);
    assert_eq!(whole.repack_copies, limits.repack_copies_per_drain);
    ledger.record_lightmap_gpu(
        true,
        limits.repack_copies_per_drain - 5,
        PerPool {
            lightmap: limits.growth_layers_per_drain,
            mask: 0,
        },
    );
    let left = ledger.lightmap_left(B).unwrap();
    assert!(!left.lands, "one landing a frame");
    assert_eq!(left.repack_copies, 5);
    assert_eq!(left.growth_layers.lightmap, 0);
    assert_eq!(left.growth_layers.mask, limits.growth_layers_per_drain);

    ledger.record_probe_gpu(true, 3);
    let probes = ledger.probes_left(B).unwrap();
    assert!(!probes.lands);
    assert_eq!(probes.installs, limits.probe_installs_per_drain - 3);

    ledger.record_sh_gpu(10, 2, false);
    ledger.record_sh_gpu(5, 1, false);
    let sh = ledger.sh_left(B).unwrap();
    assert_eq!((sh.landed_bytes, sh.landed_copies), (15, 3));
    assert!(sh.zeroes, "neither asked for a job");
    ledger.record_sh_gpu(0, 0, true);
    ledger.record_sh_gpu(0, 0, false);
    assert!(!ledger.sh_left(B).unwrap().zeroes, "one job a frame");
    let ledger = idle(ledger);
    assert!(ledger.probes_left(B).unwrap().lands, "a new frame");
    assert!(ledger.sh_left(B).unwrap().zeroes);
}

// A resize step taken outside a drain costs the frame its time and teaches
// nothing of the drain: neither that it ran nor what its fixed work is.
#[test]
fn an_awaited_step_costs_the_frame_and_is_no_drain_of_the_loads() {
    let mut ledger = frame(&[]);
    ledger.record_beside(B, Lightmap, spend(100, 0));
    assert!(ledger.ran_beside(Lightmap) && !ledger.ran_beside(Sh));
    let mut ledger = idle(ledger);
    assert!(!ledger.ran_beside(Lightmap), "a new frame");
    ledger.record_awaited_step(Lightmap, us(1_000));
    assert!(!ledger.ran_beside(Lightmap));
    ledger.record_running(Lightmap, spend(1_500, 0));
    assert_eq!(ledger.time_left(B, Lightmap), Some(us(100)));
    ledger.record_running(Probes, spend(1_400, 0));
    assert_eq!(ledger.time_left(B, Lightmap), Some(Duration::ZERO));
}

#[test]
fn a_scripted_frame_counts_the_written_times_in_place_of_the_measured() {
    let mut ledger = frame(&[]);
    let mut script = ScriptedSpend::default();
    script.running[Lightmap as usize] = spend(2_000, 0);
    ledger.script(Some(script));
    ledger.record_running(Lightmap, spend(1, 1));
    assert_eq!(ledger.time_left(B, Lightmap), None);
    ledger.script(None);
    let mut ledger = idle(ledger);
    ledger.record_running(Lightmap, spend(1, 1));
    assert_eq!(ledger.ahead_of_sh(), us(1));
}
