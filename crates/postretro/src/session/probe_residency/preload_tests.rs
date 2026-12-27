//! Capture's synchronous probe preload over a real streamed PRL: the view's
//! settle set installs in one settled batch, and drawn probes past the pool
//! are counted as refused.
//! See: context/lib/rendering_pipeline.md §4, §7.8

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::reflection_probes::ReflectionProbeClass::Water;
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::reflection_probe_pool::{PROBE_INSTALL_SETTLED_TIME, ProbeInstallMode};
use postretro_renderer::LevelSetId;
use postretro_visibility::{VisibilityPath, VisibleCells};

use super::test_fixture::{PROBES, PoolStandIn, StreamedProbePrl, stored_tiles};
use super::tests::set_entries;
use super::{PreloadedProbes, ProbeLevelData, ProbeLevelView, ProbePreloadSummary, preload_probes};
use crate::lightmap_streaming::test_fixtures::PORTAL;
use crate::probe_streaming::controller::ProbeDemandFrame;
use crate::probe_streaming::tables::PerClass;
use crate::streaming::cell_demand::CellDemand;

/// Preloads the fixture (water bound 2: three slots) at camera cell 0 seeing
/// `visible`, into a stand-in for load 31's pools.
fn preload(visible: VisibleCells) -> (ProbePreloadSummary, PoolStandIn) {
    preload_views(&[visible])
}

/// [`preload`] of each of `views` in turn through one set of pools. The
/// summary is the last view's.
fn preload_views(views: &[VisibleCells]) -> (ProbePreloadSummary, PoolStandIn) {
    let mut run = PreloadRun::new();
    let mut last = None;
    for visible in views {
        last = Some(run.view(0, PORTAL, visible));
    }
    (last.expect("at least one view"), run.pools)
}

/// Views of the fixture preloaded one after another into load 31's pools. Its
/// last cell has no baked set, as a solid cell has none.
struct PreloadRun {
    world: LevelWorld,
    residency_set: CellResidencySetSection,
    pools: PoolStandIn,
    preloaded: PreloadedProbes,
}

const SOLID_CELL: u32 = PROBES - 1;

impl PreloadRun {
    fn new() -> Self {
        let world = StreamedProbePrl::write(2).load();
        let mut residency_set = world.cell_residency_set.clone().expect("a streamed level");
        let solid = residency_set.offsets[SOLID_CELL as usize];
        residency_set.offsets[PROBES as usize] = solid;
        residency_set.entries.truncate(solid as usize);
        let mut pools = PoolStandIn::new(LevelSetId::for_test(31), PerClass { water: 3, world: 0 });
        pools.synchronous = true;
        Self {
            world,
            residency_set,
            pools,
            preloaded: PreloadedProbes::default(),
        }
    }

    fn view(
        &mut self,
        camera_cell: u32,
        path: VisibilityPath,
        visible: &VisibleCells,
    ) -> ProbePreloadSummary {
        let view = ProbeLevelView::of(&self.world).expect("a streamed probe level");
        let cells = CellDemand::new(self.residency_set.max_lead).frame(
            &self.residency_set,
            camera_cell,
            path,
            visible,
        );
        let mut modes = Vec::new();
        let summary = preload_probes(
            ProbeLevelData::build(view, None).unwrap(),
            &view.section.probes,
            LevelSetId::for_test(31),
            ProbeDemandFrame {
                cells,
                main_view_cells: visible,
            },
            &mut self.preloaded,
            |batch| {
                modes.push(batch.mode);
                Ok(self.pools.drain(batch))
            },
        )
        .expect("the preload installs");
        assert!(
            modes.len() <= 1
                && modes
                    .iter()
                    .all(|mode| matches!(mode, ProbeInstallMode::Settled)),
            "at most one batch, and that one settled: full weight from the first captured frame"
        );
        summary
    }

    fn resident(&self) -> Vec<u32> {
        self.pools
            .resident(Water)
            .into_iter()
            .map(|(probe, _, _)| probe)
            .collect()
    }
}

// The captured view's settle set (its mandatory probes, every drawn one
// among them) is resident before the first frame, each slot holding its
// probe's stored record, every entry at full weight.
#[test]
fn the_capture_preload_makes_the_views_settle_set_resident_at_full_weight() {
    let (summary, pools) = preload(VisibleCells::Culled(vec![0]));
    assert_eq!(summary.slots.water, 3);
    assert_eq!(summary.bounds.water, 2);
    assert_eq!(summary.refused, PerClass::default());
    assert_eq!(summary.installed.water, summary.settle_set.water);
    let resident = pools.resident(Water);
    assert_eq!(resident.len(), summary.installed.water);
    for (probe, colour, distance) in resident {
        assert_eq!((colour, distance), stored_tiles(probe));
    }
    assert!(set_entries(&pools).all(|(_, installed)| installed == PROBE_INSTALL_SETTLED_TIME));
}

// A view drawing all five probes into three slots installs the camera
// cell's fit set and counts the two drawn probes outside it as refused, for
// the capture report; the capture still renders, with them unbound.
#[test]
fn the_capture_preload_counts_drawn_probes_past_the_pool_as_refused() {
    let (summary, pools) = preload(VisibleCells::Culled((0..PROBES).collect()));
    assert_eq!(summary.settle_set.water, PROBES as usize);
    assert_eq!(summary.refused.water, 2);
    assert_eq!(summary.total_refused(), 2);
    assert_eq!(summary.installed.water, 3);
    let resident: Vec<u32> = pools
        .resident(Water)
        .into_iter()
        .map(|(probe, _, _)| probe)
        .collect();
    assert_eq!(resident, [0, 1, 2]);
}

// Regression: a second preload planned into pools it took for empty, and the
// renderer refused every probe the first had left there.
#[test]
fn a_later_capture_preload_leaves_what_a_first_one_would() {
    let near = || VisibleCells::Culled(vec![0]);
    let all = || VisibleCells::Culled((0..PROBES).collect());
    for (views, alone) in [
        ([near(), near()], near()),
        ([all(), near()], near()),
        ([near(), all()], all()),
    ] {
        let (first_summary, first) = preload(alone);
        let (summary, pools) = preload_views(&views);
        assert_eq!(summary, first_summary);
        assert_eq!(pools.resident(Water), first.resident(Water));
    }
}

// A run that preloads its held view every tick asks for nothing while the view
// stands still.
#[test]
fn a_repeated_capture_preload_asks_for_no_drain() {
    let near = || VisibleCells::Culled(vec![0]);
    let (_, once) = preload(near());
    let (_, thrice) = preload_views(&[near(), near(), near()]);
    assert_eq!((once.drains, thrice.drains), (1, 1));
}

// Play keeps the last cell's probes while the camera is in a wall or outside
// the hull, and so does a run that preloads view after view. A camera that has
// stood in no cell has none to keep.
#[test]
fn a_view_from_a_solid_cell_keeps_the_probes_of_the_last_cell_a_view_stood_in() {
    let nothing = VisibleCells::Culled(Vec::new());
    let from_the_wall = |run: &mut PreloadRun| {
        run.view(SOLID_CELL, VisibilityPath::SolidCellFallback, &nothing);
        run.resident()
    };
    let mut run = PreloadRun::new();
    assert!(
        from_the_wall(&mut run).is_empty(),
        "no view stood in a cell"
    );
    run.view(0, PORTAL, &nothing);
    let of_the_room = run.resident();
    assert!(!of_the_room.is_empty());
    assert_eq!(from_the_wall(&mut run), of_the_room);
    assert_eq!(from_the_wall(&mut run), of_the_room);

    // A frame between two ticks looks in from a second room.
    let held_cell = run.preloaded.held_cell();
    run.view(1, PORTAL, &nothing);
    assert_ne!(run.resident(), of_the_room);
    run.preloaded.hold_cell(held_cell);
    assert_eq!(from_the_wall(&mut run), of_the_room);

    run.preloaded.hold_cell(None);
    assert!(from_the_wall(&mut run).is_empty(), "the view stands alone");
}

// AC 34's capture half (P17): the preload reads landings, never its own plan.
// Where the drain places the view's probes and lands none, it fails rather
// than render with them unbound.
#[test]
fn the_capture_preload_fails_where_its_probes_are_placed_but_not_landed() {
    let prl = StreamedProbePrl::write(2);
    let world = prl.load();
    let view = ProbeLevelView::of(&world).expect("a streamed probe level");
    let data = ProbeLevelData::build(view, None).unwrap();
    let set = LevelSetId::for_test(32);
    let mut pools = PoolStandIn::new(set, PerClass { water: 3, world: 0 });
    let visible = VisibleCells::Culled(vec![0]);
    let residency_set = world.cell_residency_set.as_ref().unwrap();
    let cells = CellDemand::new(residency_set.max_lead).frame(residency_set, 0, PORTAL, &visible);
    let failed = preload_probes(
        data,
        &view.section.probes,
        set,
        ProbeDemandFrame {
            cells,
            main_view_cells: &visible,
        },
        &mut PreloadedProbes::default(),
        |batch| Ok(pools.drain(batch)),
    )
    .expect_err("nothing landed");
    assert_eq!(pools.out(), 1);
    assert!(failed.to_string().contains("not landed"), "{failed}");
}
