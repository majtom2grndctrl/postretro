//! Level streaming proofs: one issuer for SH and lightmaps, session
//! replacement, Settling's drains, renderer drain failures, reload and unload
//! lifetimes. See: context/lib/testing_guide.md

use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::thread::ThreadId;

use postretro_level_format::cluster_sh_payloads::DecodedClusterShPayload;
use postretro_level_loader::{
    LightmapDrainBatch, LightmapDrainOutcome, PrlLoadError, ShStreamManifest, ShStreamingMode,
};
use postretro_renderer::LightmapResidencyDrainError;
use postretro_visibility::{VisibilityPath, VisibleCells};

use super::test_fixture::{OneLoadFrame, RunningLoad};
use super::*;
use crate::lightmap_streaming::controller::BlockPhase;
use crate::lightmap_streaming::prl_test_fixture::{StreamedLightmapPrl, manifest_pool_model};
use crate::lightmap_streaming::source::LightmapBlockSource;
use crate::lightmap_streaming::test_fixtures::*;
use crate::session::lightmap_residency::{LightmapLevelView, LightmapStreamingSession};
use crate::session::sh_async_workers::{ShAsyncWorkers, ShWorkerSource};
use crate::session::sh_residency::{ShStreamingSession, sync_manifest_test_fixture};
use crate::sh_streaming::controller::ShClusterRequest;
use crate::streaming::cell_demand::{CellDemand, DemandFrame};
use crate::streaming::cluster_hints::ClusterHints;
use crate::streaming::drain_budget::DrainClass;
use crate::streaming::load::{LoadRank, StreamLoad};
use crate::streaming::read_gate_test_fixture::ReleaseOnDrop;
use crate::streaming::request::StreamResource;
use crate::streaming::shared_drain::SharedDrain;
use crate::streaming::stream_io::StreamIo;

/// SH's id 49, decoded as level scope does.
fn sh_hints(manifest: &ShStreamManifest) -> Arc<ClusterHints> {
    Arc::new(ClusterHints::decode(manifest.cluster_directory()).unwrap())
}

/// An SH session over `manifest` in `mode`.
fn sh_session(manifest: Arc<ShStreamManifest>, mode: ShStreamingMode) -> ShStreamingSession {
    let hints = sh_hints(&manifest);
    let mut session = ShStreamingSession::from_manifest(manifest, hints).unwrap();
    session.set_mode_for_test(mode);
    session
}

/// The renderer's lightmap drain, standing in with the pool model: plans
/// the parked batch and applies its outcome through the level owner.
fn model_drains_lightmap(
    level: &mut RunningLoad,
    model: &mut postretro_render_cpu::lightmap_pool::LightmapPoolModel,
) {
    let Some(batch) = level
        .lightmap_mut()
        .and_then(LightmapStreamingSession::take_drain_batch_for_renderer)
    else {
        return;
    };
    let outcome = model_drain(model, batch);
    level.apply_lightmap_drain(Ok(outcome)).unwrap();
}

fn frame<'a>(
    visible_cells: &'a VisibleCells,
    camera_cell: usize,
    cpu: &'a StageFrame<StreamingStage>,
) -> OneLoadFrame<'a> {
    OneLoadFrame {
        visible_cells,
        main_visible_cells: visible_cells,
        sh_visible_cells: visible_cells,
        camera_cell: Some(camera_cell),
        path: PORTAL,
        monotonic_seconds: 0.0,
        settling: false,
        cpu,
    }
}

fn settling_frame<'a>(
    visible_cells: &'a VisibleCells,
    camera_cell: usize,
    cpu: &'a StageFrame<StreamingStage>,
) -> OneLoadFrame<'a> {
    OneLoadFrame {
        settling: true,
        ..frame(visible_cells, camera_cell, cpu)
    }
}

/// The renderer installs every pair of the parked lightmap batch.
pub(super) fn renderer_installs_lightmap_batch(level: &mut LevelStreaming) -> Vec<u32> {
    let lightmap = level.lightmap_mut().expect("lightmap session");
    let Some(batch) = lightmap.take_drain_batch_for_renderer() else {
        return Vec::new();
    };
    accept_lightmap_batch(level, &batch)
}

/// A renderer that installs every pair of `batch`, already taken from
/// `level`. Returns the pairs' blocks.
pub(super) fn accept_lightmap_batch(
    level: &mut LevelStreaming,
    batch: &LightmapDrainBatch,
) -> Vec<u32> {
    let lightmap = level.lightmap_mut().expect("lightmap session");
    let installed: Vec<u32> = batch.ready.iter().map(|prepared| prepared.block).collect();
    lightmap
        .apply_outcome(LightmapDrainOutcome {
            target_units_applied: lightmap.controller().units_sent(),
            installed: installed.clone(),
            pool: headroom(8),
            ..LightmapDrainOutcome::default()
        })
        .unwrap();
    installed
}

fn lightmap_session(source: &Arc<TestBlockSource>) -> LightmapStreamingSession {
    LightmapStreamingSession::with_source(
        Arc::clone(source) as Arc<dyn LightmapBlockSource>,
        &corridor_set(),
        None,
    )
    .unwrap()
}

/// SH chunks at chosen offsets, read through the shared log and gate.
struct ShTestSource {
    ranges: Vec<Range<u64>>,
    log: Arc<ReadLog>,
}

impl ShWorkerSource for ShTestSource {
    fn cluster_count(&self) -> u32 {
        self.ranges.len() as u32
    }

    fn chunk_file_range(&self, cluster_id: u32) -> Result<Range<u64>, PrlLoadError> {
        Ok(self.ranges[cluster_id as usize].clone())
    }

    fn decoded_bytes(&self, cluster_id: u32) -> u64 {
        let range = &self.ranges[cluster_id as usize];
        range.end - range.start
    }

    fn read_file_span(&self, range: Range<u64>) -> Result<Vec<u8>, PrlLoadError> {
        self.log.record(StreamResource::Sh, &range);
        self.log.gate.wait_while_held(range.start);
        Ok(pattern(&range))
    }

    fn decode(
        &self,
        cluster_id: u32,
        bytes: Vec<u8>,
    ) -> Result<DecodedClusterShPayload, PrlLoadError> {
        Ok(DecodedClusterShPayload {
            cluster_id,
            bytes,
            blocks: Vec::new(),
        })
    }
}

fn sh_request(cluster_id: u32, mandatory: bool) -> ShClusterRequest {
    ShClusterRequest {
        generation: 9,
        content_tag: [9; 32],
        cluster_id,
        chunk_hash: [cluster_id as u8; 32],
        class: if mandatory {
            DrainClass::Visible
        } else {
            DrainClass::Prefetch
        },
    }
}

fn at(slot: u64) -> Range<u64> {
    slot * FAR..slot * FAR + 64
}

// AC 19: with SH and lightmap demand both pending through the shared
// issuer, one thread performs every read, mandatory before optional across
// both resources, each tier in ascending file offset.
#[test]
fn level_issuer_reads_sh_and_lightmap_mandatory_first_in_ascending_offset_on_one_thread() {
    let log = Arc::new(ReadLog::default());
    // SH cluster k at the slots below; lightmap block b at slot 2b + 1.
    let sh_source = Arc::new(ShTestSource {
        ranges: vec![at(100), at(2), at(6), at(10), at(0)],
        log: Arc::clone(&log),
    });
    let mut io = StreamIo::default();
    let load = StreamLoad::new(LoadRank::Running, None);
    let workers = ShAsyncWorkers::open_with_source(sh_source, &mut io, &load).unwrap();
    let lightmap_source = TestBlockSource::with_log(corridor_blocks(64, false), Arc::clone(&log));
    let set = corridor_set();
    let mut lightmap = lightmap_session(&lightmap_source);
    lightmap.open_reads(&mut io, &load).unwrap();
    workers.publish_target_keys(&(0..5).collect::<BTreeSet<_>>());

    // Pin the issuer inside one read while both resources queue work.
    log.gate.hold(at(100).start);
    workers.submit(sh_request(0, true)).unwrap();
    log.wait_for_reads(1);

    // Camera 1: blocks 0, 1, 2 (lead 0) and 3 (10 m) are mandatory; block 4
    // (24 m) is band and waits for the first outcome's headroom, which must
    // hold the four mandatory pairs in flight as well.
    let visible = VisibleCells::Culled(Vec::new());
    let mut drain = SharedDrain::default();
    for _ in 0..2 {
        drain.begin();
        lightmap
            .begin_drain(
                DemandFrame {
                    lead: crate::streaming::cell_demand::DEFAULT_LEAD,
                    residency_set: &set,
                    camera_cell: 1,
                    path: PORTAL,
                    visible_cells: &visible,
                    main_view_cells: None,
                },
                false,
                false,
                &mut drain.offers(LoadRank::Running),
            )
            .unwrap();
        drain.admit().unwrap();
        lightmap
            .finish_drain(drain.share(LoadRank::Running), false)
            .unwrap();
        lightmap.take_drain_batch_for_renderer().unwrap();
        lightmap
            .apply_outcome(LightmapDrainOutcome {
                target_units_applied: lightmap.controller().units_sent(),
                pool: headroom(5),
                ..LightmapDrainOutcome::default()
            })
            .unwrap();
    }
    for (cluster, mandatory) in [(1, false), (2, true), (3, false), (4, true)] {
        workers.submit(sh_request(cluster, mandatory)).unwrap();
    }
    log.gate.release(at(100).start);
    log.wait_for_reads(10);

    use StreamResource::{LightmapBlock as Lm, Sh};
    assert_eq!(
        log.spans(),
        vec![
            (Sh, at(100)),
            // Mandatory tier across both resources, ascending.
            (Sh, at(0)),
            (Lm, at(1)),
            (Lm, at(3)),
            (Lm, at(5)),
            (Sh, at(6)),
            (Lm, at(7)),
            // Optional tier across both resources, ascending.
            (Sh, at(2)),
            (Lm, at(9)),
            (Sh, at(10)),
        ]
    );
    let threads: HashSet<ThreadId> = log
        .reads
        .lock()
        .unwrap()
        .iter()
        .map(|(_, _, thread)| *thread)
        .collect();
    assert_eq!(threads.len(), 1, "one issuer thread performs every read");
    assert!(!threads.contains(&std::thread::current().id()));
}

// A lightmap-only level decodes on the pool too: every pair decodes on a `stream-decode-*` thread, never on the issuer that
// read it nor on the frame thread.
#[test]
fn a_lightmap_only_level_decodes_its_pairs_on_the_pool_not_the_issuer() {
    let log = Arc::new(ReadLog::default());
    let blocks = corridor_blocks(64, true)
        .into_iter()
        .map(|block| block.coded(4))
        .collect();
    let source = TestBlockSource::with_log(blocks, Arc::clone(&log));
    let set = corridor_set();
    let visible = VisibleCells::Culled(Vec::new());
    let cpu = StageFrame::default();
    let mut level = RunningLoad::default();
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(lightmap_session(&source));
    let mut installed = Vec::new();
    wait_until("camera 0's pairs", || {
        installed.extend(renderer_installs_lightmap_batch(&mut level));
        level
            .prepare_drains(Some(&set), frame(&visible, 0, &cpu))
            .unwrap();
        installed.len() >= 3
    });

    let issuers: HashSet<ThreadId> = log
        .reads
        .lock()
        .unwrap()
        .iter()
        .map(|(_, _, thread)| *thread)
        .collect();
    let decodes = log.decodes.lock().unwrap().clone();
    assert!(decodes.len() >= 3, "{decodes:?}");
    for (block, thread, name) in &decodes {
        assert!(
            !issuers.contains(thread),
            "block {block} decoded on the issuer"
        );
        assert_ne!(*thread, std::thread::current().id());
        assert!(
            name.as_deref().is_some_and(|name| {
                name.starts_with(crate::streaming::decode_pool::DECODE_THREAD_NAME_PREFIX)
            }),
            "block {block} decoded on {name:?}"
        );
    }
}

// Camera-route playback's rows read each frame's admission from the step:
// per resource, the items the shared budget admitted and their bytes, the
// shared drain's own figures, and nothing on a frame that streams nothing.
#[test]
fn the_streaming_step_reports_each_resources_admission_from_the_shared_drain() {
    let source = TestBlockSource::with_log(corridor_blocks(64, true), Arc::default());
    let set = corridor_set();
    let visible = VisibleCells::Culled(Vec::new());
    let cpu = StageFrame::default();
    let mut level = RunningLoad::default();
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(lightmap_session(&source));
    let mut admitted_items = 0;
    wait_until("camera 0's pairs admitted", || {
        level
            .prepare_drains(Some(&set), frame(&visible, 0, &cpu))
            .unwrap();
        let admission = level.streaming.admission();
        for resource in StreamResource::ALL {
            assert_eq!(
                admission[resource],
                level
                    .streaming
                    .drain
                    .share(LoadRank::Running)
                    .admission(resource)
            );
        }
        let lightmap = admission[StreamResource::LightmapBlock];
        assert_eq!(
            admission[StreamResource::Sh].admitted,
            0,
            "a lightmap-only level"
        );
        assert_eq!(admission[StreamResource::ReflectionProbe].admitted, 0);
        let batch = renderer_installs_lightmap_batch(&mut level);
        assert_eq!(
            batch.len(),
            lightmap.admitted,
            "the batch takes exactly the admitted pairs"
        );
        assert_eq!(lightmap.bytes > 0, lightmap.admitted > 0);
        admitted_items += lightmap.admitted;
        admitted_items >= 3
    });
    level.streaming.clear_admission();
    assert_eq!(level.streaming.admission(), DrainAdmission::default());

    // The step reads the admission between its two halves.
    let hooks = include_str!("hooks.rs");
    let prepare = hooks
        .find("let prepared = self.prepare_streaming_drains(")
        .expect("the step prepares");
    let read = hooks
        .find("let admission = self.admission();")
        .expect("the step reads the admission");
    let drain = hooks
        .find("self.drain_lightmap_streaming(renderer, set, cpu, now_seconds)?;")
        .expect("the step drains");
    assert!(prepare < read && read < drain);
    // The probe drain runs every frame, batch or none, its fades on the
    // scene's clock; its stream's failure ends the step, and a decline takes the
    // renderer's batches out with it.
    let probes = hooks
        .find("self.drain_probe_streaming(renderer, set, frame.level, cpu, probe_mode)?;")
        .expect("the step drains the probes");
    assert!(drain < probes);
    assert!(hooks.contains("landing_mode(rank, frame.settling, scene_time)"));
    // Each frame's streaming time starts at zero, and the probe drain's,
    // planning included, counts toward the one ceiling SH's budget reads.
    let begin = hooks
        .find("renderer.begin_streaming_drains();")
        .expect("the step starts the frame's sum");
    assert!(begin < prepare);
    assert!(hooks.contains("} = probe.take_plan_run();"));
    assert!(hooks.contains("let total = planned.total + started.elapsed();"));
    assert!(hooks.contains("renderer.record_probe_drain(set, &bounds,"));
    assert!(hooks.contains("renderer.drop_lightmap_batches(set);"));
    let applied = hooks
        .find("streaming.apply_probe_drain(result)?;")
        .expect("the probe drain's answer is applied");
    let dropped = hooks
        .find("renderer.drop_reflection_probe_batches(set);")
        .expect("a declined level's batches drop");
    assert!(probes < applied && applied < dropped);
}

// AC 13 / P3, P24: a reload while a pair's second half is being read
// discards the old generation's pair and releases its buffers; the new
// generation reads and installs its own pairs while that read is still
// blocked, and never sees an old completion.
#[test]
fn a_reload_reads_beside_the_old_generations_blocked_read_and_discards_its_pair() {
    let log = Arc::new(ReadLog::default());
    let source = TestBlockSource::with_log(corridor_blocks(64, true), Arc::clone(&log));
    let set = corridor_set();
    let visible = VisibleCells::Culled(Vec::new());
    let cpu = StageFrame::default();
    let mut level = RunningLoad::default();
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(lightmap_session(&source));
    let old_ledger = Arc::downgrade(level.lightmap().unwrap().ledger());
    let old_generation = level.lightmap().unwrap().controller().generation();

    // Camera 6 demands blocks 5 and 6; block 6's shadowmask read is held.
    let held = source.spec(6).shadowmask.clone().unwrap().start;
    let _open = ReleaseOnDrop(&log.gate);
    log.gate.hold(held);
    level
        .prepare_drains(Some(&set), frame(&visible, 6, &cpu))
        .unwrap();
    log.wait_for_reads(4);

    level.next_level(LevelSetId::for_test(2));
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    let new_source = TestBlockSource::new(corridor_blocks(64, true));
    level.install_lightmap(lightmap_session(&new_source));
    assert_ne!(
        level.lightmap().unwrap().controller().generation(),
        old_generation
    );
    let mut installed = Vec::new();
    wait_until("the reloaded level's pairs", || {
        installed.extend(renderer_installs_lightmap_batch(&mut level));
        level
            .prepare_drains(Some(&set), frame(&visible, 6, &cpu))
            .unwrap();
        installed.len() == 2
    });
    installed.sort_unstable();
    assert_eq!(installed, vec![5, 6]);
    assert!(
        old_ledger.upgrade().is_some(),
        "the old generation's read is still blocked"
    );
    let counters = level.lightmap().unwrap().controller().counters();
    assert_eq!(counters.stale_completions, 0);
    assert_eq!(counters.installs, 2);
    log.gate.release(held);
    wait_until("the old route and its read buffers gone", || {
        old_ledger.upgrade().is_none()
    });
    assert_eq!(log.count(), 4, "the old generation read nothing more");
}

// AC 13 / P9 and P12: SH and lightmap blocks stream through one issuer and
// both install; unload then releases the sessions, their routes and every
// manifest clone, and the threads stay for the next level.
#[test]
fn sh_and_lightmap_stream_through_one_issuer_and_unload_releases_everything() {
    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = Arc::clone(world.sh_stream_manifest().expect("id 50 selects streaming"));
    let sh_baseline = Arc::strong_count(&manifest);
    let source = TestBlockSource::new(corridor_blocks(64, true));
    let set = corridor_set();
    let mut level = RunningLoad::default();
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(lightmap_session(&source));
    level.install_sh(sh_session(Arc::clone(&manifest), ShStreamingMode::Async));
    let ledger = Arc::downgrade(level.lightmap().unwrap().ledger());

    // Cell 0 is SH's one cell and the corridor's camera 0.
    let visible = VisibleCells::Culled(vec![0]);
    let cpu = StageFrame::default();
    let mut installed = BTreeSet::new();
    wait_until("SH and lightmap installs", || {
        let batch = level
            .prepare_drains(Some(&set), frame(&visible, 0, &cpu))
            .unwrap();
        level
            .sh_mut()
            .unwrap()
            .accept_drain_for_test(&batch)
            .unwrap();
        installed.extend(renderer_installs_lightmap_batch(&mut level));
        level.sh().unwrap().all_targets_sampleable()
            && [0, 1, 2].iter().all(|block| installed.contains(block))
    });
    let controller = level.lightmap().unwrap().controller();
    assert_eq!(controller.phase(0), BlockPhase::Installed);
    assert!(Arc::strong_count(&manifest) > sh_baseline);
    assert!(Arc::strong_count(&source) > 1);

    let set = level.set();
    level.streaming.release(set);
    assert!(level.streaming.running().is_none());
    wait_until("the SH manifest's clones released", || {
        Arc::strong_count(&manifest) == sh_baseline
    });
    wait_until("the lightmap source's clones released", || {
        Arc::strong_count(&source) == 1
    });
    wait_until("the lightmap route released", || ledger.upgrade().is_none());
    assert!(
        level.streaming.io.is_started(),
        "the threads outlive the level"
    );
    assert!(
        level.streaming.drain_capacity() > 0,
        "the drain buffer is kept for reuse"
    );
}

/// A session factory for levels that stream no SH.
fn no_sh(
    _: Arc<ShStreamManifest>,
    _: ShStreamingMode,
    _: Option<Arc<ClusterHints>>,
    _: LevelSetId,
) -> anyhow::Result<ShStreamingSession> {
    unreachable!("the level streams no SH")
}

// SH alone through the production drain step: the cluster installs, and
// retirement then releases every manifest clone.
#[test]
fn sh_only_level_streams_through_the_level_drain_step_and_retires_cleanly() {
    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = Arc::clone(world.sh_stream_manifest().expect("id 50 selects streaming"));
    let baseline = Arc::strong_count(&manifest);
    let mut level = RunningLoad::default();
    level.install_sh(sh_session(Arc::clone(&manifest), ShStreamingMode::Async));
    let visible = VisibleCells::Culled(vec![0]);
    let cpu = StageFrame::default();

    wait_until("the SH install", || {
        let batch = level
            .prepare_drains(None, frame(&visible, 0, &cpu))
            .unwrap();
        level
            .sh_mut()
            .unwrap()
            .accept_drain_for_test(&batch)
            .unwrap();
        level.sh().unwrap().all_targets_sampleable()
    });
    assert!(level.lightmap().is_none());
    assert!(Arc::strong_count(&manifest) > baseline);

    let set = level.set();
    level.streaming.release(set);
    wait_until("the route and session released", || {
        Arc::strong_count(&manifest) == baseline
    });
}

// The frame's Settling flag reaches SH through the production drain step: on
// one fallback frame a Running frame leaves its drawn cluster at the band class
// the reach gave it, and a Settling frame demands it in full.
#[test]
fn settling_flag_lifts_the_sh_hold_through_the_level_drain_step() {
    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = Arc::clone(world.sh_stream_manifest().expect("id 50 selects streaming"));
    let mut level = RunningLoad::default();
    level.install_sh(sh_session(manifest, ShStreamingMode::SyncProof));
    // Past the default lead, so its one cell is in the reach yet not mandatory.
    let set = residency_set(1, &[(0, 0, 24)], 32);
    level.install_cell_demand(CellDemand::new(set.max_lead));
    let visible = VisibleCells::Culled(vec![0]);
    let cpu = StageFrame::default();
    let solid = OneLoadFrame {
        path: VisibilityPath::SolidCellFallback,
        ..frame(&visible, 0, &cpu)
    };

    let held = level.prepare_drains(Some(&set), solid).unwrap();
    assert_eq!(level.sh().unwrap().settle_set_targets(), Some(0));
    level
        .sh_mut()
        .unwrap()
        .accept_drain_for_test(&held)
        .unwrap();

    let settling = OneLoadFrame {
        settling: true,
        ..solid
    };
    level.prepare_drains(Some(&set), settling).unwrap();
    assert_eq!(level.sh().unwrap().settle_set_targets(), Some(1));
}

// No id 51, one with no camera cell, or a frame with no camera cell: nothing
// holds, so a fallback frame still reads what it draws.
#[test]
fn a_frame_without_id51_demand_reads_its_drawn_cluster_on_a_fallback() {
    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = Arc::clone(world.sh_stream_manifest().expect("id 50 selects streaming"));
    let set = residency_set(1, &[], 32);
    let visible = VisibleCells::Culled(vec![0]);
    let cpu = StageFrame::default();
    let solid = OneLoadFrame {
        path: VisibilityPath::SolidCellFallback,
        ..frame(&visible, 0, &cpu)
    };
    for (residency_set, frame) in [
        (None, solid),
        (Some(&set), solid),
        (
            Some(&set),
            OneLoadFrame {
                camera_cell: None,
                ..solid
            },
        ),
    ] {
        let mut level = RunningLoad::default();
        level.install_sh(sh_session(
            Arc::clone(&manifest),
            ShStreamingMode::SyncProof,
        ));
        level.install_cell_demand(CellDemand::new(set.max_lead));
        let batch = level.prepare_drains(residency_set, frame).unwrap();
        assert_eq!(batch.ready.len(), 1);
    }
}

// Settling's drains make the presented pose's lightmap set resident through
// the level owner, with no synchronous read at install: the settle answer
// starts "not yet asked", reaches settled, and the session install created is
// the one still current afterwards.
#[test]
fn settling_frames_install_the_settle_set_and_keep_the_install_session() {
    let prl = StreamedLightmapPrl::write();
    let world = prl.load();
    let view = LightmapLevelView::of(&world).unwrap();
    let mut model = manifest_pool_model(view.manifest);
    let wanted = WantedStreaming {
        sh: None,
        lightmap: Some(view),
        cluster_directory: world.cluster_directory(),
        residency_set: world.cell_residency_set.as_ref(),
        probe: None,
    };
    let mut level = RunningLoad::default();
    assert!(level.ensure_sessions(wanted, no_sh).unwrap());
    let generation = level.lightmap().unwrap().controller().generation();
    assert_eq!(
        level.lightmap().unwrap().unsettled_blocks(),
        None,
        "install reads nothing and asks nothing"
    );

    // Settle in cell 0: cells 0 and 1 are mandatory at the default lead, and
    // cell 2 is the band.
    let cpu = StageFrame::default();
    let visible = VisibleCells::Culled(vec![0, 1]);
    wait_until("the settle set installs", || {
        assert!(level.ensure_sessions(wanted, no_sh).unwrap());
        level
            .prepare_drains(Some(view.residency_set), settling_frame(&visible, 0, &cpu))
            .unwrap();
        model_drains_lightmap(&mut level, &mut model);
        level.lightmap().unwrap().unsettled_blocks() == Some(0)
    });
    let session = level.lightmap().unwrap();
    assert_eq!(session.controller().generation(), generation);
    for block in [0, 1] {
        assert_eq!(
            session.controller().phase(block),
            BlockPhase::Installed,
            "settle block {block}"
        );
        assert!(model.is_resident(block), "settle block {block} in the pool");
    }
}

// Regression: an SH mode change mid-level replaced the lightmap session too,
// and the fresh controller's outcome validation then failed fatally against
// the renderer's pool, still full of the level's blocks.
#[test]
fn sh_mode_change_mid_level_keeps_the_lightmap_session_and_its_resident_blocks() {
    let prl = StreamedLightmapPrl::write();
    let world = prl.load();
    let view = LightmapLevelView::of(&world).unwrap();
    let mut model = manifest_pool_model(view.manifest);
    let (_temp, sh_path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let sh_world = postretro_level_loader::load_prl(sh_path.to_str().unwrap()).unwrap();
    let sh_manifest = Arc::clone(
        sh_world
            .sh_stream_manifest()
            .expect("id 50 selects streaming"),
    );
    // The SH fixture is a level of its own, so its session decodes its own
    // hints rather than the lightmap level's.
    let make_sh = |manifest, mode, _: Option<Arc<ClusterHints>>, _: LevelSetId| {
        anyhow::Ok(sh_session(manifest, mode))
    };
    let wanted = |mode| WantedStreaming {
        sh: Some((&sh_manifest, mode)),
        lightmap: Some(view),
        cluster_directory: world.cluster_directory(),
        residency_set: world.cell_residency_set.as_ref(),
        probe: None,
    };
    let mut level = RunningLoad::default();
    assert!(
        level
            .ensure_sessions(wanted(ShStreamingMode::SyncProof), make_sh)
            .unwrap()
    );
    let generation = level.lightmap().unwrap().controller().generation();

    // One frame as the app runs it: both drains, the renderer accepting all.
    let cpu = StageFrame::default();
    let visible = VisibleCells::Culled(vec![0]);
    let mut run_frame = |level: &mut RunningLoad| {
        let batch = level
            .prepare_drains(Some(view.residency_set), frame(&visible, 0, &cpu))
            .unwrap();
        level
            .sh_mut()
            .unwrap()
            .accept_drain_for_test(&batch)
            .unwrap();
        model_drains_lightmap(level, &mut model);
    };
    wait_until("the mandatory blocks install", || {
        run_frame(&mut level);
        let lightmap = level.lightmap().unwrap().controller();
        [0, 1]
            .iter()
            .all(|&block| lightmap.phase(block) == BlockPhase::Installed)
    });

    assert!(
        level
            .ensure_sessions(wanted(ShStreamingMode::Async), make_sh)
            .unwrap()
    );
    assert!(
        level
            .sh()
            .unwrap()
            .is_for(&sh_manifest, ShStreamingMode::Async)
    );
    let lightmap = level.lightmap().expect("the lightmap session is kept");
    assert_eq!(lightmap.controller().generation(), generation);
    for block in [0, 1] {
        assert_eq!(lightmap.controller().phase(block), BlockPhase::Installed);
    }

    // SH now streams through its new route, and every lightmap outcome still
    // applies against the same pool.
    wait_until("the async SH install and the band block", || {
        run_frame(&mut level);
        level.sh().unwrap().all_targets_sampleable()
            && level.lightmap().unwrap().controller().phase(2) == BlockPhase::Installed
    });
    assert_eq!(
        level.lightmap().unwrap().controller().generation(),
        generation
    );
}

// Every session a load makes after its install fills the load's own set,
// whichever set the renderer has published by then.
#[test]
fn sh_mode_change_mid_level_fills_the_loads_own_set() {
    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = world.sh_stream_manifest().expect("id 50 streams");
    let own = LevelSetId::for_test(7);
    let mut level = RunningLoad::on(own);
    let mut made_for = Vec::new();
    for mode in [ShStreamingMode::SyncProof, ShStreamingMode::Async] {
        let wanted = WantedStreaming {
            sh: Some((manifest, mode)),
            lightmap: None,
            cluster_directory: world.cluster_directory(),
            residency_set: None,
            probe: None,
        };
        level
            .ensure_sessions(wanted, |manifest, mode, _, set| {
                made_for.push(set);
                anyhow::Ok(sh_session(manifest, mode))
            })
            .unwrap();
    }
    assert_eq!(made_for, [own, own]);
}

// A renderer that fell back to the placeholder (device limits) does not
// stream the lightmap: the level drops its lightmap session with one warning
// rather than exiting, and later frames never recreate it.
#[test]
fn a_renderer_that_does_not_stream_the_lightmap_declines_it_for_the_level() {
    let capture = postretro_test_log_capture::LogCapture::start();
    let prl = StreamedLightmapPrl::write();
    let world = prl.load();
    let wanted = WantedStreaming {
        sh: None,
        lightmap: LightmapLevelView::of(&world),
        cluster_directory: world.cluster_directory(),
        residency_set: world.cell_residency_set.as_ref(),
        probe: None,
    };
    let mut level = RunningLoad::default();
    assert!(level.ensure_sessions(wanted, no_sh).unwrap());

    let cpu = StageFrame::default();
    let visible = VisibleCells::Culled(vec![0]);
    let residency_set = LightmapLevelView::of(&world).unwrap().residency_set;
    level
        .prepare_drains(Some(residency_set), frame(&visible, 0, &cpu))
        .unwrap();
    level
        .lightmap_mut()
        .unwrap()
        .take_drain_batch_for_renderer()
        .expect("the first frame parks a lightmap batch");
    level
        .apply_lightmap_drain(Err(LightmapResidencyDrainError::NotStreaming))
        .unwrap();
    assert!(level.lightmap().is_none());
    for _ in 0..3 {
        assert!(
            !level.ensure_sessions(wanted, no_sh).unwrap(),
            "nothing streams"
        );
        assert!(level.lightmap().is_none());
    }
    capture.assert_logged_once(log::Level::Warn, "does not stream this level's lightmap");
}

// Regression: a renderer that stopped streaming the lightmap mid-level retired
// SH between SH's drain batch and its outcome, and applying that outcome
// without an SH session exited the game.
#[test]
fn a_mid_level_lightmap_decline_keeps_sh_for_its_pending_outcome() {
    let capture = postretro_test_log_capture::LogCapture::start();
    let prl = StreamedLightmapPrl::write();
    let world = prl.load();
    let view = LightmapLevelView::of(&world).unwrap();
    let (_temp, sh_path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let sh_world = postretro_level_loader::load_prl(sh_path.to_str().unwrap()).unwrap();
    let sh_manifest = Arc::clone(
        sh_world
            .sh_stream_manifest()
            .expect("id 50 selects streaming"),
    );
    let make_sh = |manifest, mode, _: Option<Arc<ClusterHints>>, _: LevelSetId| {
        anyhow::Ok(sh_session(manifest, mode))
    };
    let wanted = WantedStreaming {
        sh: Some((&sh_manifest, ShStreamingMode::SyncProof)),
        lightmap: Some(view),
        cluster_directory: world.cluster_directory(),
        residency_set: world.cell_residency_set.as_ref(),
        probe: None,
    };
    let mut level = RunningLoad::default();
    assert!(level.ensure_sessions(wanted, make_sh).unwrap());

    let ledger = Arc::downgrade(level.lightmap().unwrap().ledger());

    // SH's batch is out when the renderer declines the lightmap.
    let cpu = StageFrame::default();
    let visible = VisibleCells::Culled(vec![0]);
    let sh_batch = level
        .prepare_drains(Some(view.residency_set), frame(&visible, 0, &cpu))
        .unwrap();
    level
        .lightmap_mut()
        .unwrap()
        .take_drain_batch_for_renderer()
        .expect("the frame parks a lightmap batch");
    level
        .apply_lightmap_drain(Err(LightmapResidencyDrainError::NotStreaming))
        .unwrap();
    assert!(
        level.lightmap().is_none(),
        "no lightmap work after the decline"
    );
    // L is the level's; a lightmap decline leaves the stage, and its lead,
    // to SH.
    assert_eq!(
        level.cell_demand().map(CellDemand::lead),
        Some(CellDemand::new(view.residency_set.max_lead).lead()),
        "the cell-demand stage outlives the decline"
    );
    wait_until("the declined route retired", || ledger.upgrade().is_none());
    level
        .sh_mut()
        .expect("SH outlives the decline")
        .accept_drain_for_test(&sh_batch)
        .unwrap();

    // Later frames keep SH's session (and its residency), and the lightmap
    // never returns.
    let sh_generation = level.sh().unwrap().generation();
    for _ in 0..3 {
        assert!(level.ensure_sessions(wanted, make_sh).unwrap());
        assert!(level.lightmap().is_none());
        assert_eq!(
            level.sh().unwrap().generation(),
            sh_generation,
            "SH is kept, not recreated"
        );
        let sh_batch = level
            .prepare_drains(Some(view.residency_set), frame(&visible, 0, &cpu))
            .unwrap();
        level
            .sh_mut()
            .unwrap()
            .accept_drain_for_test(&sh_batch)
            .unwrap();
    }
    capture.assert_logged_once(log::Level::Warn, "does not stream this level's lightmap");
}

/// One frame of a lightmap-only level: its renderer drain answers `failure`,
/// or the pool model installs the batch.
fn lightmap_drain_frame(
    level: &mut RunningLoad,
    wanted: WantedStreaming<'_>,
    model: &mut postretro_render_cpu::lightmap_pool::LightmapPoolModel,
    failure: Option<LightmapResidencyDrainError>,
) {
    assert!(level.ensure_sessions(wanted, no_sh).unwrap());
    let cpu = StageFrame::default();
    let visible = VisibleCells::Culled(vec![0]);
    let residency_set = wanted.lightmap.unwrap().residency_set;
    level
        .prepare_drains(Some(residency_set), frame(&visible, 0, &cpu))
        .unwrap();
    let batch = level
        .lightmap_mut()
        .and_then(LightmapStreamingSession::take_drain_batch_for_renderer)
        .expect("every frame parks a batch");
    let result = match failure {
        Some(failure) => Err(failure),
        None => Ok(model_drain(model, batch)),
    };
    level.apply_lightmap_drain(result).unwrap();
}

fn rolled_back() -> Option<LightmapResidencyDrainError> {
    Some(LightmapResidencyDrainError::GpuCapacity {
        required_layers: 2,
        max_layers: 1,
    })
}

// A drain that names a set which is gone says nothing of the level's
// lightmap: however often it recurs, the session keeps streaming, counts no
// failed drain, and its next drain on a live set installs.
#[test]
fn a_drain_on_a_gone_set_never_declines_the_lightmap() {
    use super::sessions::MAX_CONSECUTIVE_ROLLED_BACK_DRAINS;

    let prl = StreamedLightmapPrl::write();
    let world = prl.load();
    let view = LightmapLevelView::of(&world).unwrap();
    let mut model = manifest_pool_model(view.manifest);
    let wanted = WantedStreaming {
        sh: None,
        lightmap: Some(view),
        cluster_directory: world.cluster_directory(),
        residency_set: world.cell_residency_set.as_ref(),
        probe: None,
    };
    let mut level = RunningLoad::default();
    let gone = LightmapResidencyDrainError::UnknownSet(LevelSetId::for_test(9));
    for _ in 0..2 * MAX_CONSECUTIVE_ROLLED_BACK_DRAINS {
        lightmap_drain_frame(&mut level, wanted, &mut model, Some(gone.clone()));
        let lightmap = level.lightmap().expect("still streaming");
        assert_eq!(lightmap.consecutive_rolled_back_drains(), 0);
    }
    wait_until("a pair installs once the set is there", || {
        lightmap_drain_frame(&mut level, wanted, &mut model, None);
        level
            .lightmap()
            .is_some_and(|lightmap| lightmap.controller().counters().installs > 0)
    });
}

// A rollback that recurs on every drain declines the lightmap for the level
// with one error, rather than re-reading every pair forever. A shorter run,
// or one a successful drain breaks, keeps streaming.
#[test]
fn a_rollback_recurring_on_every_drain_declines_the_lightmap_with_one_error() {
    use super::sessions::MAX_CONSECUTIVE_ROLLED_BACK_DRAINS;

    let capture = postretro_test_log_capture::LogCapture::start();
    let prl = StreamedLightmapPrl::write();
    let world = prl.load();
    let view = LightmapLevelView::of(&world).unwrap();
    let mut model = manifest_pool_model(view.manifest);
    let wanted = WantedStreaming {
        sh: None,
        lightmap: Some(view),
        cluster_directory: world.cluster_directory(),
        residency_set: world.cell_residency_set.as_ref(),
        probe: None,
    };
    let mut level = RunningLoad::default();
    let short_run = MAX_CONSECUTIVE_ROLLED_BACK_DRAINS - 1;

    for _ in 0..short_run {
        lightmap_drain_frame(&mut level, wanted, &mut model, rolled_back());
    }
    lightmap_drain_frame(&mut level, wanted, &mut model, None);
    for _ in 0..short_run {
        lightmap_drain_frame(&mut level, wanted, &mut model, rolled_back());
    }
    assert!(level.lightmap().is_some(), "no run reached the bound");
    capture.assert_not_logged(log::Level::Error, "in a row failed");

    lightmap_drain_frame(&mut level, wanted, &mut model, rolled_back());
    assert!(level.lightmap().is_none(), "declined for the level");
    for _ in 0..3 {
        assert!(
            !level.ensure_sessions(wanted, no_sh).unwrap(),
            "nothing streams"
        );
    }
    capture.assert_logged_once(log::Level::Error, "in a row failed and were rolled back");
}

// A drain the renderer rolled back returns its pairs to the controller, which
// reads them again and resends its target deltas; a contract violation is fatal.
#[test]
fn a_rolled_back_renderer_drain_returns_its_pairs_and_a_contract_violation_is_fatal() {
    let source = TestBlockSource::new(corridor_blocks(64, true));
    let set = corridor_set();
    let visible = VisibleCells::Culled(Vec::new());
    let cpu = StageFrame::default();
    let mut level = RunningLoad::default();
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(lightmap_session(&source));

    // Camera 6 demands blocks 5 and 6; frames run until a batch carries them.
    let mut drained = Vec::new();
    wait_until("a batch with ready pairs", || {
        level
            .prepare_drains(Some(&set), frame(&visible, 6, &cpu))
            .unwrap();
        let batch = level
            .lightmap_mut()
            .unwrap()
            .take_drain_batch_for_renderer()
            .expect("no outcome is outstanding");
        if batch.ready.is_empty() {
            level
                .apply_lightmap_drain(Ok(LightmapDrainOutcome {
                    pool: headroom(8),
                    target_units_applied: batch.target_units(),
                    ..LightmapDrainOutcome::default()
                }))
                .unwrap();
            return false;
        }
        drained = batch.ready.iter().map(|prepared| prepared.block).collect();
        true
    });

    level
        .apply_lightmap_drain(Err(LightmapResidencyDrainError::GpuCapacity {
            required_layers: 9,
            max_layers: 8,
        }))
        .unwrap();
    let controller = level.lightmap().unwrap().controller();
    for &block in &drained {
        assert_eq!(controller.phase(block), BlockPhase::Absent, "block {block}");
    }
    assert_eq!(controller.counters().aborted_drains, 1);

    level
        .prepare_drains(Some(&set), frame(&visible, 6, &cpu))
        .unwrap();
    let next = level
        .lightmap()
        .unwrap()
        .parked_batch()
        .expect("the controller is not wedged");
    assert!(
        next.target_reset.is_none(),
        "the renderer rolled the deltas back: they go again, with no reset"
    );
    let mut installed = Vec::new();
    wait_until("the pairs read again", || {
        installed.extend(renderer_installs_lightmap_batch(&mut level));
        level
            .prepare_drains(Some(&set), frame(&visible, 6, &cpu))
            .unwrap();
        drained.iter().all(|block| installed.contains(block))
    });

    // A broken batch and a failed stream are each fatal: neither has a drain
    // to take back.
    for fatal in [
        LightmapResidencyDrainError::InvalidBatch("a block past the table".into()),
        LightmapResidencyDrainError::Stream("the stream thread is gone".into()),
    ] {
        let error = level.apply_lightmap_drain(Err(fatal)).unwrap_err();
        assert!(error.to_string().contains("renderer drain"), "{error}");
    }
}

/// Whether a source file is itself a test module or test fixture, by the
/// crate's naming convention.
pub(super) fn is_test_source(path: &std::path::Path) -> bool {
    let stem = path.file_stem().unwrap().to_string_lossy();
    stem == "tests"
        || stem.ends_with("_tests")
        || stem.ends_with("_test")
        || stem.contains("test_fixture")
}

/// `source` without its `#[cfg(test)]` modules: out-of-line declarations
/// (`mod name;`, with any `#[path]`) are dropped, and an inline `mod name {`
/// is dropped through its closing brace, found at the `mod` line's own
/// indent in formatted source. Every other line stays, test-only items
/// included.
fn production_text(source: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let mut kept = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if lines[index].trim() != "#[cfg(test)]" {
            kept.push(lines[index]);
            index += 1;
            continue;
        }
        let mut item = index + 1;
        while lines
            .get(item)
            .is_some_and(|line| line.trim_start().starts_with("#["))
        {
            item += 1;
        }
        let Some(&line) = lines.get(item) else {
            break;
        };
        let declaration = line.trim();
        let declaration = ["pub(crate) ", "pub(super) ", "pub "]
            .iter()
            .find_map(|visibility| declaration.strip_prefix(visibility))
            .unwrap_or(declaration);
        if declaration.starts_with("mod ") && declaration.ends_with(';') {
            index = item + 1;
        } else if declaration.starts_with("mod ") && declaration.ends_with('{') {
            let close = format!("{}}}", &line[..line.len() - line.trim_start().len()]);
            index = lines[item..]
                .iter()
                .position(|candidate| *candidate == close)
                .map_or(lines.len(), |end| item + end + 1);
        } else {
            kept.push(lines[index]);
            index += 1;
        }
    }
    kept.join("\n")
}

#[test]
fn production_text_keeps_the_module_body_after_a_test_declaration() {
    let source = [
        "mod hooks;",
        "#[cfg(test)]",
        "mod tests;",
        "fn install() { session.preload(&set); }",
        "#[cfg(test)]",
        "mod inline {",
        "    fn nested() {}",
        "}",
    ]
    .join("\n");
    assert_eq!(
        production_text(&source),
        "mod hooks;\nfn install() { session.preload(&set); }"
    );
}

// Install performs no synchronous lightmap read. Settling's drains bring the
// spawn set in; only capture and tests preload.
#[test]
fn no_production_path_calls_spawn_lightmap_preload() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src.clone()];
    let mut offenders = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if !path.ends_with("capture") && !path.ends_with("walk_measurement") {
                    stack.push(path);
                }
                continue;
            }
            let name = path.file_name().unwrap().to_string_lossy();
            if !name.ends_with(".rs") || is_test_source(&path) {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            let production = production_text(&source);
            for needle in ["install_spawn_lightmap", ".preload(&", ".preload_batch("] {
                if production.contains(needle) && !path.ends_with("lightmap_residency/mod.rs") {
                    offenders.push(format!("{}: {needle}", path.display()));
                }
            }
        }
    }
    assert!(offenders.is_empty(), "{offenders:#?}");
}

// Regression: a device-limit refusal must not end Settling or reset its
// level warning when SH's controller generation is replaced.
#[test]
fn sh_device_limit_refusal_holds_until_timeout_and_warns_once_across_mode_replacements() {
    use crate::session::level_streaming::settle::ResourceSettle;
    use crate::startup::settle_decision::{SETTLE_TIMEOUT, SettleRelease, settle_decision};
    use postretro_level_loader::ShDrainOutcome;
    use postretro_test_log_capture::LogCapture;

    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = Arc::clone(world.sh_stream_manifest().unwrap());
    let wanted = |mode| WantedStreaming {
        sh: Some((&manifest, mode)),
        lightmap: None,
        cluster_directory: world.cluster_directory(),
        residency_set: None,
        probe: None,
    };
    let make_sh = |manifest, mode, _, _| anyhow::Ok(sh_session(manifest, mode));
    let mut level = RunningLoad::default();
    let cpu = StageFrame::default();
    let visible = VisibleCells::Culled(vec![0]);
    let capture = LogCapture::start();

    let refuse = |level: &mut RunningLoad| {
        let batch = level
            .prepare_drains(None, settling_frame(&visible, 0, &cpu))
            .unwrap();
        assert_eq!(batch.ready.len(), 1);
        level
            .sh_mut()
            .unwrap()
            .apply_controller_outcome(ShDrainOutcome {
                refused: vec![0],
                ..Default::default()
            })
            .unwrap();
    };
    level
        .ensure_sessions(wanted(ShStreamingMode::SyncProof), make_sh)
        .unwrap();
    let first_generation = level.sh().unwrap().generation();
    refuse(&mut level);
    let report = crate::streaming::request::PerResource([
        ResourceSettle::of(Some(level.sh().unwrap().unsettled_targets())),
        ResourceSettle::NotStreamed,
        ResourceSettle::NotStreamed,
    ]);
    assert_eq!(report[StreamResource::Sh], ResourceSettle::Unsettled(1));
    assert_eq!(
        settle_decision(report, SETTLE_TIMEOUT - std::time::Duration::from_millis(1)),
        None
    );
    assert_eq!(
        settle_decision(report, SETTLE_TIMEOUT),
        Some(SettleRelease::TimedOut(report))
    );
    capture.assert_logged_once(log::Level::Warn, "device limit refused cluster 0");
    capture.assert_not_logged(log::Level::Warn, "read/decode failed");

    // Reveal uses the same failure state; an episode beginning here counts
    // device-limited. Replacing just SH starts a fresh controller, not a level.
    let batch = level
        .prepare_drains(None, frame(&visible, 0, &cpu))
        .unwrap();
    assert!(batch.ready.is_empty());
    level
        .sh_mut()
        .unwrap()
        .apply_controller_outcome(ShDrainOutcome::default())
        .unwrap();
    level
        .ensure_sessions(wanted(ShStreamingMode::Async), make_sh)
        .unwrap();
    assert_ne!(level.sh().unwrap().generation(), first_generation);
    level
        .ensure_sessions(wanted(ShStreamingMode::SyncProof), make_sh)
        .unwrap();
    refuse(&mut level);
    capture.assert_logged_once(log::Level::Warn, "device limit refused cluster 0");

    // Even the same bytes loaded anew form another level lifetime.
    level.next_level(LevelSetId::for_test(2));
    let reloaded = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let reloaded_manifest = Arc::clone(reloaded.sh_stream_manifest().unwrap());
    capture.clear();
    level
        .ensure_sessions(
            WantedStreaming {
                sh: Some((&reloaded_manifest, ShStreamingMode::SyncProof)),
                lightmap: None,
                cluster_directory: reloaded.cluster_directory(),
                residency_set: None,
                probe: None,
            },
            make_sh,
        )
        .unwrap();
    refuse(&mut level);
    capture.assert_logged_once(log::Level::Warn, "device limit refused cluster 0");
}

#[test]
fn only_a_played_frame_at_window_size_with_a_mirror_in_view_has_an_optional_mirror() {
    let main = VisibleCells::Culled(vec![0]);
    let drawn = VisibleCells::Culled(vec![0, 5]);
    let frame = |visible_cells, mirror_is_optional, settling| LoadFrame {
        set: LevelSetId::for_test(1),
        residency_set: None,
        view: StreamingView {
            visible_cells,
            main_visible_cells: &main,
            sh_visible_cells: visible_cells,
            camera_cell: Some(0),
            path: PORTAL,
            mirror_is_optional,
        },
        settling,
    };
    let beyond = |frame: LoadFrame<'_>| frame.optional_beyond().is_some();
    assert!(beyond(frame(&drawn, true, false)));
    assert!(!beyond(frame(&drawn, false, false)), "at the whole map's");
    assert!(!beyond(frame(&drawn, true, true)), "a settle waits on it");
    assert!(!beyond(frame(&main, true, false)), "no mirror in view");
}
