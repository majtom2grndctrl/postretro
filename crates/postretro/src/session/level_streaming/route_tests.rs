//! A level's routes on the session's threads: when they start, that they
//! outlive a level, and one session replaced beside another.
//! See: context/lib/testing_guide.md

use std::collections::HashSet;
use std::sync::Arc;
use std::thread::ThreadId;

use postretro_level_loader::ShStreamingMode;
use postretro_visibility::VisibleCells;

use super::test_fixture::{OneLoadFrame, RunningLoad};
use super::tests::renderer_installs_lightmap_batch;
use super::*;
use crate::lightmap_streaming::source::LightmapBlockSource;
use crate::lightmap_streaming::test_fixtures::*;
use crate::session::lightmap_residency::LightmapStreamingSession;
use crate::session::sh_residency::{ShStreamingSession, sync_manifest_test_fixture};
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::cluster_hints::ClusterHints;
use crate::streaming::read_gate_test_fixture::ReleaseOnDrop;

fn frame<'a>(cells: &'a VisibleCells, cpu: &'a StageFrame<StreamingStage>) -> OneLoadFrame<'a> {
    OneLoadFrame {
        visible_cells: cells,
        main_visible_cells: cells,
        sh_visible_cells: cells,
        camera_cell: Some(0),
        path: PORTAL,
        monotonic_seconds: 0.0,
        settling: false,
        cpu,
    }
}

fn sh_session(
    manifest: &Arc<postretro_level_loader::ShStreamManifest>,
    mode: ShStreamingMode,
) -> ShStreamingSession {
    let hints = Arc::new(ClusterHints::decode(manifest.cluster_directory()).unwrap());
    let mut session = ShStreamingSession::from_manifest(Arc::clone(manifest), hints).unwrap();
    session.set_mode_for_test(mode);
    session
}

fn install_corridor(level: &mut LevelStreaming, log: &Arc<ReadLog>) {
    let source = TestBlockSource::with_log(corridor_blocks(64, true), Arc::clone(log));
    let session = LightmapStreamingSession::with_source(
        source as Arc<dyn LightmapBlockSource>,
        &corridor_set(),
        None,
    );
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(session.unwrap());
}

// A classic level that streams nothing, or streams SH on the frame thread
// alone, starts neither the issuer nor the pool.
#[test]
fn a_level_that_streams_nothing_async_starts_no_thread() {
    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = world.sh_stream_manifest().expect("id 50 streams");
    let cells = VisibleCells::Culled(vec![0]);
    let cpu = StageFrame::default();
    let mut level = RunningLoad::default();
    for sh in [None, Some(sh_session(manifest, ShStreamingMode::SyncProof))] {
        if let Some(sh) = sh {
            level.install_sh(sh);
        }
        level.prepare_drains(None, frame(&cells, &cpu)).unwrap();
        level.next_level(LevelSetId::for_test(1));
        assert!(!level.streaming.io.is_started());
    }
}

// Unload retires the level's routes alone: later levels read on the threads
// the first one started, the issuer's reader and its stand-by.
#[test]
fn consecutive_levels_read_on_the_same_threads() {
    let log = Arc::new(ReadLog::default());
    let set = corridor_set();
    let cells = VisibleCells::Culled(Vec::new());
    let cpu = StageFrame::default();
    let mut level = RunningLoad::default();
    for loads in 1..=6 {
        install_corridor(&mut level, &log);
        level
            .prepare_drains(Some(&set), frame(&cells, &cpu))
            .unwrap();
        // Camera 0's three mandatory pairs, two halves each.
        log.wait_for_reads(6 * loads);
        level.next_level(LevelSetId::for_test(loads as u64 + 1));
    }
    let reads = log.reads.lock().unwrap();
    let threads: HashSet<ThreadId> = reads.iter().map(|(_, _, thread)| *thread).collect();
    assert!(threads.len() <= 2, "{} threads read", threads.len());
}

// SH's mode changes while a lightmap read is in flight: that read completes
// and the lightmap's queue goes on, with no read repeated.
#[test]
fn an_sh_mode_change_leaves_the_lightmaps_reads_in_flight() {
    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = world.sh_stream_manifest().expect("id 50 streams");
    let log = Arc::new(ReadLog::default());
    let set = corridor_set();
    let cells = VisibleCells::Culled(vec![0]);
    let cpu = StageFrame::default();
    let mut level = RunningLoad::default();
    install_corridor(&mut level, &log);
    let held = corridor_blocks(64, true)[0].lightmap.start;
    let _open = ReleaseOnDrop(&log.gate);
    log.gate.hold(held);
    level.install_sh(sh_session(manifest, ShStreamingMode::Async));
    let step = |level: &mut RunningLoad| {
        let batch = level
            .prepare_drains(Some(&set), frame(&cells, &cpu))
            .unwrap();
        let sh = level.sh_mut().unwrap();
        sh.accept_drain_for_test(&batch).unwrap();
    };
    step(&mut level);
    log.wait_for_reads(1);
    let permits = level.lightmap().unwrap().controller().permits_in_use();
    assert_eq!(permits, 3, "camera 0's mandatory pairs");

    level.install_sh(sh_session(manifest, ShStreamingMode::Async));
    step(&mut level);
    assert_eq!(
        level.lightmap().unwrap().controller().permits_in_use(),
        permits
    );
    log.gate.release(held);
    let mut installed = Vec::new();
    wait_until("the three pairs installed", || {
        installed.extend(renderer_installs_lightmap_batch(&mut level));
        step(&mut level);
        installed.len() >= 3
    });
    for block in &corridor_blocks(64, true)[..3] {
        assert_eq!(log.reads_at(block.lightmap.start), 1, "no read repeated");
    }
}
