// The residency dry run plans every drain lifted, and repeats (AC 22, P37): no time budget, no cut, and two runs of one walk place the same pairs in every drain.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds) · context/lib/testing_guide.md

use postretro_render_cpu::lightmap_pool::PerPool;

use super::band_pool_sim::{BandPolicy, BandSimInputs, simulate_band_observed};
use super::cell_blocks::CellBlocks;
use super::dry_run_test_fixtures::{bc6h_formats, chart, input};

/// What one drain placed, cut and band cut, and whether it ran lifted.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Drain {
    placed: Vec<u32>,
    cut: Vec<u32>,
    band_cut: Vec<u32>,
    budgeted: bool,
    lifted: bool,
}

/// Eight cells of one block each, a third of a layer apiece, both planes:
/// a two-layer lightmap pool holds six, so the walk frees blocks as it goes.
fn blocks() -> CellBlocks {
    let cells: Vec<u32> = (0..8).collect();
    let charts = cells
        .iter()
        .map(|&cell| chart(cell, 0, 0, 0, 2048, 680))
        .collect();
    CellBlocks::new(&input(
        bc6h_formats(2048, 1, true),
        &cells,
        charts,
        Vec::new(),
    ))
}

/// The dry run's band walk over eight camera cells, each wanting itself and
/// its next two and banding the two past those, there and back: every
/// drain's placements.
fn walk(policy: BandPolicy) -> Vec<Drain> {
    let blocks = blocks();
    let mandatory: Vec<Vec<u32>> = (0..8u32)
        .map(|cell| (cell..(cell + 3).min(8)).collect())
        .collect();
    let band: Vec<Vec<u32>> = (0..8u32)
        .map(|cell| ((cell + 3).min(8)..(cell + 5).min(8)).collect())
        .collect();
    let inputs = BandSimInputs {
        blocks: &blocks,
        mandatory: &mandatory,
        band: &band,
    };
    let path: Vec<u32> = (0..8).chain((0..8).rev()).chain(0..8).collect();
    let mut drains = Vec::new();
    let layers = PerPool {
        lightmap: 2,
        mask: 3,
    };
    simulate_band_observed(&inputs, &path, Some(layers), policy, &mut |model| {
        let plan = model.plan();
        drains.push(Drain {
            placed: plan.installed.clone(),
            cut: plan.cut.clone(),
            band_cut: plan.band_cut.clone(),
            budgeted: model.budgets_drains(),
            lifted: model.drain_steps().lifted,
        });
    });
    drains
}

// P37 (AC 22): the dry run never asks for a time budget: every drain runs
// lifted and cuts nothing, whatever the pools press on.
#[test]
fn the_dry_run_plans_every_drain_lifted_and_cuts_nothing() {
    for policy in [BandPolicy::BandRetain, BandPolicy::ImmediateFree] {
        let drains = walk(policy);
        assert_eq!(drains.len(), 24, "{policy:?}: a drain a step");
        assert!(
            drains.iter().any(|drain| !drain.placed.is_empty()),
            "{policy:?}: the walk places pairs"
        );
        for (at, drain) in drains.iter().enumerate() {
            assert!(!drain.budgeted, "{policy:?} drain {at}: no budget asked");
            assert!(drain.lifted, "{policy:?} drain {at}: lifted");
            assert!(
                drain.cut.is_empty() && drain.band_cut.is_empty(),
                "{policy:?} drain {at}: {drain:?}"
            );
        }
    }
}

// P37 (AC 22): run twice, the dry run places the same pairs, in the same
// order, in every drain.
#[test]
fn the_dry_run_places_the_same_pairs_in_every_drain_twice() {
    for policy in [BandPolicy::BandRetain, BandPolicy::ImmediateFree] {
        let first = walk(policy);
        let second = walk(policy);
        for (at, (a, b)) in first.iter().zip(&second).enumerate() {
            assert_eq!(a, b, "{policy:?}: the runs part at drain {at}");
        }
        assert_eq!(first.len(), second.len());
    }
}
