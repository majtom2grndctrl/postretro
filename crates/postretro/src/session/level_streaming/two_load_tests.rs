//! Two loads on one session owner: they step side by side over one issuer and
//! one budget, and nothing done to one reaches the other's sessions, permits,
//! residency or reads.
//! See: context/lib/rendering_pipeline.md §4 · context/lib/testing_guide.md

use std::num::NonZeroU64;
use std::sync::Arc;

use postretro_level_loader::{LevelWorld, ShStreamingMode};
use postretro_renderer::LightmapResidencyDrainError;

use super::test_fixture::{OneLoadFrame, RoomBeside};
use super::tests::renderer_installs_lightmap_batch;
use super::*;
use crate::lightmap_streaming::controller::BlockPhase;
use crate::lightmap_streaming::source::LightmapBlockSource;
use crate::lightmap_streaming::test_fixtures::*;
use crate::session::lightmap_residency::LightmapStreamingSession;
use crate::session::sh_residency::{ShStreamingSession, sync_manifest_test_fixture};
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::cluster_hints::ClusterHints;
use crate::streaming::drain_budget::{
    MAX_INSTALL_DECODED_BYTES_PER_DRAIN, SETTLING_INSTALL_DECODED_BYTES_PER_DRAIN,
};
use crate::streaming::load::LoadRank;
use crate::streaming::read_gate_test_fixture::ReleaseOnDrop;
use crate::streaming::request::StreamResource;

/// The set the load installed running fills, and the one installed beside it.
pub(super) fn sets() -> (LevelSetId, LevelSetId) {
    (LevelSetId::for_test(1), LevelSetId::for_test(2))
}

/// A load over the corridor, every block a pair of `half` bytes per half, its
/// reads logged and gated by the returned log.
pub(super) fn install_corridor(
    streaming: &mut SessionStreaming,
    rank: LoadRank,
    set: LevelSetId,
    half: u64,
) -> Arc<ReadLog> {
    let log = Arc::new(ReadLog::default());
    let source = TestBlockSource::with_log(corridor_blocks(half, true), Arc::clone(&log));
    let session = LightmapStreamingSession::with_source(
        source as Arc<dyn LightmapBlockSource>,
        &corridor_set(),
        None,
    );
    let level = streaming.install_empty(rank, set);
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(session.unwrap());
    log
}

pub(super) fn sh_world() -> (tempfile::TempDir, LevelWorld) {
    let (temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    (temp, world)
}

pub(super) fn sh_session(world: &LevelWorld, mode: ShStreamingMode) -> ShStreamingSession {
    let manifest = world.sh_stream_manifest().expect("id 50 streams");
    let hints = Arc::new(ClusterHints::decode(manifest.cluster_directory()).unwrap());
    let mut session = ShStreamingSession::from_manifest(Arc::clone(manifest), hints).unwrap();
    session.set_mode_for_test(mode);
    session
}

/// One frame's step of each of `loads` (its set, and whether it settles), in
/// that order, every camera in cell 0 drawing cell 0. A renderer that takes
/// every SH cluster it is handed answers at once; the lightmap batches wait.
/// The sets that had an SH batch, in the step's order.
fn step(streaming: &mut SessionStreaming, loads: &[(LevelSetId, bool)]) -> Vec<LevelSetId> {
    step_in(streaming, loads, RoomBeside::whole())
}

/// [`step`], a load beside the running one on `room`.
pub(super) fn step_in(
    streaming: &mut SessionStreaming,
    loads: &[(LevelSetId, bool)],
    room: RoomBeside,
) -> Vec<LevelSetId> {
    step_batches(streaming, loads, room)
        .into_iter()
        .flatten()
        .map(|ShLoadBatch { set, batch }| {
            let sh = streaming.load_mut(set).unwrap().sh_mut().unwrap();
            sh.accept_drain_for_test(&batch).unwrap();
            set
        })
        .collect()
}

/// [`step_in`], the SH batches as the step returned them, unanswered.
pub(super) fn step_batches(
    streaming: &mut SessionStreaming,
    loads: &[(LevelSetId, bool)],
    room: RoomBeside,
) -> [Option<ShLoadBatch>; 2] {
    let residency_set = corridor_set();
    let cells = VisibleCells::Culled(vec![0]);
    let cpu = StageFrame::default();
    let frame = OneLoadFrame {
        visible_cells: &cells,
        main_visible_cells: &cells,
        sh_visible_cells: &cells,
        camera_cell: Some(0),
        path: PORTAL,
        monotonic_seconds: 0.0,
        settling: false,
        cpu: &cpu,
    };
    let frames = loads
        .iter()
        .map(|&(set, settling)| OneLoadFrame { settling, ..frame }.load(set, Some(&residency_set)));
    streaming.step_without_renderer(&cpu, frames, room).unwrap()
}

/// [`step`], then a renderer that installs both lightmap batches.
pub(super) fn step_and_install(streaming: &mut SessionStreaming, loads: &[(LevelSetId, bool)]) {
    step(streaming, loads);
    for &(set, _) in loads {
        if let Some(level) = streaming.load_mut(set)
            && level.lightmap().is_some()
        {
            renderer_installs_lightmap_batch(level);
        }
    }
}

pub(super) fn phases(level: &LevelStreaming) -> Vec<BlockPhase> {
    let controller = level.lightmap().unwrap().controller();
    (0..7).map(|block| controller.phase(block)).collect()
}

/// Everything of a load another load's coming or going must leave alone.
#[derive(Debug, PartialEq)]
struct LoadState {
    generation: u64,
    permits: usize,
    in_hand_bytes: u64,
    phases: Vec<BlockPhase>,
    settle_set: Option<usize>,
    unsettled: Option<usize>,
    lead: u32,
}

fn state(streaming: &SessionStreaming, set: LevelSetId) -> LoadState {
    let level = streaming.load(set).expect("the load streams");
    let lightmap = level.lightmap().unwrap();
    LoadState {
        generation: lightmap.controller().generation(),
        permits: lightmap.controller().permits_in_use(),
        in_hand_bytes: lightmap.controller().in_hand_bytes(),
        phases: phases(level),
        settle_set: lightmap.settle_set_blocks(),
        unsettled: lightmap.unsettled_blocks(),
        lead: level.cell_demand().unwrap().lead(),
    }
}

/// The first block's lightmap half: the read every hold below blocks on.
fn held_read() -> u64 {
    corridor_blocks(64, true)[0].lightmap.start
}

/// No half of any block was read twice.
pub(super) fn assert_no_read_repeated(log: &ReadLog) {
    for spec in corridor_blocks(64, true) {
        let shadowmask = spec.shadowmask.clone().unwrap().start;
        for offset in [spec.lightmap.start, shadowmask] {
            assert!(log.reads_at(offset) <= 1, "read {offset} repeated");
        }
    }
}

fn installed(level: &LevelStreaming, blocks: &[usize]) -> bool {
    let phases = phases(level);
    blocks
        .iter()
        .all(|&block| phases[block] == BlockPhase::Installed)
}

// Both loads stream to their settle sets from one step a frame, and the SH
// batches come back running first though the caller names the beside load
// first.
#[test]
fn two_loads_settle_side_by_side_from_one_step_a_frame() {
    let (running, beside) = sets();
    let (_temp, world) = sh_world();
    let mut streaming = SessionStreaming::default();
    for (rank, set) in [(LoadRank::Running, running), (LoadRank::Beside, beside)] {
        install_corridor(&mut streaming, rank, set, 64);
        let level = streaming.load_mut(set).unwrap();
        level.install_sh(sh_session(&world, ShStreamingMode::Async));
    }
    wait_until("both loads settle", || {
        let order = step(&mut streaming, &[(beside, true), (running, false)]);
        assert_eq!(order, [running, beside]);
        for set in [running, beside] {
            renderer_installs_lightmap_batch(streaming.load_mut(set).unwrap());
        }
        [running, beside]
            .iter()
            .all(|&set| streaming.load(set).unwrap().settle_report().settled())
    });
    for set in [running, beside] {
        let level = streaming.load(set).unwrap();
        assert!(installed(level, &[0, 1, 2]), "{set:?}");
        assert!(level.sh().unwrap().all_targets_sampleable(), "{set:?}");
    }
}

// P24: the running load's reads are in flight, the issuer held in one, while
// a second load installs, submits reads of its own and goes. The running load
// keeps every permit and phase, and its reads then complete once each.
#[test]
fn a_beside_load_comes_and_goes_with_the_running_loads_reads_in_flight() {
    let (running, beside) = sets();
    let mut streaming = SessionStreaming::default();
    let log = install_corridor(&mut streaming, LoadRank::Running, running, 64);
    let _open = ReleaseOnDrop(&log.gate);
    log.gate.hold(held_read());
    // Its mandatory reads go out in one frame and its prefetch in the next.
    for _ in 0..2 {
        step_and_install(&mut streaming, &[(running, false)]);
    }
    log.wait_for_reads(1);
    let before = state(&streaming, running);
    assert_eq!(before.permits, 5, "every read it wants in flight");

    install_corridor(&mut streaming, LoadRank::Beside, beside, 64);
    assert_eq!(state(&streaming, running), before, "at the install");
    step_and_install(&mut streaming, &[(running, false), (beside, true)]);
    assert!(state(&streaming, beside).permits > 0, "it reads too");
    assert_eq!(state(&streaming, running), before, "while both step");

    streaming.release(beside);
    assert!(streaming.load(beside).is_none());
    assert_eq!(state(&streaming, running), before, "at the release");

    log.gate.release(held_read());
    wait_until("the running load's pairs", || {
        step_and_install(&mut streaming, &[(running, false)]);
        installed(streaming.running().unwrap(), &[0, 1, 2])
    });
    assert_eq!(state(&streaming, running).generation, before.generation);
    assert_no_read_repeated(&log);
}

// P24: a whole settle beside it evicts, re-reads and re-ranks nothing of a
// running load that has all it wants.
#[test]
fn a_beside_loads_settle_leaves_a_settled_running_loads_residency() {
    let (running, beside) = sets();
    let mut streaming = SessionStreaming::default();
    let log = install_corridor(&mut streaming, LoadRank::Running, running, 64);
    wait_until("the running load's pairs, prefetch and all", || {
        step_and_install(&mut streaming, &[(running, false)]);
        installed(streaming.running().unwrap(), &[0, 1, 2, 3, 4])
    });
    let (before, reads) = (state(&streaming, running), log.count());
    install_corridor(&mut streaming, LoadRank::Beside, beside, 64);
    wait_until("the beside load settles", || {
        step_and_install(&mut streaming, &[(running, false), (beside, true)]);
        assert_eq!(state(&streaming, running), before);
        let beside = streaming.load(beside).unwrap();
        beside.settle_report().settled()
    });
    streaming.release(beside);
    step_and_install(&mut streaming, &[(running, false)]);
    assert_eq!(state(&streaming, running), before);
    assert_eq!(log.count(), reads, "nothing read again");
}

// P24, the other way: the running load goes and the beside load is promoted
// with its reads in flight. It keeps its sessions, permits and demand, streams
// on under the running rank, and reads nothing again.
#[test]
fn a_promoted_load_carries_on_with_its_reads_in_flight() {
    let (running, beside) = sets();
    let (_temp, world) = sh_world();
    let mut streaming = SessionStreaming::default();
    install_corridor(&mut streaming, LoadRank::Running, running, 64);
    let log = install_corridor(&mut streaming, LoadRank::Beside, beside, 64);
    let level = streaming.load_mut(beside).unwrap();
    level.install_sh(sh_session(&world, ShStreamingMode::Async));
    let sh_generation = level.sh().unwrap().generation();
    let _open = ReleaseOnDrop(&log.gate);
    log.gate.hold(held_read());
    step_and_install(&mut streaming, &[(running, false), (beside, true)]);
    log.wait_for_reads(1);
    let before = state(&streaming, beside);
    assert!(before.permits > 0, "reads in flight");

    streaming.release(running);
    assert_eq!(state(&streaming, beside), before, "at the release");
    streaming.promote(beside);
    assert_eq!(state(&streaming, beside), before, "at the promotion");
    assert_eq!(streaming.running().map(LevelStreaming::set), Some(beside));

    log.gate.release(held_read());
    wait_until("the promoted load's pairs", || {
        step_and_install(&mut streaming, &[(beside, false)]);
        installed(streaming.running().unwrap(), &[0, 1, 2])
    });
    let sh = streaming.running().unwrap().sh().unwrap();
    assert_eq!(sh.generation(), sh_generation, "SH's session is the same");
    assert_eq!(state(&streaming, beside).generation, before.generation);
    assert_no_read_repeated(&log);
}

/// Steps until every one of `loads`' mandatory pairs is read, decoded and
/// waiting, no renderer answer having let one be offered; then answers, so the
/// next step offers them all.
fn hold_until_ready(streaming: &mut SessionStreaming, loads: &[(LevelSetId, bool)], pairs: usize) {
    wait_until("the mandatory pairs ready", || {
        step(streaming, loads);
        loads.iter().all(|&(set, _)| {
            let phases = phases(streaming.load(set).unwrap());
            let ready = |phase: &&BlockPhase| **phase == BlockPhase::Ready;
            phases.iter().filter(ready).count() == pairs
        })
    });
    for &(set, _) in loads {
        let taken = renderer_installs_lightmap_batch(streaming.load_mut(set).unwrap());
        assert!(taken.is_empty(), "the parked batch carried no pair");
    }
}

fn admitted(streaming: &SessionStreaming, rank: LoadRank) -> usize {
    let share = streaming.shared_drain().share(rank);
    share.admission(StreamResource::LightmapBlock).admitted
}

// With room for one pair a drain, the beside load installs nothing until the
// running load's last mandatory pair is in: what it offers takes no part of
// the running load's admission.
#[test]
fn the_running_loads_mandatory_pairs_install_before_any_of_the_beside_loads() {
    let (running, beside) = sets();
    let mut streaming = SessionStreaming::default();
    streaming.set_play_drain_cap_override(NonZeroU64::new(1));
    for (rank, set) in [(LoadRank::Running, running), (LoadRank::Beside, beside)] {
        install_corridor(&mut streaming, rank, set, 64);
    }
    let loads = [(running, false), (beside, true)];
    hold_until_ready(&mut streaming, &loads, 3);
    for drain in 0..6 {
        step_and_install(&mut streaming, &loads);
        let expected = if drain < 3 { (1, 0) } else { (0, 1) };
        assert_eq!(
            (
                admitted(&streaming, LoadRank::Running),
                admitted(&streaming, LoadRank::Beside),
            ),
            expected,
            "drain {drain}"
        );
    }
}

// A load that settles alone, behind a loading screen, drains to the settling
// budget; one that settles beside a running level drains to play's.
#[test]
fn a_settle_beside_a_running_load_drains_to_the_play_budget() {
    let (running, beside) = sets();
    // Three mandatory 4 MiB pairs.
    let pair = 4 * MIB;
    const { assert!(3 * 4 * MIB <= SETTLING_INSTALL_DECODED_BYTES_PER_DRAIN) };
    let play = (MAX_INSTALL_DECODED_BYTES_PER_DRAIN / pair) as usize;
    for (with_running, expected) in [(false, 3), (true, play)] {
        let mut streaming = SessionStreaming::default();
        if with_running {
            streaming.install_empty(LoadRank::Running, running);
        }
        install_corridor(&mut streaming, LoadRank::Beside, beside, pair / 2);
        let loads = [(beside, true)];
        hold_until_ready(&mut streaming, &loads, 3);
        step(&mut streaming, &loads);
        let admitted = admitted(&streaming, LoadRank::Beside);
        assert_eq!(admitted, expected, "beside a running load: {with_running}");
    }
}

// SH restarts in the beside load alone when its mode changes; the running
// load's SH and lightmap sessions keep their generations.
#[test]
fn an_sh_mode_change_in_one_load_leaves_the_others_sessions() {
    let (running, beside) = sets();
    let (_temp, world) = sh_world();
    let manifest = world.sh_stream_manifest().unwrap();
    let mut streaming = SessionStreaming::default();
    for (rank, set) in [(LoadRank::Running, running), (LoadRank::Beside, beside)] {
        install_corridor(&mut streaming, rank, set, 64);
        let level = streaming.load_mut(set).unwrap();
        level.install_sh(sh_session(&world, ShStreamingMode::SyncProof));
    }
    step_and_install(&mut streaming, &[(running, false), (beside, true)]);
    let sh_generation = |streaming: &SessionStreaming, set| {
        let sh = streaming.load(set).unwrap().sh().unwrap();
        sh.generation()
    };
    let before = [running, beside].map(|set| sh_generation(&streaming, set));

    // The beside level's own mode change; it streams no lightmap of a PRL's,
    // so only its SH session is wanted.
    streaming
        .load_mut(beside)
        .unwrap()
        .ensure_sessions(
            WantedStreaming {
                sh: Some((manifest, ShStreamingMode::Async)),
                lightmap: None,
                cluster_directory: world.cluster_directory(),
                residency_set: None,
                probe: None,
            },
            |_, mode, _, set| {
                assert_eq!(set, beside);
                Ok(sh_session(&world, mode))
            },
        )
        .unwrap();
    let after = [running, beside].map(|set| sh_generation(&streaming, set));
    assert_eq!(after[0], before[0]);
    assert_ne!(after[1], before[1]);
    assert!(streaming.running().unwrap().lightmap().is_some());
    let sh = streaming.running().unwrap().sh().unwrap();
    assert!(sh.is_for(manifest, ShStreamingMode::SyncProof));
}

// A renderer that streams no lightmap for one load's set ends that load's
// lightmap alone, whichever load it is.
#[test]
fn one_loads_lightmap_decline_leaves_the_others_streaming() {
    let (running, beside) = sets();
    for (declines, other) in [(running, beside), (beside, running)] {
        let mut streaming = SessionStreaming::default();
        for (rank, set) in [(LoadRank::Running, running), (LoadRank::Beside, beside)] {
            install_corridor(&mut streaming, rank, set, 64);
        }
        let loads = [(running, false), (beside, true)];
        step(&mut streaming, &loads);
        let level = streaming.load_mut(declines).unwrap();
        level
            .lightmap_mut()
            .unwrap()
            .take_drain_batch_for_renderer()
            .unwrap();
        level
            .apply_lightmap_drain(Err(LightmapResidencyDrainError::NotStreaming))
            .unwrap();
        assert!(level.lightmap().is_none());
        renderer_installs_lightmap_batch(streaming.load_mut(other).unwrap());
        wait_until("the other load's pairs", || {
            step_and_install(&mut streaming, &loads);
            installed(streaming.load(other).unwrap(), &[0, 1, 2])
        });
    }
}

// A load no frame names keeps its sessions, permits and reads for the frame
// that names it again.
#[test]
fn a_frame_that_names_no_load_releases_nothing() {
    let (running, _) = sets();
    let mut streaming = SessionStreaming::default();
    let log = install_corridor(&mut streaming, LoadRank::Running, running, 64);
    let _open = ReleaseOnDrop(&log.gate);
    log.gate.hold(held_read());
    step_and_install(&mut streaming, &[(running, false)]);
    let before = state(&streaming, running);
    step(&mut streaming, &[]);
    assert_eq!(state(&streaming, running), before);
    log.gate.release(held_read());
    wait_until("the load's pairs", || {
        step_and_install(&mut streaming, &[(running, false)]);
        installed(streaming.running().unwrap(), &[0, 1, 2])
    });
    assert_no_read_repeated(&log);
}

#[test]
fn a_frame_naming_a_set_no_load_fills_is_an_error() {
    let mut streaming = SessionStreaming::default();
    let cells = VisibleCells::DrawAll;
    let cpu = StageFrame::default();
    let frame = OneLoadFrame {
        visible_cells: &cells,
        main_visible_cells: &cells,
        sh_visible_cells: &cells,
        camera_cell: None,
        path: PORTAL,
        monotonic_seconds: 0.0,
        settling: false,
        cpu: &cpu,
    };
    let load = frame.load(LevelSetId::for_test(9), None);
    let error = streaming
        .prepare_drains(&cpu, std::iter::once(load))
        .unwrap_err();
    assert!(error.to_string().contains("no installed load fills"));
}

// Each load's sessions refuse a time before their last, so the one clock may
// only move on: past a load's end, past the next one's start, and past a frame
// time that is no time at all.
#[test]
fn the_clock_moves_on_whatever_loads_come_and_go() {
    let (running, beside) = sets();
    let (_temp, world) = sh_world();
    let mut streaming = SessionStreaming::default();
    let install = |streaming: &mut SessionStreaming, rank, set| {
        let session = sh_session(&world, ShStreamingMode::SyncProof);
        streaming.install_empty(rank, set).install_sh(session);
    };
    install(&mut streaming, LoadRank::Running, running);
    streaming.advance_clock(300.0);
    install(&mut streaming, LoadRank::Beside, beside);
    step(&mut streaming, &[(running, false), (beside, true)]);
    streaming.release(running);
    streaming.promote(beside);
    step(&mut streaming, &[(beside, false)]);
    streaming.release_all();
    install(&mut streaming, LoadRank::Running, running);
    for no_time in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        streaming.advance_clock(no_time);
    }
    step(&mut streaming, &[(running, true)]);
    assert_eq!(streaming.clock_seconds(), 300.0);
}

fn empty_level(set: LevelSetId) -> PreparedLevelStreaming {
    PreparedLevelStreaming {
        set,
        hints: None,
        sh: None,
        lightmap: None,
        probe: None,
    }
}

// The level before was never released: installing over it would drop its
// state unseen.
#[test]
#[should_panic(expected = "installs as Running while")]
fn a_second_running_load_is_refused() {
    let (running, beside) = sets();
    let mut streaming = SessionStreaming::default();
    streaming.install(LoadRank::Running, None, empty_level(running));
    streaming.install(LoadRank::Running, None, empty_level(beside));
}

#[test]
#[should_panic(expected = "already streams")]
fn a_set_that_already_streams_is_refused() {
    let (running, _) = sets();
    let mut streaming = SessionStreaming::default();
    streaming.install(LoadRank::Running, None, empty_level(running));
    streaming.install(LoadRank::Beside, None, empty_level(running));
}

#[test]
#[should_panic(expected = "promoted while")]
fn a_promotion_over_a_running_load_is_refused() {
    let (running, beside) = sets();
    let mut streaming = SessionStreaming::default();
    streaming.install(LoadRank::Running, None, empty_level(running));
    streaming.install(LoadRank::Beside, None, empty_level(beside));
    streaming.promote(beside);
}
