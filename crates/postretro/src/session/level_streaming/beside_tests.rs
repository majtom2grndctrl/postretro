//! A load beside the running one on frames that leave its drains no room, or
//! all of it: a drain that does not run keeps its work whole for one that
//! does, and nothing of the load's reports before its promotion.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use std::time::Duration;

use postretro_level_format::SectionId;
use postretro_level_loader::{
    LevelWorld, LightmapDrainBatch, LightmapDrainOutcome, LightmapLeft, ShStreamingMode,
};
use postretro_test_log_capture::LogCapture;

use super::test_fixture::RoomBeside;
use super::tests::accept_lightmap_batch;
use super::two_load_tests::{
    assert_no_read_repeated, install_corridor, phases, sets, sh_session, sh_world,
    step_and_install, step_batches, step_in,
};
use super::*;
use crate::lightmap_streaming::controller::BlockPhase;
use crate::lightmap_streaming::test_fixtures::{headroom, wait_until};
use crate::streaming::load::LoadRank;
use crate::streaming::request::StreamResource;

/// Skipped frames past which a rolled-back drain would have ended the load's
/// streaming.
const SKIPS: u32 = 2 * MAX_CONSECUTIVE_ROLLED_BACK_DRAINS;

fn admitted_beside(streaming: &SessionStreaming, resource: StreamResource) -> usize {
    let share = streaming.shared_drain().share(LoadRank::Beside);
    share.admission(resource).admitted
}

fn lightmap_batch(streaming: &mut SessionStreaming, set: LevelSetId) -> LightmapDrainBatch {
    let lightmap = streaming.load_mut(set).unwrap().lightmap_mut().unwrap();
    lightmap.take_drain_batch_for_renderer().expect("a batch")
}

// P68: with no room for its lightmap drain, a batch stays parked and nothing
// new is offered. Resumed, that one batch carries the targets, the next one
// every pair, and no block is read twice.
#[test]
fn a_skipped_lightmap_drain_hands_its_targets_and_pairs_over_once() {
    let (running, beside) = sets();
    let mut streaming = SessionStreaming::default();
    streaming.install_empty(LoadRank::Running, running);
    let log = install_corridor(&mut streaming, LoadRank::Beside, beside, 64);
    let loads = [(running, false), (beside, true)];
    wait_until("the mandatory pairs ready", || {
        step_in(&mut streaming, &loads, RoomBeside::NONE);
        let phases = phases(streaming.load(beside).unwrap());
        phases[..3].iter().all(|phase| *phase == BlockPhase::Ready)
    });
    for _ in 0..SKIPS {
        step_in(&mut streaming, &loads, RoomBeside::NONE);
        assert_eq!(
            admitted_beside(&streaming, StreamResource::LightmapBlock),
            0
        );
    }

    let targets = lightmap_batch(&mut streaming, beside);
    assert!(
        targets.target_reset.is_some(),
        "the first batch, still whole"
    );
    assert!(
        targets.ready.is_empty(),
        "no pair joined it while it waited"
    );
    accept_lightmap_batch(streaming.load_mut(beside).unwrap(), &targets);
    step_in(&mut streaming, &loads, RoomBeside::whole());
    let mut pairs = lightmap_batch(&mut streaming, beside);
    assert!(pairs.target_reset.is_none() && pairs.target_set.is_empty());
    pairs.ready.sort_unstable_by_key(|pair| pair.block);
    let blocks: Vec<u32> = pairs.ready.iter().map(|pair| pair.block).collect();
    assert_eq!(blocks, [0, 1, 2]);
    assert_no_read_repeated(&log);
}

// P68, for SH: its admitted cluster waits without its batch, charged in the
// drain that admitted it and in no other, and the batch that does run carries
// the target change the skipped ones never sent.
#[test]
fn a_skipped_sh_drain_hands_its_targets_and_clusters_over_once() {
    let (running, beside) = sets();
    let (_temp, world) = sh_world();
    let source = world.sh_stream_manifest().unwrap().read_counters().clone();
    let read = || source.section_bytes(SectionId::ClusterShPayloads as u32);
    let mut streaming = SessionStreaming::default();
    streaming.install_empty(LoadRank::Running, running);
    let level = streaming.install_empty(LoadRank::Beside, beside);
    level.install_sh(sh_session(&world, ShStreamingMode::Async));
    let loads = [(running, false), (beside, true)];
    let mut charged = 0;
    wait_until("the cluster admitted", || {
        let batches = step_batches(&mut streaming, &loads, RoomBeside::NONE);
        assert!(batches.iter().all(Option::is_none), "the drain is skipped");
        charged += admitted_beside(&streaming, StreamResource::Sh);
        charged > 0
    });
    let bytes_read = read();
    for _ in 0..SKIPS {
        step_in(&mut streaming, &loads, RoomBeside::NONE);
        charged += admitted_beside(&streaming, StreamResource::Sh);
    }

    let [_, resumed] = step_batches(&mut streaming, &loads, RoomBeside::whole());
    let batch = resumed.expect("the drain runs").batch;
    charged += admitted_beside(&streaming, StreamResource::Sh);
    let ready: Vec<u32> = batch.ready.iter().map(|p| p.chunk.cluster_id).collect();
    assert_eq!(ready, [0]);
    assert_eq!(charged, 1, "charged once");
    assert!(batch.target_reset.is_some(), "the change no batch had sent");
    let sh = streaming.load_mut(beside).unwrap().sh_mut().unwrap();
    sh.accept_drain_for_test(&batch).unwrap();

    let [_, next] = step_batches(&mut streaming, &loads, RoomBeside::whole());
    let next = next.expect("SH answers every frame").batch;
    assert!(next.target_reset.is_none() && next.target_add.is_empty());
    assert!(next.ready.is_empty());
    assert_eq!(read(), bytes_read, "nothing read again");
}

// P13: only a settle behind a loading screen lifts its drains' bounds. One
// beside a running level settles on what that level leaves, though it demands
// what a settle demands.
#[test]
fn a_settle_lifts_its_drains_bounds_only_with_no_other_load() {
    let (running, beside) = sets();
    for with_running in [false, true] {
        let (_temp, world) = sh_world();
        let mut streaming = SessionStreaming::default();
        if with_running {
            streaming.install_empty(LoadRank::Running, running);
        }
        install_corridor(&mut streaming, LoadRank::Beside, beside, 64);
        let level = streaming.load_mut(beside).unwrap();
        level.install_sh(sh_session(&world, ShStreamingMode::Async));
        // A lightmap drain that does not run leaves its batch as the step
        // made it.
        let room = RoomBeside {
            lightmap: None,
            ..RoomBeside::whole()
        };
        let batches = step_batches(&mut streaming, &[(beside, true)], room);
        let sh = batches.into_iter().flatten().next().expect("SH drains");
        let lightmap = lightmap_batch(&mut streaming, beside);
        assert_eq!(
            [sh.batch.bounds.lifted(), lightmap.bounds.lifted()],
            [!with_running; 2],
            "beside a running load: {with_running}"
        );
    }
}

/// One frame at `seconds` whose lightmap and SH figures reach their log
/// windows, as a drawn or held frame's do.
fn logged_frame(streaming: &mut SessionStreaming, loads: &[(LevelSetId, bool)], seconds: f64) {
    streaming.set_clock(seconds);
    step_and_install(streaming, loads);
    let &(set, _) = loads.last().unwrap();
    let level = streaming.load_mut(set).unwrap();
    let lightmap = level.lightmap_mut().unwrap();
    lightmap.finish_frame(None, || None, seconds);
    let sh = level.sh_mut().unwrap();
    sh.refresh_diagnostics(None, None).unwrap();
}

/// Frames at `seconds` until the last of `loads` settled with no read out: one
/// landing after the promotion would give the first window something more.
fn settle_logged(streaming: &mut SessionStreaming, loads: &[(LevelSetId, bool)], seconds: f64) {
    let &(set, _) = loads.last().unwrap();
    wait_until("the settle, with no read out", || {
        logged_frame(streaming, loads, seconds);
        let level = streaming.load(set).unwrap();
        let lightmap = level.lightmap().unwrap().controller();
        let sh = level.sh().unwrap().controller();
        level.settle_report().settled() && lightmap.permits_in_use() + sh.permits_in_use() == 0
    });
}

/// A load at [`LoadRank::Beside`] that streams both logged resources.
fn install_logged(streaming: &mut SessionStreaming, set: LevelSetId, world: &LevelWorld) {
    install_corridor(streaming, LoadRank::Beside, set, 64);
    let level = streaming.load_mut(set).unwrap();
    level.install_sh(sh_session(world, ShStreamingMode::Async));
}

// A load beside the running one closes no log window, however long it
// streams; its first ones open at its promotion, over what its settle did.
#[test]
fn a_load_beside_logs_no_window_before_its_promotion() {
    let (running, beside) = sets();
    let (_temp, world) = sh_world();
    let mut streaming = SessionStreaming::default();
    streaming.install_empty(LoadRank::Running, running);
    install_logged(&mut streaming, beside, &world);
    let capture = LogCapture::start();
    let silent = || {
        capture.assert_not_logged(log::Level::Info, "[Lightmap streaming] last");
        capture.assert_not_logged(log::Level::Info, "[SH streaming] last");
    };
    let loads = [(running, false), (beside, true)];
    settle_logged(&mut streaming, &loads, 0.0);
    logged_frame(&mut streaming, &loads, 100.0);
    silent();

    streaming.release(running);
    streaming.promote(beside);
    for seconds in [104.0, 110.0] {
        logged_frame(&mut streaming, &[(beside, true)], seconds);
    }
    silent();
}

// A load that had every frame to itself reports its settle: its first windows
// run from its first drain over all it read and installed.
#[test]
fn a_load_that_settles_alone_reports_its_settle_in_its_first_windows() {
    let (_, set) = sets();
    let (_temp, world) = sh_world();
    let mut streaming = SessionStreaming::default();
    install_logged(&mut streaming, set, &world);
    let capture = LogCapture::start();
    settle_logged(&mut streaming, &[(set, true)], 100.0);
    logged_frame(&mut streaming, &[(set, true)], 107.0);
    capture.assert_not_logged(log::Level::Info, " streaming] last");

    streaming.promote(set);
    logged_frame(&mut streaming, &[(set, false)], 108.0);
    let level = streaming.load(set).unwrap();
    let lightmap = level.lightmap().unwrap().controller().counters();
    let sh = level.sh().unwrap().controller().report_snapshot().counters;
    assert!(lightmap.installs > 0 && sh.installs > 0);
    let installs = |count| format!("{count} installs");
    for (line, count) in [
        ("[Lightmap streaming] last 8.0 s:", lightmap.installs),
        ("[SH streaming] last 8.0 s: 1 reads", sh.installs),
    ] {
        capture.assert_logged_once(log::Level::Info, line);
        let records = capture.records();
        let record = records.iter().find(|record| record.message.contains(line));
        assert!(record.unwrap().message.contains(&installs(count)), "{line}");
    }
}

// Each frame path that streams runs the running level's SH drain, its last,
// before the drains of a load beside it: those ask what it left.
#[test]
fn every_frame_path_drains_the_load_beside_after_the_running_levels_sh() {
    let paths = [
        ("play", include_str!("../../frame_loop/streaming_step.rs")),
        ("held", include_str!("../../startup/held_frame.rs")),
    ];
    for (path, source) in paths {
        let at = |call: &str| {
            let found: Vec<usize> = source.match_indices(call).map(|(at, _)| at).collect();
            assert_eq!(found.len(), 1, "{path}: {call}");
            found[0]
        };
        assert!(
            at("drain_sh_streaming(") < at("step.beside"),
            "{path}: the running level's SH drain comes first"
        );
    }
}

// A hold's waiters may not be cut, so on a frame with no time left to place
// them their batch stays parked whole; one with time takes it.
#[test]
fn a_batch_with_a_holds_waiters_runs_only_with_time_left() {
    let (running, beside) = sets();
    let mut streaming = SessionStreaming::default();
    streaming.install_empty(LoadRank::Running, running);
    install_corridor(&mut streaming, LoadRank::Beside, beside, 64);
    let loads = [(running, false), (beside, true)];
    let mut pairs = None;
    wait_until("a batch with pairs", || {
        step_in(&mut streaming, &loads, RoomBeside::whole());
        let batch = lightmap_batch(&mut streaming, beside);
        if batch.ready.is_empty() {
            accept_lightmap_batch(streaming.load_mut(beside).unwrap(), &batch);
            return false;
        }
        pairs = Some(batch);
        true
    });
    // The renderer begins a hold, every pair waiting it out, then ends it.
    let mut deferred = pairs.unwrap().ready;
    let waiting = deferred.len();
    for held in [true, false] {
        let lightmap = streaming.load_mut(beside).unwrap().lightmap_mut().unwrap();
        let outcome = LightmapDrainOutcome {
            target_units_applied: lightmap.controller().units_sent(),
            deferred: std::mem::take(&mut deferred),
            pool: headroom(8),
            held,
            ..LightmapDrainOutcome::default()
        };
        lightmap.apply_outcome(outcome).unwrap();
        step_in(&mut streaming, &loads, RoomBeside::NONE);
        if held {
            let slice = lightmap_batch(&mut streaming, beside);
            assert!(slice.ready.is_empty(), "the hold's next slice");
        }
    }

    let lightmap = streaming.load_mut(beside).unwrap().lightmap_mut().unwrap();
    let whole = RoomBeside::whole().lightmap.unwrap();
    let spent = LightmapLeft {
        time: Duration::ZERO,
        ..whole
    };
    assert!(!lightmap.bound_parked_batch(spent), "it stays parked");
    assert!(lightmap.bound_parked_batch(whole));
    let batch = lightmap.take_drain_batch_for_renderer().unwrap();
    assert_eq!(batch.waiters.len(), waiting);
}
