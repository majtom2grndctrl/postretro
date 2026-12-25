//! The completed-reads walk repeats (AC 22, P37): on a fixed-cost clock its
//! budget cuts, and two runs of one walk place and cut the same pairs in
//! every drain.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds) · context/lib/testing_guide.md

use std::sync::Arc;
use std::time::Duration;

use postretro_camera_route::{Walk, WalkKind, bake_identity};
use postretro_render_cpu::frame_budget::{BudgetClock, BudgetLimits};
use postretro_render_cpu::lightmap_pool::{LIGHTMAP_BUDGET_STEPS, LightmapBudgetStep, PerPool};
use postretro_visibility::VisibleCells;

use super::baked_set::cell_block_ranges;
use super::frame_driver::{FrameDriver, FrameInput};
use super::levers::{DEFAULT_LEVERS, PINNED_DRAIN_BUDGET, drain_budget_from_env};
use super::modes::{ReadsMode, WalkModes};
use super::pool_mirror::{DrainPlacements, PoolMirror, RetireClock, first_parting};
use super::{DEFAULT_STEPS, LightmapStreamingSession, PRL_ENV, STEPS_ENV, run};
use crate::lightmap_streaming::source::LightmapBlockSource;
use crate::lightmap_streaming::test_fixtures::{
    BlockSpec, PORTAL, TestBlockSource, corridor_blocks, corridor_set,
};
use crate::session::level_streaming::test_fixture::RunningLoad;
use crate::streaming::cell_demand::CellDemand;

/// Two placement units a drain: every drain that admits three or more pairs
/// cuts one.
fn tight_clock() -> BudgetLimits<LIGHTMAP_BUDGET_STEPS> {
    BudgetLimits {
        time: Duration::from_nanos(2),
        clock: BudgetClock::UnitPriced([1; LIGHTMAP_BUDGET_STEPS]),
        ceilings: LightmapBudgetStep::CEILINGS,
    }
}

/// Up the corridor and back through the walk's frame driver, completed reads,
/// each batch landing one drain after it is asked, on `limits`: every drain's
/// placements and cuts.
fn corridor_walk(limits: Option<BudgetLimits<LIGHTMAP_BUDGET_STEPS>>) -> Vec<DrainPlacements> {
    const HEIGHTS: [u16; 7] = [12, 52, 16, 40, 20, 48, 12];
    let blocks: Vec<BlockSpec> = corridor_blocks(64, true)
        .into_iter()
        .zip(HEIGHTS)
        .map(|(block, height)| BlockSpec { height, ..block })
        .collect();
    let source = TestBlockSource::new(blocks);
    let set = corridor_set();
    let session = LightmapStreamingSession::with_source(
        Arc::clone(&source) as Arc<dyn LightmapBlockSource>,
        &set,
        None,
    )
    .unwrap();
    let mut mirror = PoolMirror::for_test_source(
        source.as_ref(),
        64,
        PerPool {
            lightmap: 8,
            mask: 8,
        },
        RetireClock::Frames,
        true,
    )
    .land_after(super::pool_mirror::BATCH_LANDING_DRAINS);
    mirror.set_budget(limits);
    let mut level = RunningLoad::default();
    level.install_cell_demand(CellDemand::new(set.max_lead));
    level.install_lightmap(session);
    let mut driver = FrameDriver::new(
        level,
        mirror,
        ReadsMode::CompletedReads,
        cell_block_ranges(0..7, 8),
    );
    for camera in (0..7u32).chain((0..7).rev()) {
        for _ in 0..3 {
            let drawn = [camera, (camera + 1).min(6)];
            let visible = VisibleCells::Culled(drawn.to_vec());
            driver.frame(
                FrameInput {
                    visible_cells: &visible,
                    sh_visible_cells: &visible,
                    camera_cell: camera,
                    path: PORTAL,
                    seconds: 0.0,
                },
                &set,
            );
        }
    }
    driver.mirror().stats.drain_log.clone()
}

fn cuts(log: &[DrainPlacements]) -> usize {
    log.iter()
        .map(|drain| drain.cut.len() + drain.band_cut.len())
        .sum()
}

// P37 (AC 22): on a priced clock the walk's budget cuts, and a second run of
// the same walk places and cuts the same pairs, in the same order, in every
// drain. The walk lands each batch one drain after its request.
#[test]
fn a_priced_walk_places_and_cuts_the_same_pairs_in_every_drain_twice() {
    let first = corridor_walk(Some(tight_clock()));
    assert!(cuts(&first) > 0, "the clock cuts: {first:?}");
    assert!(first.iter().any(|drain| !drain.placed.is_empty()));
    let second = corridor_walk(Some(tight_clock()));
    assert_eq!(first_parting(&first, &second), None);
    // The lifted walk cuts nothing, and repeats too.
    let lifted = corridor_walk(None);
    assert_eq!(cuts(&lifted), 0);
    assert_eq!(first_parting(&lifted, &corridor_walk(None)), None);
}

// P37: the comparison finds the first drain two logs part at.
#[test]
fn first_parting_names_the_first_drain_that_differs() {
    let drain = |placed: &[u32], cut: &[u32]| DrainPlacements {
        placed: placed.to_vec(),
        cut: cut.to_vec(),
        band_cut: Vec::new(),
    };
    let first = [drain(&[1], &[]), drain(&[2], &[3]), drain(&[], &[])];
    let mut second = first.to_vec();
    assert_eq!(first_parting(&first, &second), None);
    second[1] = drain(&[2, 3], &[]);
    assert_eq!(first_parting(&first, &second).map(|(at, ..)| at), Some(1));
    assert_eq!(
        first_parting(&first, &first[..2]).map(|(at, ..)| at),
        Some(2),
        "a run with a drain fewer parts at its end"
    );
}

/// Every drain of both walks, run twice at the walk's levers with completed
/// reads and its drain budget (the pinned clock unless a lever says
/// otherwise), and compared drain for drain (P37, AC 22). On demand: needs a
/// real PRL.
///
///   POSTRETRO_LIGHTMAP_WALK_PRL=$PWD/content/dev/maps/stress-pool-compaction.prl \
///     cargo test --release -p postretro-engine --bin postretro-engine \
///     completed_reads_walk_places_and_cuts_alike_twice -- --ignored --nocapture
#[test]
#[ignore = "measurement helper; set POSTRETRO_LIGHTMAP_WALK_PRL"]
fn completed_reads_walk_places_and_cuts_alike_twice() {
    let path = std::env::var(PRL_ENV).unwrap_or_else(|_| panic!("{PRL_ENV} must name a PRL"));
    let steps = std::env::var(STEPS_ENV)
        .ok()
        .map(|s| s.parse::<usize>().expect("steps"))
        .unwrap_or(DEFAULT_STEPS);
    let mut modes = WalkModes::from_env();
    modes.reads = ReadsMode::CompletedReads;
    modes.planar = false;
    modes.speed = None;
    let _cores = modes.cores.apply();
    let world = postretro_level_loader::load_prl(&path).expect("load PRL");
    let bake = bake_identity(&path, &world);
    let drain_budget = drain_budget_from_env(modes.reads).unwrap_or_else(|why| panic!("{why}"));
    println!(
        "PRL: {path}\nbake read: {bake}\ndrain budget: {}",
        match drain_budget {
            Some(budget) if budget == PINNED_DRAIN_BUDGET => "pinned".to_string(),
            Some(budget) => format!("{} us at {:?} ns", budget.budget_us, budget.unit_ns),
            None => "lifted".to_string(),
        }
    );
    let levers = super::levers::Levers {
        drain_budget,
        ..DEFAULT_LEVERS
    };
    let mut cut = 0;
    for kind in WalkKind::ALL {
        let walk = Walk::build(&world, kind, steps);
        let mut logs = Vec::new();
        for attempt in 1..=2 {
            let (report, _) = run(&world, &walk, levers, &modes, &bake, None);
            let counters = report
                .counters
                .as_ref()
                .expect("the run recorded its counters");
            // Its own late tally reads landed residency and equals the
            // controller's count.
            report.tallies.assert_sums(counters);
            println!(
                "{} run {attempt}: {} drains, {} pairs cut, {} band pairs cut",
                kind.label(),
                report.pool.drain_log.len(),
                report.pool.cut_pairs,
                report.pool.band_cuts
            );
            cut += report.pool.cut_pairs + report.pool.band_cuts;
            logs.push(report.pool.drain_log);
        }
        if let Some((drain, first, second)) = first_parting(&logs[0], &logs[1]) {
            panic!(
                "{}: the runs part at drain {drain}:\n  first  {first:?}\n  second {second:?}",
                kind.label()
            );
        }
    }
    if cut == 0 {
        println!("the clock cut nothing on this level: the runs repeat no cut");
    }
}
