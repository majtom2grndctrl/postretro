//! Level-scope streaming proofs: one issuer for SH and lightmaps, session
//! replacement, Settling's drains, renderer drain failures, reload and unload
//! lifetimes. See: context/lib/testing_guide.md

use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::thread::ThreadId;

use postretro_level_format::cluster_sh_payloads::DecodedClusterShPayload;
use postretro_level_loader::{
    LightmapDrainOutcome, PrlLoadError, ShStreamManifest, ShStreamingMode,
};
use postretro_renderer::LightmapResidencyDrainError;
use postretro_visibility::{VisibilityPath, VisibleCells};

use super::*;
use crate::lightmap_streaming::controller::BlockPhase;
use crate::lightmap_streaming::prl_test_fixture::{StreamedLightmapPrl, manifest_pool_model};
use crate::lightmap_streaming::source::LightmapBlockSource;
use crate::lightmap_streaming::test_fixtures::*;
use crate::session::lightmap_residency::LightmapLevelView;
use crate::session::sh_async_workers::{ShAsyncWorkers, ShWorkerSource};
use crate::session::sh_residency::sync_manifest_test_fixture;
use crate::sh_streaming::controller::ShClusterRequest;
use crate::streaming::cell_demand::{CellDemand, DemandFrame};
use crate::streaming::drain_budget::DrainClass;
use crate::streaming::request::StreamResource;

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
    level: &mut LevelStreaming,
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
) -> StreamingFrame<'a> {
    StreamingFrame {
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
) -> StreamingFrame<'a> {
    StreamingFrame {
        settling: true,
        ..frame(visible_cells, camera_cell, cpu)
    }
}

/// The renderer installs every pair of the parked lightmap batch.
fn renderer_installs_lightmap_batch(level: &mut LevelStreaming) -> Vec<u32> {
    let lightmap = level.lightmap_mut().expect("lightmap session");
    let Some(batch) = lightmap.take_drain_batch_for_renderer() else {
        return Vec::new();
    };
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

// AC 19: with SH and lightmap demand both pending through the level-scope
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
    let (decode, queue) = spawn_decode_pool().unwrap();
    let (mut workers, sh_route) = ShAsyncWorkers::prepare_with_source(sh_source, queue.clone());
    let lightmap_source = TestBlockSource::with_log(corridor_blocks(64, false), Arc::clone(&log));
    let set = corridor_set();
    let mut lightmap = lightmap_session(&lightmap_source);
    let mut routes = LevelRoutes::default();
    routes[StreamResource::Sh] = Some(Box::new(sh_route));
    routes[StreamResource::LightmapBlock] = lightmap.take_route(&queue);
    let reads = LevelReadIssuer::spawn(decode, routes, None).unwrap();
    workers.attach_issuer(reads.issuer().clone());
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
                },
                false,
                &mut drain,
            )
            .unwrap();
        drain.admit().unwrap();
        lightmap
            .finish_drain(&drain, Some(reads.issuer()), false)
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

    // SH's workers drop their handle before the owner joins the thread.
    drop(workers);
    drop(lightmap);
    drop(reads);
}

// A lightmap-only level spawns the decode pool with its issuer;
// every pair decodes on a `stream-decode-*` thread, never on the issuer that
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
    let mut level = LevelStreaming::default();
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(lightmap_session(&source));
    let mut installed = Vec::new();
    wait_until("camera 0's pairs", || {
        installed.extend(renderer_installs_lightmap_batch(&mut level));
        level
            .prepare_drains(&mut None, Some(&set), frame(&visible, 0, &cpu))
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
    level.retire(&mut None);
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
    let mut level = LevelStreaming::default();
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(lightmap_session(&source));
    let mut admitted_items = 0;
    wait_until("camera 0's pairs admitted", || {
        level
            .prepare_drains(&mut None, Some(&set), frame(&visible, 0, &cpu))
            .unwrap();
        let admission = level.admission();
        for resource in StreamResource::ALL {
            assert_eq!(admission[resource], level.drain.admission(resource));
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
    level.clear_admission();
    assert_eq!(level.admission(), DrainAdmission::default());
    level.retire(&mut None);

    // The step reads the admission between its two halves, and a frame that
    // streams nothing clears it first.
    let hooks = include_str!("hooks.rs");
    let prepare = hooks
        .find("let sh_batch = self.prepare_streaming_drains(")
        .expect("the step prepares");
    let read = hooks
        .find("let admission = self.level_streaming.admission();")
        .expect("the step reads the admission");
    let drain = hooks
        .find("self.drain_lightmap_streaming(renderer, cpu, now_seconds)?;")
        .expect("the step drains");
    assert!(prepare < read && read < drain);
    // The probe drain runs every frame, batch or none, on the frame's own
    // clock; its stream's failure ends the step, and a decline takes the
    // renderer's batches out with it.
    let probes = hooks
        .find("self.drain_probe_streaming(renderer, level, cpu, probe_mode)?;")
        .expect("the step drains the probes");
    assert!(drain < probes);
    assert!(hooks.contains("landing_mode(frame.settling, now_seconds)"));
    // Each frame's streaming time starts at zero, and the probe drain's,
    // planning included, counts toward the one ceiling SH's budget reads.
    let begin = hooks
        .find("renderer.begin_streaming_drains();")
        .expect("the step starts the frame's sum");
    assert!(begin < prepare);
    assert!(hooks.contains("let planned = probe.take_plan_time();"));
    assert!(hooks.contains("renderer.add_streaming_drain_time(planned + started.elapsed());"));
    assert!(hooks.contains("renderer.drop_lightmap_batches(set);"));
    let applied = hooks
        .find("self.level_streaming.apply_probe_drain(result)?;")
        .expect("the probe drain's answer is applied");
    let dropped = hooks
        .find("renderer.drop_reflection_probe_batches(set);")
        .expect("a declined level's batches drop");
    assert!(probes < applied && applied < dropped);
    assert!(hooks.contains("self.level_streaming.clear_admission();"));
}

// AC 13 / P3: a reload while a pair's second half is being read discards the
// old generation's pair and releases its buffers; the new generation reads
// the block afresh and never sees an old completion.
#[test]
fn reload_discards_the_old_generations_pair_and_rereads_it() {
    let log = Arc::new(ReadLog::default());
    let source = TestBlockSource::with_log(corridor_blocks(64, true), Arc::clone(&log));
    let set = corridor_set();
    let visible = VisibleCells::Culled(Vec::new());
    let cpu = StageFrame::default();
    let mut level = LevelStreaming::default();
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(lightmap_session(&source));
    let old_ledger = Arc::downgrade(level.lightmap().unwrap().ledger());
    let old_generation = level.lightmap().unwrap().controller().generation();

    // Camera 6 demands blocks 5 and 6; block 6's shadowmask read is held.
    let held = source.spec(6).shadowmask.clone().unwrap().start;
    log.gate.hold(held);
    level
        .prepare_drains(&mut None, Some(&set), frame(&visible, 6, &cpu))
        .unwrap();
    log.wait_for_reads(4);

    level.retire(&mut None);
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(lightmap_session(&source));
    assert_ne!(
        level.lightmap().unwrap().controller().generation(),
        old_generation
    );
    for _ in 0..3 {
        renderer_installs_lightmap_batch(&mut level);
        level
            .prepare_drains(&mut None, Some(&set), frame(&visible, 6, &cpu))
            .unwrap();
        assert!(level.is_retiring(), "the held read has not returned");
    }
    assert_eq!(log.count(), 4, "no new reads while the old issuer retires");

    log.gate.release(held);
    let mut installed = Vec::new();
    wait_until("the reloaded level's pairs", || {
        installed.extend(renderer_installs_lightmap_batch(&mut level));
        level
            .prepare_drains(&mut None, Some(&set), frame(&visible, 6, &cpu))
            .unwrap();
        installed.len() == 2
    });
    installed.sort_unstable();
    assert_eq!(installed, vec![5, 6]);
    assert!(
        old_ledger.upgrade().is_none(),
        "the old route and its read buffers are gone"
    );
    let counters = level.lightmap().unwrap().controller().counters();
    assert_eq!(counters.stale_completions, 0);
    assert_eq!(counters.installs, 2);
    assert_eq!(log.reads_at(held), 2, "held once, then read afresh");
}

// AC 13 / P9 and P12: SH and lightmap blocks stream through one level issuer
// and both install; unload then releases the workers, the issuer, every
// manifest clone, and the sessions.
#[test]
fn sh_and_lightmap_stream_through_one_issuer_and_unload_releases_everything() {
    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = Arc::clone(world.sh_stream_manifest().expect("id 50 selects streaming"));
    let sh_baseline = Arc::strong_count(&manifest);
    let mut sh =
        ShStreamingSession::from_manifest(Arc::clone(&manifest), sh_hints(&manifest)).unwrap();
    sh.set_mode_for_test(ShStreamingMode::Async);
    let mut sh = Some(sh);

    let source = TestBlockSource::new(corridor_blocks(64, true));
    let set = corridor_set();
    let mut level = LevelStreaming::default();
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(lightmap_session(&source));
    let ledger = Arc::downgrade(level.lightmap().unwrap().ledger());

    // Cell 0 is SH's one cell and the corridor's camera 0.
    let visible = VisibleCells::Culled(vec![0]);
    let cpu = StageFrame::default();
    let mut installed = BTreeSet::new();
    wait_until("SH and lightmap installs", || {
        let batch = level
            .prepare_drains(&mut sh, Some(&set), frame(&visible, 0, &cpu))
            .unwrap();
        sh.as_mut().unwrap().accept_drain_for_test(&batch).unwrap();
        installed.extend(renderer_installs_lightmap_batch(&mut level));
        sh.as_ref().unwrap().all_targets_sampleable()
            && [0, 1, 2].iter().all(|block| installed.contains(block))
    });
    let controller = level.lightmap().unwrap().controller();
    assert_eq!(controller.phase(0), BlockPhase::Installed);
    assert!(Arc::strong_count(&manifest) > sh_baseline);
    assert!(Arc::strong_count(&source) > 1);

    level.retire(&mut sh);
    assert!(sh.is_none() && level.lightmap().is_none());
    wait_until("retired threads", || {
        level.poll_retirement();
        !level.is_retiring()
    });
    assert_eq!(
        Arc::strong_count(&manifest),
        sh_baseline,
        "SH manifest clones released"
    );
    assert_eq!(
        Arc::strong_count(&source),
        1,
        "lightmap source clones released"
    );
    assert!(ledger.upgrade().is_none(), "lightmap route released");
    assert!(
        level.drain_capacity() > 0,
        "the drain buffer is kept for reuse"
    );
}

/// A session factory for levels that stream no SH.
fn no_sh(
    _: Arc<ShStreamManifest>,
    _: ShStreamingMode,
    _: Option<Arc<ClusterHints>>,
    _: Option<LevelSetId>,
) -> anyhow::Result<ShStreamingSession> {
    unreachable!("the level streams no SH")
}

// SH alone through the production drain step: the level issuer spawns over
// SH's route, the cluster installs, and retirement then joins every thread
// and releases every manifest clone.
#[test]
fn sh_only_level_streams_through_the_level_drain_step_and_retires_cleanly() {
    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = Arc::clone(world.sh_stream_manifest().expect("id 50 selects streaming"));
    let baseline = Arc::strong_count(&manifest);
    let mut sh = Some(sh_session(Arc::clone(&manifest), ShStreamingMode::Async));
    let mut level = LevelStreaming::default();
    let visible = VisibleCells::Culled(vec![0]);
    let cpu = StageFrame::default();

    wait_until("the SH install", || {
        let batch = level
            .prepare_drains(&mut sh, None, frame(&visible, 0, &cpu))
            .unwrap();
        sh.as_mut().unwrap().accept_drain_for_test(&batch).unwrap();
        sh.as_ref().unwrap().all_targets_sampleable()
    });
    assert!(level.lightmap().is_none());
    assert!(Arc::strong_count(&manifest) > baseline);

    level.retire(&mut sh);
    assert!(sh.is_none());
    wait_until("retired threads", || {
        level.poll_retirement();
        !level.is_retiring()
    });
    assert_eq!(
        Arc::strong_count(&manifest),
        baseline,
        "workers, issuer and session released"
    );
}

// The frame's Settling flag reaches SH through the production drain step: on
// one fallback frame a Running frame leaves its drawn cluster at the band class
// the reach gave it, and a Settling frame demands it in full.
#[test]
fn settling_flag_lifts_the_sh_hold_through_the_level_drain_step() {
    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = Arc::clone(world.sh_stream_manifest().expect("id 50 selects streaming"));
    let mut sh = Some(sh_session(manifest, ShStreamingMode::SyncProof));
    let mut level = LevelStreaming::default();
    // Past the default lead, so its one cell is in the reach yet not mandatory.
    let set = residency_set(1, &[(0, 0, 24)], 32);
    level.install_cell_demand(CellDemand::new(set.max_lead));
    let visible = VisibleCells::Culled(vec![0]);
    let cpu = StageFrame::default();
    let solid = StreamingFrame {
        path: VisibilityPath::SolidCellFallback,
        ..frame(&visible, 0, &cpu)
    };

    let held = level.prepare_drains(&mut sh, Some(&set), solid).unwrap();
    assert_eq!(sh.as_ref().unwrap().settle_set_targets(), Some(0));
    sh.as_mut().unwrap().accept_drain_for_test(&held).unwrap();

    let settling = StreamingFrame {
        settling: true,
        ..solid
    };
    level.prepare_drains(&mut sh, Some(&set), settling).unwrap();
    assert_eq!(sh.as_ref().unwrap().settle_set_targets(), Some(1));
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
    let solid = StreamingFrame {
        path: VisibilityPath::SolidCellFallback,
        ..frame(&visible, 0, &cpu)
    };
    for (residency_set, frame) in [
        (None, solid),
        (Some(&set), solid),
        (
            Some(&set),
            StreamingFrame {
                camera_cell: None,
                ..solid
            },
        ),
    ] {
        let mut sh = Some(sh_session(
            Arc::clone(&manifest),
            ShStreamingMode::SyncProof,
        ));
        let mut level = LevelStreaming::default();
        level.install_cell_demand(CellDemand::new(set.max_lead));
        let batch = level.prepare_drains(&mut sh, residency_set, frame).unwrap();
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
        set: None,
    };
    let mut level = LevelStreaming::default();
    let mut sh = None;
    assert!(level.ensure_sessions(&mut sh, wanted, no_sh).unwrap());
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
        assert!(level.ensure_sessions(&mut sh, wanted, no_sh).unwrap());
        level
            .prepare_drains(
                &mut sh,
                Some(view.residency_set),
                settling_frame(&visible, 0, &cpu),
            )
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
    let make_sh = |manifest, mode, _: Option<Arc<ClusterHints>>, _: Option<LevelSetId>| {
        anyhow::Ok(sh_session(manifest, mode))
    };
    let wanted = |mode| WantedStreaming {
        sh: Some((&sh_manifest, mode)),
        lightmap: Some(view),
        cluster_directory: world.cluster_directory(),
        residency_set: world.cell_residency_set.as_ref(),
        probe: None,
        set: None,
    };
    let mut level = LevelStreaming::default();
    let mut sh = None;
    assert!(
        level
            .ensure_sessions(&mut sh, wanted(ShStreamingMode::SyncProof), make_sh)
            .unwrap()
    );
    let generation = level.lightmap().unwrap().controller().generation();

    // One frame as the app runs it: both drains, the renderer accepting all.
    let cpu = StageFrame::default();
    let visible = VisibleCells::Culled(vec![0]);
    let mut run_frame = |level: &mut LevelStreaming, sh: &mut Option<ShStreamingSession>| {
        let batch = level
            .prepare_drains(sh, Some(view.residency_set), frame(&visible, 0, &cpu))
            .unwrap();
        sh.as_mut().unwrap().accept_drain_for_test(&batch).unwrap();
        model_drains_lightmap(level, &mut model);
    };
    wait_until("the mandatory blocks install", || {
        run_frame(&mut level, &mut sh);
        let lightmap = level.lightmap().unwrap().controller();
        [0, 1]
            .iter()
            .all(|&block| lightmap.phase(block) == BlockPhase::Installed)
    });

    assert!(
        level
            .ensure_sessions(&mut sh, wanted(ShStreamingMode::Async), make_sh)
            .unwrap()
    );
    assert!(
        sh.as_ref()
            .unwrap()
            .is_for(&sh_manifest, ShStreamingMode::Async)
    );
    let lightmap = level.lightmap().expect("the lightmap session is kept");
    assert_eq!(lightmap.controller().generation(), generation);
    for block in [0, 1] {
        assert_eq!(lightmap.controller().phase(block), BlockPhase::Installed);
    }

    // SH now streams through the next issuer, and every lightmap outcome
    // still applies against the same pool.
    wait_until("the async SH install and the band block", || {
        run_frame(&mut level, &mut sh);
        sh.as_ref().unwrap().all_targets_sampleable()
            && level.lightmap().unwrap().controller().phase(2) == BlockPhase::Installed
    });
    assert_eq!(
        level.lightmap().unwrap().controller().generation(),
        generation
    );
}

// A level's sessions all fill the set its first one was made for: an SH mode
// change while another set is published moves none of them.
#[test]
fn sh_mode_change_mid_level_keeps_the_levels_renderer_set() {
    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = world.sh_stream_manifest().expect("id 50 streams");
    let own = Some(LevelSetId::for_test(1));
    let published = Some(LevelSetId::for_test(2));
    let mut level = LevelStreaming::default();
    let mut sh = None;
    let mut made_for = Vec::new();
    for (mode, set) in [
        (ShStreamingMode::SyncProof, own),
        (ShStreamingMode::Async, published),
    ] {
        let wanted = WantedStreaming {
            sh: Some((manifest, mode)),
            lightmap: None,
            cluster_directory: world.cluster_directory(),
            residency_set: None,
            probe: None,
            set,
        };
        level
            .ensure_sessions(&mut sh, wanted, |manifest, mode, _, set| {
                made_for.push(set);
                anyhow::Ok(sh_session(manifest, mode))
            })
            .unwrap();
    }
    assert_eq!(made_for, [own, own]);
    assert_eq!(level.set(), own);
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
        set: None,
    };
    let mut level = LevelStreaming::default();
    let mut sh = None;
    assert!(level.ensure_sessions(&mut sh, wanted, no_sh).unwrap());

    let cpu = StageFrame::default();
    let visible = VisibleCells::Culled(vec![0]);
    let residency_set = LightmapLevelView::of(&world).unwrap().residency_set;
    level
        .prepare_drains(&mut sh, Some(residency_set), frame(&visible, 0, &cpu))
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
            !level.ensure_sessions(&mut sh, wanted, no_sh).unwrap(),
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
    let make_sh = |manifest, mode, _: Option<Arc<ClusterHints>>, _: Option<LevelSetId>| {
        anyhow::Ok(sh_session(manifest, mode))
    };
    let wanted = WantedStreaming {
        sh: Some((&sh_manifest, ShStreamingMode::SyncProof)),
        lightmap: Some(view),
        cluster_directory: world.cluster_directory(),
        residency_set: world.cell_residency_set.as_ref(),
        probe: None,
        set: None,
    };
    let mut level = LevelStreaming::default();
    let mut sh = None;
    assert!(level.ensure_sessions(&mut sh, wanted, make_sh).unwrap());

    // SH's batch is out when the renderer declines the lightmap.
    let cpu = StageFrame::default();
    let visible = VisibleCells::Culled(vec![0]);
    let sh_batch = level
        .prepare_drains(&mut sh, Some(view.residency_set), frame(&visible, 0, &cpu))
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
    let parked = level.lightmap.as_ref().expect("the issuer keeps it parked");
    assert!(parked.is_declined());
    let controller = parked.controller();
    assert_eq!(controller.in_hand_bytes(), 0, "parking holds no pair");
    assert_eq!(controller.permits_in_use(), 0);
    sh.as_mut()
        .expect("SH outlives the decline")
        .accept_drain_for_test(&sh_batch)
        .unwrap();

    // Later frames keep SH's session (and its residency): the declined
    // lightmap session stays parked, and the lightmap never returns.
    let sh_generation = sh.as_ref().unwrap().generation();
    for _ in 0..3 {
        assert!(level.ensure_sessions(&mut sh, wanted, make_sh).unwrap());
        assert!(level.lightmap().is_none());
        assert_eq!(
            sh.as_ref().unwrap().generation(),
            sh_generation,
            "SH is kept, not recreated"
        );
        let sh_batch = level
            .prepare_drains(&mut sh, Some(view.residency_set), frame(&visible, 0, &cpu))
            .unwrap();
        sh.as_mut()
            .unwrap()
            .accept_drain_for_test(&sh_batch)
            .unwrap();
    }
    capture.assert_logged_once(log::Level::Warn, "does not stream this level's lightmap");
}

/// One frame of a lightmap-only level: its renderer drain answers `failure`,
/// or the pool model installs the batch.
fn lightmap_drain_frame(
    level: &mut LevelStreaming,
    wanted: WantedStreaming<'_>,
    model: &mut postretro_render_cpu::lightmap_pool::LightmapPoolModel,
    failure: Option<LightmapResidencyDrainError>,
) {
    let mut sh = None;
    assert!(level.ensure_sessions(&mut sh, wanted, no_sh).unwrap());
    let cpu = StageFrame::default();
    let visible = VisibleCells::Culled(vec![0]);
    let residency_set = wanted.lightmap.unwrap().residency_set;
    level
        .prepare_drains(&mut sh, Some(residency_set), frame(&visible, 0, &cpu))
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
        set: None,
    };
    let mut level = LevelStreaming::default();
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
        set: None,
    };
    let mut level = LevelStreaming::default();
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
    let mut sh = None;
    for _ in 0..3 {
        assert!(
            !level.ensure_sessions(&mut sh, wanted, no_sh).unwrap(),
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
    let mut level = LevelStreaming::default();
    level.install_cell_demand(CellDemand::new(corridor_set().max_lead));
    level.install_lightmap(lightmap_session(&source));
    let mut sh = None;

    // Camera 6 demands blocks 5 and 6; frames run until a batch carries them.
    let mut drained = Vec::new();
    wait_until("a batch with ready pairs", || {
        level
            .prepare_drains(&mut sh, Some(&set), frame(&visible, 6, &cpu))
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
        .prepare_drains(&mut sh, Some(&set), frame(&visible, 6, &cpu))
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
            .prepare_drains(&mut sh, Some(&set), frame(&visible, 6, &cpu))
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

// Regression: a retiring issuer blocked delivering into a kept lightmap
// session's full old completion queue never finished, because retirement
// emptied that queue only once the issuer had.
#[test]
fn retirement_empties_the_old_completion_queue_its_issuer_is_blocked_on() {
    use crate::lightmap_streaming::route::{
        LightmapCompletion, LightmapReadResult, LightmapRouteLedger,
    };
    use crate::streaming::request::{ReadIdentity, ReadRanges, ReadRequest};

    let (completions, queue) = std::sync::mpsc::sync_channel(1);
    let issuer = std::thread::spawn(move || {
        for key in 0..3 {
            let request = ReadRequest {
                resource: StreamResource::LightmapBlock,
                key,
                class: DrainClass::Visible,
                identity: ReadIdentity {
                    generation: 1,
                    content_tag: [0; 32],
                    item_hash: [0; 32],
                },
                ranges: ReadRanges::one(0..64),
            };
            let _ = completions.send(LightmapCompletion {
                request,
                result: LightmapReadResult::Cancelled,
                charged_bytes: 0,
            });
        }
    });
    let mut retirement = StreamingRetirement::default();
    retirement.add_threads(vec![issuer]);
    retirement.drain_completions(Box::new((queue, Arc::new(LightmapRouteLedger::default()))));
    wait_until("the blocked issuer to finish", || retirement.try_finish());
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
    use crate::startup::settle_hold::{SETTLE_TIMEOUT, SettleRelease, settle_decision};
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
        set: None,
    };
    let make_sh = |manifest, mode, _, _| anyhow::Ok(sh_session(manifest, mode));
    let mut level = LevelStreaming::default();
    let mut sh = None;
    let cpu = StageFrame::default();
    let visible = VisibleCells::Culled(vec![0]);
    let capture = LogCapture::start();

    let refuse = |level: &mut LevelStreaming, sh: &mut Option<ShStreamingSession>| {
        let batch = level
            .prepare_drains(sh, None, settling_frame(&visible, 0, &cpu))
            .unwrap();
        assert_eq!(batch.ready.len(), 1);
        sh.as_mut()
            .unwrap()
            .apply_controller_outcome(ShDrainOutcome {
                refused: vec![0],
                ..Default::default()
            })
            .unwrap();
    };
    level
        .ensure_sessions(&mut sh, wanted(ShStreamingMode::SyncProof), make_sh)
        .unwrap();
    let first_generation = sh.as_ref().unwrap().generation();
    refuse(&mut level, &mut sh);
    let report = crate::streaming::request::PerResource([
        ResourceSettle::of(Some(sh.as_ref().unwrap().unsettled_targets())),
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
        .prepare_drains(&mut sh, None, frame(&visible, 0, &cpu))
        .unwrap();
    assert!(batch.ready.is_empty());
    sh.as_mut()
        .unwrap()
        .apply_controller_outcome(ShDrainOutcome::default())
        .unwrap();
    level
        .ensure_sessions(&mut sh, wanted(ShStreamingMode::Async), make_sh)
        .unwrap();
    assert_ne!(sh.as_ref().unwrap().generation(), first_generation);
    level
        .ensure_sessions(&mut sh, wanted(ShStreamingMode::SyncProof), make_sh)
        .unwrap();
    refuse(&mut level, &mut sh);
    capture.assert_logged_once(log::Level::Warn, "device limit refused cluster 0");

    // Even the same bytes loaded anew form another level lifetime.
    let reloaded = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let reloaded_manifest = Arc::clone(reloaded.sh_stream_manifest().unwrap());
    capture.clear();
    level
        .ensure_sessions(
            &mut sh,
            WantedStreaming {
                sh: Some((&reloaded_manifest, ShStreamingMode::SyncProof)),
                lightmap: None,
                cluster_directory: reloaded.cluster_directory(),
                residency_set: None,
                probe: None,
                set: None,
            },
            make_sh,
        )
        .unwrap();
    refuse(&mut level, &mut sh);
    capture.assert_logged_once(log::Level::Warn, "device limit refused cluster 0");
}
