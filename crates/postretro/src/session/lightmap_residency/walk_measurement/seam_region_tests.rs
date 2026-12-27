//! Tests for the walk's stand-in seam region, and a survey of a level's candidate regions.
//! See: context/lib/testing_guide.md

use postretro_camera_route::{Walk, WalkKind, camera_graph};
use postretro_level_loader::load_prl;

use super::super::baked_set::cell_block_ranges;
use super::super::levers::DEFAULT_LEVERS;
use super::super::pool_mirror::pool_sizing;
use super::super::{DEFAULT_STEPS, LightmapLevelView, PRL_ENV};
use super::*;
use crate::lightmap_streaming::test_fixtures::{M, residency_set};

/// Regions the survey places, evenly over the camera cells, at each reach.
const SURVEY_PLACES_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_SURVEY_PLACES";
const SURVEY_REACHES_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_SURVEY_REACHES";

/// Six cells in a row, their doors 10 m apart, cell c's centre 5 m past door
/// c - 1.
fn corridor() -> CellGraph {
    let mut doors = vec![Vec::new(); 6];
    for door in 0..5u32 {
        doors[door as usize].push((door, door + 1));
        doors[door as usize + 1].push((door, door));
    }
    let at = |metres: i64| [metres * 1000, 0, 0];
    CellGraph {
        doors,
        centres: (0..5).map(|door| at(10 * door + 5)).collect(),
        hubs: (0..6).map(|cell| at(10 * cell)).collect(),
    }
}

#[test]
fn a_region_is_the_cells_whose_doors_lie_within_its_reach() {
    let graph = corridor();
    assert_eq!(graph.within(2, 0.0), [2]);
    assert_eq!(graph.within(2, 4.9), [2]);
    assert_eq!(graph.within(2, 5.0), [1, 2, 3], "each next door is 5 m off");
    assert_eq!(graph.within(2, 15.0), [0, 1, 2, 3, 4]);
    assert_eq!(graph.with_next_doors(&[1, 2, 3]), [0, 1, 2, 3, 4]);
    assert_eq!(graph.with_next_doors(&[0]), [0, 1]);
}

// The bound is the worst cell's, not the union's: each full-layer block takes
// a layer, and no cell sees more than its own set.
#[test]
fn a_window_takes_its_worst_cells_mandatory_layers() {
    let edge = LIGHTMAP_POOL_LAYER_EDGE;
    let demand = PoolDemand::lightmap_only(4, vec![(edge, edge); 6]);
    let cell_blocks = cell_block_ranges(0..6, 6);
    // Camera 0 sees one block at once; camera 1 three; camera 2 one within the
    // lead and one past it.
    let set = residency_set(
        6,
        &[
            (0, 0, 0),
            (1, 1, 0),
            (1, 2, 8),
            (1, 3, 16),
            (2, 4, 0),
            (2, 5, 24),
        ],
        32,
    );
    assert_eq!(DEFAULT_LEAD, 16 * M);
    let inputs = BoundInputs {
        residency_set: &set,
        cell_blocks: &cell_blocks,
        demand: &demand,
    };
    assert_eq!(inputs.bound(&[0, 2]).lightmap, 1);
    assert_eq!(inputs.bound(&[0, 1, 2]).lightmap, 3);

    let full = PerPool {
        lightmap: 9,
        mask: 0,
    };
    let sized = window_layers(inputs.bound(&[0, 1, 2]), full, false);
    assert_eq!(sized.lightmap, 4, "three layers and the 5/4 margin");
    assert_eq!(sized.mask, 0, "a level with no mask pool shrinks none");
    let bare = window_layers(inputs.bound(&[0, 1, 2]), full, true);
    assert_eq!((bare.lightmap, bare.mask), (3, 0));
    let small = window_layers(inputs.bound(&[0]), full, false);
    assert_eq!(small.lightmap, 2, "band pairs keep a layer to land in");
    assert_eq!(
        window_layers(PerPool::both(8), full, false).lightmap,
        9,
        "never past the level's own pool"
    );
}

fn numbers(env: &str, or: &str) -> Vec<f32> {
    std::env::var(env)
        .unwrap_or_else(|_| or.to_string())
        .split(',')
        .map(|value| value.trim().parse().expect(env))
        .collect()
}

/// Candidate regions over a level: each one's window size and how often each
/// walk enters it, to choose a walk's `POSTRETRO_LIGHTMAP_WALK_REGION` by. It
/// also checks that the whole map's bound, taken this way, is id 58's.
#[test]
#[ignore = "survey helper; set POSTRETRO_LIGHTMAP_WALK_PRL"]
fn lightmap_walk_regions_from_prl() {
    let path = std::env::var(PRL_ENV).unwrap_or_else(|_| panic!("{PRL_ENV} must name a PRL"));
    let places = numbers(SURVEY_PLACES_ENV, "24")[0] as usize;
    let reaches = numbers(SURVEY_REACHES_ENV, "16,24,32");
    let world = load_prl(&path).expect("load PRL");
    let view = LightmapLevelView::of(&world).expect("the PRL streams its lightmap");
    let index = view.manifest.lightmap_index();
    let demand = PoolDemand::of_indices(index, view.manifest.shadowmask_index());
    let cell_blocks = cell_block_ranges(
        index.records.iter().map(|record| record.cell_id),
        world.cells.len(),
    );
    let inputs = BoundInputs {
        residency_set: view.residency_set,
        cell_blocks: &cell_blocks,
        demand: &demand,
    };
    let (camera_cells, _) = camera_graph(&world);
    let sizing = pool_sizing(&world, DEFAULT_LEVERS.pool_layers);
    let all_resident = demand
        .all_resident(LIGHTMAP_POOL_LAYER_EDGE)
        .expect("fits a layer");
    let layer_bytes = postretro_level_format::lightmap_pool::pool_layer_bytes(&index.header)
        .expect("a streamed level's formats");
    let full = demand
        .first_generation(sizing.bound, LIGHTMAP_POOL_LAYER_EDGE, layer_bytes)
        .expect("fits a layer");
    println!(
        "{} camera cells; id 58 {:?}, all-resident {all_resident:?}, first generation {full:?}",
        camera_cells.len(),
        sizing.bound,
    );
    assert_eq!(inputs.bound(&camera_cells), sizing.bound);

    let graph = CellGraph::of(&world);
    let walks = WalkKind::ALL.map(|kind| Walk::build(&world, kind, DEFAULT_STEPS));
    for place in 0..places {
        let cell = camera_cells[(2 * place + 1) * camera_cells.len() / (2 * places)];
        for &metres in &reaches {
            let place = WalkRegion {
                cell,
                metres,
                at_bound: false,
            };
            let region = SeamRegion::of(&graph, &inputs, place, full);
            let crossings = walks.each_ref().map(|walk| {
                let inside: Vec<bool> = walk.cells.iter().map(|&c| region.holds(c)).collect();
                let entries = inside.windows(2).filter(|pair| !pair[0] && pair[1]).count();
                let frames: u32 = walk
                    .dwell
                    .iter()
                    .zip(&inside)
                    .filter(|&(_, &inside)| inside)
                    .map(|(&frames, _)| frames)
                    .sum();
                (entries, frames)
            });
            println!(
                "region {cell}:{metres} cells {} window {} bound {}/{} size {}/{} (entries, frames) {crossings:?}",
                region.cells.len(),
                region.window_cells,
                region.bound.lightmap,
                region.bound.mask,
                region.layers.lightmap,
                region.layers.mask,
            );
        }
    }
}
