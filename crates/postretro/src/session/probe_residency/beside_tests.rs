//! Probes of a load beside the running one, on frames that leave its probe
//! plan and drain no room, then all of it.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use std::sync::Arc;

use postretro_level_format::SectionId;
use postretro_level_format::reflection_probes::ReflectionProbeClass::Water;
use postretro_renderer::LevelSetId;
use postretro_stage_timing::StageFrame;
use postretro_visibility::VisibleCells;

use super::landing_mode;
use super::test_fixture::{PROBES, PoolStandIn, StreamedProbePrl};
use super::tests::session;
use crate::lightmap_streaming::test_fixtures::{PORTAL, wait_until};
use crate::probe_streaming::tables::PerClass;
use crate::session::level_streaming::test_fixture::{OneLoadFrame, RoomBeside};
use crate::session::level_streaming::{MAX_CONSECUTIVE_ROLLED_BACK_DRAINS, SessionStreaming};
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::load::LoadRank;
use crate::streaming::request::StreamResource;

// P68: records read while the drain has no room are charged once and wait
// with their permits; the next plan with room takes them, and none is read
// again.
#[test]
fn a_skipped_probe_drain_keeps_its_records_for_the_plan_that_runs() {
    const BESIDE: u64 = 2;
    let prl = StreamedProbePrl::write(PROBES);
    let world = prl.load();
    let source = Arc::clone(world.reflection_probe_stream.as_ref().unwrap());
    let read = || {
        let counters = source.read_counters();
        counters.section_bytes(SectionId::ReflectionProbes as u32)
    };
    let read_at_load = read();
    let beside = LevelSetId::for_test(BESIDE);
    let mut streaming = SessionStreaming::default();
    streaming.install_empty(LoadRank::Running, LevelSetId::for_test(1));
    let residency_set = world.cell_residency_set.as_ref().unwrap();
    let level = streaming.install_empty(LoadRank::Beside, beside);
    level.install_cell_demand(CellDemand::new(residency_set.max_lead));
    level.install_probe(session(&world, BESIDE));
    let mut pools = PoolStandIn::with_probes(
        beside,
        PerClass {
            water: PROBES as usize,
            world: 0,
        },
        PROBES,
    );

    let cells = VisibleCells::Culled((0..PROBES).collect());
    let cpu = StageFrame::default();
    let mut frame = |streaming: &mut SessionStreaming, room: RoomBeside| {
        let frame = OneLoadFrame {
            visible_cells: &cells,
            main_visible_cells: &cells,
            sh_visible_cells: &cells,
            camera_cell: Some(2),
            path: PORTAL,
            monotonic_seconds: 0.0,
            settling: true,
            cpu: &cpu,
        };
        let load = frame.load(beside, Some(residency_set));
        streaming
            .step_without_renderer(&cpu, std::iter::once(load), room)
            .unwrap();
        if room.probes.is_some() {
            let probe = streaming.load_mut(beside).unwrap().probe_mut().unwrap();
            let records = &world.reflection_probes.as_ref().unwrap().probes;
            let bounds = probe.take_plan_run().bounds;
            let mode = landing_mode(LoadRank::Beside, true, 0.0);
            probe
                .drain_to_renderer(records, mode, bounds, |batch| Ok(pools.drain(batch)))
                .expect("the stand-in's stream never fails");
        }
        let share = streaming.shared_drain().share(LoadRank::Beside);
        share.admission(StreamResource::ReflectionProbe).admitted
    };

    let mut charged = 0;
    let mut skip = |streaming: &mut SessionStreaming| {
        charged += frame(streaming, RoomBeside::NONE);
        charged
    };
    wait_until("a record admitted", || skip(&mut streaming) > 0);
    for _ in 0..2 * MAX_CONSECUTIVE_ROLLED_BACK_DRAINS {
        skip(&mut streaming);
    }
    let probe = streaming.load(beside).unwrap().probe().unwrap();
    let parked = probe.reads().cut().len();
    assert_eq!(parked, charged, "charged once each, all still in hand");
    assert!((0..PROBES).all(|id| !probe.controller().is_planned(Water, id)));

    let whole = RoomBeside::whole();
    wait_until("every probe landed", || {
        charged += frame(&mut streaming, whole);
        let probe = streaming.load(beside).unwrap().probe().unwrap();
        (0..PROBES).all(|id| probe.controller().is_landed(Water, id))
    });
    assert_eq!(charged, PROBES as usize, "each record charged once");
    let tile = source.tile_bytes(Water);
    assert_eq!(
        read() - read_at_load,
        u64::from(PROBES) * tile,
        "and read once"
    );
}
