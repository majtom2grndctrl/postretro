// Premise of faces per (side, pre-collapse pocket): every interior pocket of
// the uncollapsed occluder tier lies inside one runtime cell, so a face listed
// in one leaf of its pocket draws in the cell every leaf of that pocket joins.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 3)

use std::collections::{BTreeMap, BTreeSet};

use super::ShippedCells;
use super::test_fixtures::MapText;
use crate::fixture_pipeline::{GATE_FIXTURES, fixture_path};
use crate::map_format::MapFormat;
use crate::portals;

/// Pre-collapse pockets checked and the runtime cells they fell in.
struct PremiseCount {
    pockets: usize,
    cells: usize,
}

/// Every interior full-tree leaf's runtime cell equals its pre-collapse
/// pocket's: the pocket lies in one cell. Panics naming the leaf otherwise.
fn assert_pockets_inside_one_cell(name: &str, cells: &ShippedCells) -> PremiseCount {
    let tree = &cells.partition.result.tree;
    let exterior = &cells.full_exterior;
    let pre = portals::interior_pockets(tree, &cells.partition.tier, exterior);
    let leaf_cell = &cells.runtime.cells.leaf_cell;
    let mut cells_of_pocket: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for (leaf, entry) in tree.leaves.iter().enumerate() {
        if entry.is_solid || exterior.contains(&leaf) {
            continue;
        }
        cells_of_pocket
            .entry(pre.pocket_of(leaf))
            .or_default()
            .insert(leaf_cell[leaf]);
    }
    for (pocket, in_cells) in &cells_of_pocket {
        assert_eq!(
            in_cells.len(),
            1,
            "{name}: pre-collapse pocket {pocket} spans runtime cells {in_cells:?}"
        );
    }
    let distinct: BTreeSet<usize> = cells_of_pocket.values().flatten().copied().collect();
    PremiseCount {
        pockets: cells_of_pocket.len(),
        cells: distinct.len(),
    }
}

pub(super) fn shipped_cells_of_dev_map(name: &str) -> ShippedCells {
    let map_data = crate::parse::parse_map_file(&fixture_path(name), MapFormat::IdTech2)
        .unwrap_or_else(|error| panic!("parse {name}: {error:#}"));
    let pitch_m = crate::partition::resolve_cell_pitch(map_data.cell_grid_pitch_m)
        .unwrap_or_else(|error| panic!("pitch {name}: {error:#}"));
    ShippedCells::of_map(&map_data, pitch_m)
        .unwrap_or_else(|error| panic!("partition {name}: {error:#}"))
}

/// A hall split by a wall with doorways and parted by a block into two
/// pockets of one tier leaf (`pocket_tests`' lane), plus open floor whose
/// tier splits the collapse undoes.
pub(super) fn partition_fixture_set() -> Vec<(&'static str, MapText)> {
    let mut lane = MapText::new();
    lane.hall([960.0, 512.0, 192.0])
        .solid([0.0, 256.0, 0.0], [80.0, 272.0, 192.0])
        .solid([144.0, 256.0, 0.0], [816.0, 272.0, 192.0])
        .solid([880.0, 256.0, 0.0], [960.0, 272.0, 192.0])
        .solid([330.0, 272.0, 0.0], [630.0, 512.0, 192.0])
        .light([480.0, 128.0, 160.0], 800.0);
    let mut open = MapText::new();
    open.hall([2048.0, 1024.0, 256.0])
        .solid([512.0, 448.0, 0.0], [544.0, 576.0, 64.0])
        .solid([1500.0, 300.0, 0.0], [1532.0, 700.0, 256.0])
        .light([1024.0, 512.0, 200.0], 800.0);
    let mut leaky = MapText::new();
    leaky
        .solid([-16.0, -16.0, -16.0], [528.0, 528.0, 0.0])
        .solid([-16.0, -16.0, 0.0], [0.0, 528.0, 128.0])
        .solid([512.0, -16.0, 0.0], [528.0, 528.0, 128.0])
        .solid([0.0, -16.0, 0.0], [512.0, 0.0, 128.0])
        .solid([200.0, 200.0, 0.0], [300.0, 300.0, 64.0])
        .light([256.0, 128.0, 96.0], 400.0);
    vec![("lane", lane), ("open hall", open), ("leaky room", leaky)]
}

// The premise the face Decision rests on: the collapse only joins tier
// leaves, so a pocket of the uncollapsed tier never spans two runtime cells.
#[test]
fn every_pre_collapse_pocket_lies_inside_one_runtime_cell_on_gate_and_partition_fixtures() {
    for &name in GATE_FIXTURES {
        let count = assert_pockets_inside_one_cell(name, &shipped_cells_of_dev_map(name));
        assert!(count.pockets > 0, "{name}: has interior pockets");
    }
    for (name, map) in partition_fixture_set() {
        let cells =
            ShippedCells::of_map(&map.parse(), super::quake_pitch_m()).expect("fixture partitions");
        assert_pockets_inside_one_cell(name, &cells);
    }
}

/// Run with `-- --ignored --nocapture`.
#[test]
#[ignore = "partitions the measurement maps; run on demand"]
fn every_pre_collapse_pocket_lies_inside_one_runtime_cell_on_the_measurement_maps() {
    for name in [
        "e24-environment-test",
        "campaign-test",
        "stress-street",
        "stress-warren-crates",
        "occlusion-test",
    ] {
        let count = assert_pockets_inside_one_cell(name, &shipped_cells_of_dev_map(name));
        println!(
            "{name}: {} pre-collapse pockets in {} runtime cells",
            count.pockets, count.cells
        );
    }
}
