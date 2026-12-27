//! One residency walk's streaming state: the level's lightmap session at its levers, over a fresh pool mirror.
//! See: context/lib/rendering_pipeline.md §4

use std::ops::Range;
use std::sync::Arc;

use postretro_level_loader::LevelWorld;
use postretro_render_cpu::lightmap_pool::{PerPool, PoolDemand, PoolKind};

use super::baked_set::cell_block_ranges;
use super::frame_driver::FrameDriver;
use super::levers::Levers;
use super::modes::ReadsMode;
use super::pool_mirror::{self, PoolMirror, pool_sizing};
use super::seam_region::{BoundInputs, CellGraph, RegionSwitch, SeamRegion};
use super::{LightmapLevelView, LightmapPreloadSummary, LightmapStreamingSession};
use crate::render::LevelSetId;
use crate::session::level_streaming::SessionStreaming;
use crate::session::level_streaming::test_fixture::RunningLoad;
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::cluster_hints::decode_level_hints;
use crate::streaming::issuer_busy::IssuerBusyLog;

/// One run's streaming state before its first frame: the level's lightmap
/// session at its levers inside the level's streaming load, driven over a fresh pool
/// mirror. The walks and the world-pose replay (`world_poses`) share it.
pub(super) struct Rig<'w> {
    pub(super) view: LightmapLevelView<'w>,
    /// Each cell's blocks: what a drawn cell draws.
    pub(super) cell_blocks: Vec<Range<u32>>,
    /// The lead L in fixed point.
    pub(super) lead: u32,
    pub(super) driver: FrameDriver,
    /// The issuer's busy time on this run's reads.
    pub(super) issuer_busy: Arc<IssuerBusyLog>,
}

impl<'w> Rig<'w> {
    pub(super) fn new(world: &'w LevelWorld, levers: Levers, reads: ReadsMode) -> Self {
        let view = LightmapLevelView::of(world).expect("the PRL streams its lightmap");
        let cell_blocks = cell_block_ranges(
            view.manifest
                .lightmap_index()
                .records
                .iter()
                .map(|record| record.cell_id),
            world.cells.len(),
        );

        let hints = decode_level_hints(world.cluster_directory()).expect("id-49 hints");
        let mut session =
            LightmapStreamingSession::new(view, hints.as_deref()).expect("lightmap session");
        // L is the level's: set on the stage, which every frame hands the
        // lightmap demand.
        let mut stage = CellDemand::new(view.residency_set.max_lead);
        stage.set_lead_metres(levers.lead_metres);
        let lead = stage.lead();
        session.controller.set_lead(lead);
        if let Some(cap) = levers.in_hand_cap {
            cap.apply(&mut session.controller);
        }
        if let Some(slices) = levers.slice_count {
            slices.apply(&mut session.controller);
        }
        let mirror = PoolMirror::new(
            view.manifest,
            pool_sizing(world, levers.pool_layers),
            reads.retire_clock(),
        )
        .land_after(pool_mirror::BATCH_LANDING_DRAINS);
        let mirror = plan_at(mirror, levers);
        let issuer_busy = Arc::new(IssuerBusyLog::default());
        let mut streaming = SessionStreaming::default();
        streaming.install_issuer_busy_log(Arc::clone(&issuer_busy));
        if let Some(cap) = levers.drain_cap {
            cap.apply(&mut streaming);
        }
        let mut level = RunningLoad::over(streaming, LevelSetId::for_test(1));
        level.install_cell_demand(stage);
        level.install_lightmap(session);
        let full = PerPool::from_fn(|kind: PoolKind| mirror.model().live_layers(kind));
        let mut driver = FrameDriver::new(level, mirror, reads, cell_blocks.clone());
        if let Some(place) = levers.size_changes.region {
            let index = view.manifest.lightmap_index();
            let inputs = BoundInputs {
                residency_set: view.residency_set,
                cell_blocks: &cell_blocks,
                demand: &PoolDemand::of_indices(index, view.manifest.shadowmask_index()),
            };
            let region = SeamRegion::of(&CellGraph::of(world), &inputs, place, full);
            driver.switch_at(RegionSwitch::new(region, full));
        }
        Self {
            view,
            cell_blocks,
            lead,
            driver,
            issuer_busy,
        }
    }

    /// A synchronous preload approximating a settled entry: the spawn cell's
    /// mandatory set, read and installed in one drain before the first frame.
    pub(super) fn preload(&mut self, spawn_cell: u32) -> LightmapPreloadSummary {
        let (session, mirror) = self.driver.session_and_mirror();
        session.update_camera_set(self.view.residency_set, spawn_cell);
        let summary = session
            .preload(&[], |batch| Ok(mirror.drain(batch)))
            .expect("settled-entry preload");
        assert_eq!(summary.deferred, 0, "a fresh pool never defers a preload");
        assert!(session.settled(), "spawn set resident after preload");
        mirror.begin_play();
        summary
    }
}

/// `mirror` planning its drains at `levers`: on their drain budget's priced
/// clock, else lifted, in their step order, else production's.
pub(super) fn plan_at(mirror: PoolMirror, levers: Levers) -> PoolMirror {
    mirror
        .budget(levers.drain_limits())
        .price_target_units(levers.target_unit_ns())
        .step_order(levers.step_order.unwrap_or_default())
        .size_changes(levers.size_changes)
}
