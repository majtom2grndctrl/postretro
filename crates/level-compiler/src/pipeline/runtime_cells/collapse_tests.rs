// Collapse rows: after the exterior flood, a tier split between two whole
// tier leaves whose open spaces see each other is undone, never a door plane
// or a split a hint crosses, and never into a cell wider than the pitch that
// was not already one; a split with the same sides gets the same verdict and
// samples as the world grows, and the cells are the same under any brush or
// side order.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::{BTreeSet, HashMap};

use glam::DVec3;

use super::collapse::{
    COLLAPSE_MERGED_SAMPLES, COLLAPSE_MIN_SEEN_SHARE, COLLAPSE_PAIRS, CollapseRecord, Sample,
    Verdict, collapse_recorded, merged_samples, sees_enough, tier_leaf_samples,
};
use super::grid_first_tests::{hall_fixture, within_the_cap};
use super::test_fixtures::{Cells, MapText, P, engine, key, try_compile, walk_blocked};
use super::{RuntimeCells, doors, quake_pitch_m};
use crate::partition::brush_bsp::planes_equivalent;
use crate::partition::{
    Aabb, BspChild, BspTree, CellTree, OccluderTier, RegionKey, find_leaf_for_point,
};
use crate::portals;
use crate::streaming_hints::CheckedSplitRegion;

const EAST: [f64; 3] = [1.0, 0.0, 0.0];

// ---- harness ----

/// The runtime cells of the tier as the build left it, before the pass: the
/// pre-change build these rows compare against.
fn before_pass(cells: &Cells) -> RuntimeCells {
    RuntimeCells::build(
        cells.full_tree(),
        &cells.partition.tier,
        &cells.full_exterior,
        0,
        cells.partition.pitch_m,
    )
}

/// Cell of a Quake-unit point in `runtime`.
fn cell_in(runtime: &RuntimeCells, q: [f64; 3]) -> usize {
    find_leaf_for_point(&runtime.cells.tree, engine(q))
}

/// The pass's verdicts on the fixture's tier, as `of_partition` ran it.
fn record_of(cells: &Cells) -> CollapseRecord {
    collapse_recorded(
        cells.full_tree(),
        cells.partition.tier.clone(),
        &cells.full_exterior,
        &cells.partition.doors,
        &cells.partition.seams,
        &cells.partition.split_hints,
        cells.partition.pitch_m,
    )
    .1
}

fn round(v: DVec3) -> String {
    format!("{:.6} {:.6} {:.6}", v.x, v.y, v.z)
}

/// Every interior cell's bounds and every portal's vertex set, as geometry,
/// so two builds compare whatever ids their cells and portals take.
fn shape(cells: &Cells) -> (BTreeSet<String>, BTreeSet<String>) {
    let bounds = (0..cells.cell_tree().leaves.len())
        .filter(|&cell| cells.is_interior_cell(cell))
        .map(|cell| {
            let b = &cells.cell_tree().leaves[cell].bounds;
            format!("{} / {}", round(b.min), round(b.max))
        })
        .collect();
    (bounds, portal_shapes(&cells.runtime, |_| true))
}

/// The vertex sets of the runtime portals touching a cell `touches` takes.
fn portal_shapes(runtime: &RuntimeCells, touches: impl Fn(usize) -> bool) -> BTreeSet<String> {
    runtime
        .portals
        .iter()
        .filter(|portal| touches(portal.front_leaf) || touches(portal.back_leaf))
        .map(|portal| {
            let mut vertices: Vec<String> = portal.polygon.iter().map(|&v| round(v)).collect();
            vertices.sort();
            vertices.join(", ")
        })
        .collect()
}

/// The interior cells holding points of a grid over the Quake-unit box
/// `min`..`max`, as bounds, and the portals touching them, as vertex sets:
/// geometry only, since ids renumber when a brush elsewhere adds cells.
fn cells_in_box(
    runtime: &RuntimeCells,
    min: [f64; 3],
    max: [f64; 3],
) -> (BTreeSet<String>, BTreeSet<String>) {
    let interior = |cell: usize| {
        !runtime.cells.tree.leaves[cell].is_solid && !runtime.cells.exterior_cells.contains(&cell)
    };
    let steps =
        |a: f64, b: f64, n: u32| (0..n).map(move |i| a + (b - a) * f64::from(i) / f64::from(n - 1));
    let mut found = BTreeSet::new();
    for x in steps(min[0], max[0], 12) {
        for y in steps(min[1], max[1], 12) {
            for z in steps(min[2], max[2], 4) {
                let cell = cell_in(runtime, [x, y, z]);
                if interior(cell) {
                    found.insert(cell);
                }
            }
        }
    }
    let bounds = found
        .iter()
        .map(|&cell| {
            let b = &runtime.cells.tree.leaves[cell].bounds;
            format!("{} / {}", round(b.min), round(b.max))
        })
        .collect();
    (bounds, portal_shapes(runtime, |cell| found.contains(&cell)))
}

/// The node where two Quake-unit points first descend to different sides.
fn parting_node(tree: &BspTree, a: [f64; 3], b: [f64; 3]) -> usize {
    let (a, b) = (engine(a), engine(b));
    let mut node = 0;
    loop {
        let entry = &tree.nodes[node];
        let front = |p: DVec3| p.dot(entry.plane_normal) >= entry.plane_distance;
        if front(a) != front(b) {
            return node;
        }
        match if front(a) { &entry.front } else { &entry.back } {
            BspChild::Node(next) => node = *next,
            BspChild::Leaf(_) => panic!("the points share a leaf"),
        }
    }
}

/// The bounds of every full-tree leaf under `child`.
fn region_bounds(tree: &BspTree, child: &BspChild) -> Aabb {
    match child {
        BspChild::Leaf(leaf) => tree.leaves[*leaf].bounds.clone(),
        BspChild::Node(node) => {
            let entry = &tree.nodes[*node];
            let mut bounds = region_bounds(tree, &entry.front);
            bounds.expand_aabb(&region_bounds(tree, &entry.back));
            bounds
        }
    }
}

/// The full-tree leaves of each interior cell of `runtime`.
fn interior_members(runtime: &RuntimeCells, tree: &BspTree) -> HashMap<usize, Vec<usize>> {
    let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
    for leaf in 0..tree.leaves.len() {
        let cell = runtime.cells.leaf_cell[leaf];
        let entry = &runtime.cells.tree.leaves[cell];
        if !entry.is_solid && !runtime.cells.exterior_cells.contains(&cell) {
            members.entry(cell).or_default().push(leaf);
        }
    }
    members
}

/// Interior cells, and solid cells, of `runtime`.
fn interior_and_solid(runtime: &RuntimeCells) -> (usize, usize) {
    let solid = runtime
        .cells
        .tree
        .leaves
        .iter()
        .filter(|cell| cell.is_solid)
        .count();
    (runtime.cells.interior_cell_count(), solid)
}

/// C4 on one fixture: every interior cell after the pass whose open space is
/// wider than the pitch on a horizontal axis was a cell, with the same
/// members, before it.
fn assert_no_cell_wider_than_the_pitch_unless_it_was(cells: &Cells) {
    let pitch = cells.partition.pitch_m;
    let before: BTreeSet<Vec<usize>> = interior_members(&before_pass(cells), cells.full_tree())
        .into_values()
        .collect();
    for (cell, members) in interior_members(&cells.runtime, cells.full_tree()) {
        let bounds = &cells.cell_tree().leaves[cell].bounds;
        let wide = [0, 2]
            .into_iter()
            .any(|axis| bounds.max[axis] - bounds.min[axis] > pitch + 1e-3);
        if wide {
            assert!(
                before.contains(&members),
                "interior cell {cell} is wider than the pitch and was not before the pass: \
                 {bounds:?}"
            );
        }
    }
}

/// The pass undid at least one split in the fixture, so the row reads its
/// effect rather than an untouched tier.
fn assert_the_pass_acted(cells: &Cells) {
    assert!(
        cells.tier.leaves.len() < cells.partition.tier.leaves.len(),
        "precondition: the pass merges tier leaves ({} before)",
        cells.partition.tier.leaves.len()
    );
}

// ---- fixtures ----

/// A sealed hall `width_q` × one pitch × 512 u, holding an occluding wall
/// 600 u (15.2 m) long and 256 u (6.5 m) tall that stands out from the west
/// wall at mid-depth. The wall's free end carries a shadow-prism plane
/// across the open floor behind it on each side.
fn attached_wall(width_q: f64) -> MapText {
    let mut map = MapText::new();
    map.hall([width_q, P, 512.0])
        .solid([0.0, 496.0, 0.0], [600.0, 528.0, 256.0]);
    map
}

/// Either side of the attached wall's prism plane behind it, on open floor.
const BEHIND_WEST: [f64; 3] = [300.0, 800.0, 100.0];
const BEHIND_EAST: [f64; 3] = [900.0, 800.0, 100.0];

/// A sealed hall one pitch square and 512 u tall holding a free-standing
/// occluding wall 600 u long and 256 u tall at mid-depth, clear of the side
/// walls: its two free ends each carry a prism plane across the floor
/// behind each face.
fn free_wall() -> MapText {
    let mut map = MapText::new();
    map.hall([P, P, 512.0])
        .solid([200.0, 496.0, 0.0], [800.0, 528.0, 256.0]);
    map
}

/// North of the free wall: west of its west end, between its ends, and east
/// of its east end, at eye height; between its ends, above its top; and
/// south of it, between its ends.
const NORTH_WEST: [f64; 3] = [100.0, 800.0, 60.0];
const NORTH_MIDDLE: [f64; 3] = [500.0, 800.0, 60.0];
const NORTH_EAST: [f64; 3] = [900.0, 800.0, 60.0];
const NORTH_ABOVE_TOP: [f64; 3] = [500.0, 800.0, 400.0];
const SOUTH_MIDDLE: [f64; 3] = [500.0, 300.0, 60.0];

/// A sealed hall one pitch square and 256 u tall, split across by a
/// full-height wall with one doorway 60 u wide and 100 u tall.
fn doorway_wall() -> MapText {
    let mut map = MapText::new();
    map.hall([P, P, 256.0])
        .solid([0.0, 496.0, 0.0], [482.0, 528.0, 256.0])
        .solid([542.0, 496.0, 0.0], [P, 528.0, 256.0])
        .solid([482.0, 496.0, 100.0], [542.0, 528.0, 256.0]);
    map
}

/// Rooms A, B and C in a row across a hall 640 × 960 × 160 u, inside one
/// pitch, split by walls with a doorway 60 u wide and 100 u tall at each
/// wall's north end; with `door`, a door flush with the A–B wall closes its
/// doorway. Each wall's jamb, 900 u, is over half the hall's depth, so it
/// occludes, and its faces' slices through the hall outsize its end's, so
/// the walls split first and each doorway is its own tier region.
fn three_rooms(door: bool) -> MapText {
    let mut map = MapText::new();
    map.hall([640.0, 960.0, 160.0]);
    for x in [208.0, 416.0] {
        map.solid([x, 0.0, 0.0], [x + 16.0, 900.0, 160.0])
            .solid([x, 900.0, 100.0], [x + 16.0, 960.0, 160.0]);
    }
    if door {
        map.mover("door_ab", &[AB_DOOR], 96.0);
    }
    map
}

const AB_DOOR: ([f64; 3], [f64; 3]) = ([208.0, 900.0, 0.0], [224.0, 960.0, 100.0]);
/// Room C, the third room, as a Quake-unit box just inside its walls.
const ROOM_C: ([f64; 3], [f64; 3]) = ([442.0, 10.0, 10.0], [630.0, 950.0, 150.0]);

/// Room A, sealed by a full-height wall from open room B, filled by an
/// exempt mass that leaves open only a 2 u sliver along its floor and one
/// along its ceiling: the open space of A's tier leaf lies wholly in the
/// sampler's inset.
fn sliver_room() -> MapText {
    let mut map = MapText::new();
    map.hall([960.0, 256.0, 256.0])
        .solid([400.0, 0.0, 0.0], [432.0, 256.0, 256.0])
        .solid([0.0, 0.0, 2.0], [400.0, 256.0, 254.0]);
    map
}

const SLIVER_LOW: [f64; 3] = [200.0, 128.0, 1.0];
const SLIVER_HIGH: [f64; 3] = [200.0, 128.0, 255.0];
const ROOM_B: [f64; 3] = [700.0, 128.0, 100.0];

/// Room 2, a sealed hall one pitch square at the origin with an occluding
/// wall 650 u long and 400 u tall out from its west wall; and room 1, a
/// sealed room 512 u square west of it, holding, with `pillar`, an exempt
/// pillar.
fn two_rooms(pillar: bool) -> MapText {
    let mut map = MapText::new();
    map.hall([P, P, 512.0])
        .solid([0.0, 496.0, 0.0], [650.0, 528.0, 400.0]);
    hall_between(&mut map, [-700.0, 200.0, 0.0], [-188.0, 712.0, 256.0]);
    if pillar {
        map.solid([-464.0, 436.0, 0.0], [-424.0, 476.0, 144.0]);
    }
    map
}

/// A sealed hall of 16-unit slabs, interior `min`..`max`.
fn hall_between(map: &mut MapText, min: [f64; 3], max: [f64; 3]) {
    let t = 16.0;
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    map.solid([x0 - t, y0 - t, z0 - t], [x1 + t, y1 + t, z0])
        .solid([x0 - t, y0 - t, z1], [x1 + t, y1 + t, z1 + t])
        .solid([x0 - t, y0 - t, z0], [x0, y1 + t, z1])
        .solid([x1, y0 - t, z0], [x1 + t, y1 + t, z1])
        .solid([x0, y0 - t, z0], [x1, y0, z1])
        .solid([x0, y1, z0], [x1, y1 + t, z1]);
}

// ---- rows ----

#[test]
fn collapse_joins_points_either_side_of_a_split_through_open_floor() {
    // C1: the wall's prism plane runs across the open floor behind it.
    let cells = Cells::of(&attached_wall(P));
    let before = before_pass(&cells);
    println!(
        "C1 attached wall: before the pass {:?} interior / solid cells, {} portals; after \
         {:?}, {} portals",
        interior_and_solid(&before),
        before.portals.len(),
        interior_and_solid(&cells.runtime),
        cells.runtime.portals.len()
    );
    assert_ne!(
        cell_in(&before, BEHIND_WEST),
        cell_in(&before, BEHIND_EAST),
        "precondition: the split parts them before the pass"
    );
    assert_eq!(
        cells.cell_at(BEHIND_WEST),
        cells.cell_at(BEHIND_EAST),
        "nothing lies between them, so they share a cell"
    );
    assert_no_cell_wider_than_the_pitch_unless_it_was(&cells);
}

#[test]
fn collapse_keeps_walls_a_doorway_wall_and_a_wall_top_apart() {
    // C2.
    let free = Cells::of(&free_wall());
    assert_the_pass_acted(&free);
    assert_ne!(
        free.cell_at(SOUTH_MIDDLE),
        free.cell_at(NORTH_MIDDLE),
        "points on opposite sides of an occluding wall"
    );
    assert_ne!(
        free.cell_at(NORTH_MIDDLE),
        free.cell_at(NORTH_ABOVE_TOP),
        "points below and above the top of a wall too tall to see over"
    );
    assert_no_cell_wider_than_the_pitch_unless_it_was(&free);

    let doorway = Cells::of(&doorway_wall());
    assert_the_pass_acted(&doorway);
    assert_ne!(
        doorway.cell_at([500.0, 300.0, 60.0]),
        doorway.cell_at([500.0, 700.0, 60.0]),
        "points on opposite sides of a wall with a doorway"
    );
    assert_no_cell_wider_than_the_pitch_unless_it_was(&doorway);
}

#[test]
fn collapse_keeps_a_closed_door_sealing_and_a_third_room_independent_of_the_door() {
    // C3.
    let without = Cells::of(&three_rooms(false));
    let with = Cells::of(&three_rooms(true));
    assert_the_pass_acted(&with);
    assert_eq!(
        doors(
            &with.map_data.brush_volumes,
            &with.map_data.kinematic_movers
        )
        .expect("doors")
        .len(),
        1,
        "precondition: the mover is recognised as a door"
    );
    let sealed = &with.sealed_portals()[0];
    let (a, b) = (engine(AB_DOOR.0), engine(AB_DOOR.1));
    let pad = DVec3::splat(1e-3);
    let (lo, hi) = (a.min(b) - pad, a.max(b) + pad);
    let crossing: Vec<u32> = with
        .runtime
        .portals
        .iter()
        .enumerate()
        .filter(|(_, portal)| {
            let centroid =
                portal.polygon.iter().copied().sum::<DVec3>() / portal.polygon.len() as f64;
            centroid.cmpge(lo).all() && centroid.cmple(hi).all()
        })
        .map(|(index, _)| index as u32)
        .collect();
    assert!(!crossing.is_empty(), "runtime portals cross the door");
    assert!(
        crossing.iter().all(|portal| sealed.contains(portal)),
        "the closed door seals every portal across it"
    );
    let world = with.visibility_world();
    let eye = [100.0, 930.0, 60.0];
    let c_cell = with.cell_at([550.0, 930.0, 60.0]) as u32;
    let (open, _) = walk_blocked(&world, eye, EAST, &[]);
    assert!(open.contains(&c_cell), "C is visible from A, the door open");
    let (closed, _) = walk_blocked(&world, eye, EAST, sealed);
    assert!(
        !closed.contains(&c_cell),
        "C is hidden from A, the door closed"
    );

    let (min, max) = ROOM_C;
    assert_eq!(
        cells_in_box(&before_pass(&with), min, max),
        cells_in_box(&before_pass(&without), min, max),
        "precondition: before the pass, room C is the same with the door and without"
    );
    let c_without = cells_in_box(&without.runtime, min, max);
    assert!(!c_without.0.is_empty() && !c_without.1.is_empty());
    assert_ne!(
        c_without,
        cells_in_box(&before_pass(&without), min, max),
        "precondition: the pass acts in room C"
    );
    assert_eq!(
        cells_in_box(&with.runtime, min, max),
        c_without,
        "removing the door leaves room C's cells and portals unchanged"
    );
}

#[test]
fn collapse_leaves_no_cell_wider_than_the_pitch_unless_it_was() {
    // C4, over every collapse fixture and the grid-first hall, whose sliver
    // guard leaves cells over a pitch wide before the pass.
    for (name, map) in [
        ("attached wall", attached_wall(P)),
        ("attached wall, a hair wider", attached_wall(P + 0.1)),
        ("free wall", free_wall()),
        ("doorway wall", doorway_wall()),
        ("three rooms", three_rooms(true)),
        ("sliver room", sliver_room()),
        ("two rooms", two_rooms(true)),
        ("grid-first hall", hall_fixture()),
    ] {
        let cells = Cells::of(&map);
        println!(
            "C4 {name}: tier leaves {} -> {}",
            cells.partition.tier.leaves.len(),
            cells.tier.leaves.len()
        );
        assert_no_cell_wider_than_the_pitch_unless_it_was(&cells);
    }
}

#[test]
fn collapse_undoes_a_split_inside_one_grid_square_and_keeps_one_spanning_just_over_a_pitch() {
    // C5, P3: the prism split's two sides' open space together runs from
    // the hall's west face to its east face. At exactly one pitch, grid line
    // to grid line, it is undone; 0.04 u (1.016 mm) wider, just past the
    // bound's millimetre (0.03937 u), it is kept.
    let square = Cells::of(&attached_wall(P));
    assert_eq!(square.cell_at(BEHIND_WEST), square.cell_at(BEHIND_EAST));

    let wider = Cells::of(&attached_wall(P + 0.04));
    let before = before_pass(&wider);
    assert_ne!(
        cell_in(&before, BEHIND_WEST),
        cell_in(&before, BEHIND_EAST),
        "precondition: parted before the pass"
    );
    assert!(
        record_of(&wider)
            .verdicts
            .iter()
            .any(|&(_, verdict)| verdict == Verdict::Wide),
        "the bound refuses a merge"
    );
    assert_ne!(
        wider.cell_at(BEHIND_WEST),
        wider.cell_at(BEHIND_EAST),
        "a split whose sides span just over a pitch is kept"
    );
}

#[test]
fn collapse_never_undoes_a_door_plane_even_with_a_solid_jamb_on_one_side() {
    // C6, P4: the door guard reads before the fold rule, so a door edge
    // plane whose one side is all jamb stays a tier split.
    let cells = Cells::of(&three_rooms(true));
    let tree = cells.full_tree();
    let tier = &cells.partition.tier;
    let door = doors(
        &cells.map_data.brush_volumes,
        &cells.map_data.kinematic_movers,
    )
    .expect("doors")
    .remove(0);
    let on = |planes: &[(DVec3, f64)], node: usize| {
        let entry = &tree.nodes[node];
        let plane = (entry.plane_normal, entry.plane_distance);
        planes
            .iter()
            .any(|&(n, d)| planes_equivalent((n, d), plane) || planes_equivalent((-n, -d), plane))
    };
    // A tier split the door made: on a door plane, in a region holding it.
    let door_nodes: Vec<usize> = (0..tree.nodes.len())
        .filter(|&node| {
            let entry = &tree.nodes[node];
            let plane = (entry.plane_normal, entry.plane_distance);
            let bounds = region_bounds(tree, &BspChild::Node(node));
            tier.node_is_tier[node]
                && cells
                    .partition
                    .doors
                    .iter()
                    .any(|door| door.splits(plane, &bounds))
        })
        .collect();
    assert!(
        !door_nodes.is_empty(),
        "precondition: door planes split the tier"
    );

    // A whole tier leaf with no open space: all jamb.
    let all_solid = |child: &BspChild| {
        tier.leaves
            .iter()
            .find(|leaf| match (&leaf.subtree, child) {
                (BspChild::Node(a), BspChild::Node(b)) | (BspChild::Leaf(a), BspChild::Leaf(b)) => {
                    a == b
                }
                _ => false,
            })
            .is_some_and(|leaf| {
                leaf.leaf_range
                    .clone()
                    .all(|full| tree.leaves[full].is_solid || cells.full_exterior.contains(&full))
            })
    };
    let jamb_edge = door_nodes.iter().copied().find(|&node| {
        let entry = &tree.nodes[node];
        on(&door.edge_planes, node) && (all_solid(&entry.front) || all_solid(&entry.back))
    });
    assert!(
        jamb_edge.is_some(),
        "precondition: a door edge plane has a solid jamb as a whole tier leaf on one side"
    );
    for node in door_nodes {
        assert!(
            cells.tier.node_is_tier[node],
            "door plane at node {node} is still a tier split after the pass"
        );
    }
}

#[test]
fn collapse_undoes_stacked_splits_through_open_floor() {
    // C7, P5: behind the free wall, its two prism planes stack; once the
    // lower is undone its parent's sides are whole, and it is undone too.
    let cells = Cells::of(&free_wall());
    let before = before_pass(&cells);
    let parted: BTreeSet<usize> = [NORTH_WEST, NORTH_MIDDLE, NORTH_EAST]
        .into_iter()
        .map(|q| cell_in(&before, q))
        .collect();
    assert_eq!(parted.len(), 3, "precondition: three cells before the pass");
    assert_eq!(cells.cell_at(NORTH_WEST), cells.cell_at(NORTH_MIDDLE));
    assert_eq!(cells.cell_at(NORTH_MIDDLE), cells.cell_at(NORTH_EAST));

    let record = record_of(&cells);
    let seen: Vec<usize> = record
        .verdicts
        .iter()
        .filter(|(_, verdict)| matches!(verdict, Verdict::Seen(_)))
        .map(|&(node, _)| node)
        .collect();
    let tree = cells.full_tree();
    assert!(
        seen.iter().any(|&lower| {
            tree.nodes[lower]
                .parent
                .is_some_and(|parent| seen.contains(&parent))
        }),
        "a split undone by sight has its parent undone by sight too: {:?}",
        record.verdicts
    );
    assert_no_cell_wider_than_the_pitch_unless_it_was(&cells);
}

#[test]
fn collapse_undoes_a_split_seen_in_exactly_the_share_and_keeps_one_pair_fewer() {
    // C8, P6: at pair counts the share divides.
    let (share, of) = (COLLAPSE_MIN_SEEN_SHARE.seen, COLLAPSE_MIN_SEEN_SHARE.of);
    for pairs in [of, 6 * of] {
        let exactly = share * pairs / of;
        assert!(
            sees_enough(exactly, pairs),
            "{exactly} of {pairs} is undone"
        );
        assert!(
            !sees_enough(exactly - 1, pairs),
            "{} of {pairs} is kept",
            exactly - 1
        );
    }
    // The pass reads its pair tests through that seam.
    let record = record_of(&Cells::of(&two_rooms(false)));
    assert!(
        record
            .verdicts
            .iter()
            .any(|(_, v)| matches!(v, Verdict::Seen(_) | Verdict::Hidden(_)))
    );
    for &(_, verdict) in &record.verdicts {
        match verdict {
            Verdict::Seen(seen) => assert!(sees_enough(seen, COLLAPSE_PAIRS)),
            Verdict::Hidden(seen) => assert!(!sees_enough(seen, COLLAPSE_PAIRS)),
            _ => {}
        }
    }
}

#[test]
fn collapse_folds_a_side_with_no_open_space_and_judges_a_thin_open_sliver_by_sight() {
    // C9, P14. A wall standing out over open floor: the slab between its
    // faces splits at its free end into wall and gap, and the all-solid side
    // folds in, with no pair drawn.
    let cells = Cells::of(&attached_wall(P));
    let before = before_pass(&cells);
    println!(
        "C9 wall beside open floor: interior / solid cells before the pass {:?}, after {:?}",
        interior_and_solid(&before),
        interior_and_solid(&cells.runtime)
    );
    let (in_wall, in_gap) = ([300.0, 512.0, 100.0], [800.0, 512.0, 100.0]);
    assert!(cells.cell_tree().leaves[cells.cell_at(in_wall)].is_solid);
    assert!(cells.is_interior_cell(cells.cell_at(in_gap)));
    let (wall_leaf, gap_leaf) = (cells.leaf_at(in_wall), cells.leaf_at(in_gap));
    assert_ne!(
        cells.partition.tier.leaf_tier_leaf[wall_leaf],
        cells.partition.tier.leaf_tier_leaf[gap_leaf],
        "precondition: a tier split parts the wall from the gap beside it"
    );
    assert_eq!(
        cells.tier.leaf_tier_leaf[wall_leaf], cells.tier.leaf_tier_leaf[gap_leaf],
        "the pass undoes it"
    );
    let parting = parting_node(cells.full_tree(), in_wall, in_gap);
    let verdict = record_of(&cells)
        .verdicts
        .into_iter()
        .find(|&(node, _)| node == parting)
        .map(|(_, verdict)| verdict);
    assert_eq!(
        verdict,
        Some(Verdict::Fold),
        "the split parting them is folded, not judged on pairs"
    );
    assert_eq!(
        interior_and_solid(&before).1,
        interior_and_solid(&cells.runtime).1,
        "a fold changes no solid cell: each solid sub-leaf stays its own cell"
    );

    // A side whose only open space is two 2 u slivers: each sliver draws in
    // its own box, so the side's samples lie in the slivers, and it is
    // judged by sight against the room beyond its wall, which it cannot see.
    let cells = Cells::of(&sliver_room());
    let tier = &cells.partition.tier;
    let sliver_tier_leaf = tier.leaf_tier_leaf[cells.leaf_at(SLIVER_LOW)];
    assert_eq!(
        sliver_tier_leaf,
        tier.leaf_tier_leaf[cells.leaf_at(SLIVER_HIGH)],
        "precondition: both slivers lie in one tier leaf"
    );
    let samples = tier_leaf_samples(
        cells.full_tree(),
        tier,
        &cells.full_exterior,
        sliver_tier_leaf,
    );
    assert!(!samples.samples.is_empty(), "the sliver side has samples");
    for sample in &samples.samples {
        let at = find_leaf_for_point(cells.full_tree(), sample.point);
        assert!(
            tier.leaf_tier_leaf[at] == sliver_tier_leaf
                && !cells.full_tree().leaves[at].is_solid
                && !cells.full_exterior.contains(&at),
            "every sample lies in an open sub-leaf of the sliver side: {:?}",
            sample.point
        );
    }
    println!(
        "C9 slivers: {} samples, {} open leaves sampled at their centroids",
        samples.samples.len(),
        samples.at_centroids
    );
    let record = record_of(&cells);
    assert!(
        record
            .verdicts
            .iter()
            .any(|&(_, v)| v == Verdict::Hidden(0)),
        "the sliver side is judged by sight, not folded: {:?}",
        record.verdicts
    );
    let before = before_pass(&cells);
    for point in [SLIVER_LOW, SLIVER_HIGH] {
        assert_ne!(cell_in(&before, point), cell_in(&before, ROOM_B));
        assert_ne!(
            cells.cell_at(point),
            cells.cell_at(ROOM_B),
            "the sliver stays apart from room B"
        );
    }
}

#[test]
fn collapse_at_half_the_pitch_leaves_no_cell_wider_than_that_pitch() {
    // C10, P11: the bound reads the resolved pitch.
    let half = quake_pitch_m() / 2.0;
    let mut map_data = hall_fixture().parse();
    map_data.cell_grid_pitch_m = Some(half);
    let cells = Cells::of_map_data(map_data);
    assert_the_pass_acted(&cells);
    assert_no_cell_wider_than_the_pitch_unless_it_was(&cells);
    for cell in (0..cells.cell_tree().leaves.len()).filter(|&cell| cells.is_interior_cell(cell)) {
        let bounds = &cells.cell_tree().leaves[cell].bounds;
        assert!(
            within_the_cap(bounds, half),
            "no interior cell is wider than half the pitch unless the cap's guards refuse \
             every grid line through it: {bounds:?}"
        );
    }
}

#[test]
fn collapse_gives_the_same_cells_with_a_brush_added_elsewhere_reordered_or_compiled_twice() {
    // C11, P7, P15. Room 2's split nearest the share is decided on samples
    // seeded from its own open leaves, so a pillar in room 1, which sits
    // ahead of it in the tree, moves none of them.
    let at_share = COLLAPSE_PAIRS * COLLAPSE_MIN_SEEN_SHARE.seen / COLLAPSE_MIN_SEEN_SHARE.of;
    let near_share = |cells: &Cells| {
        let record = record_of(cells);
        let near = record
            .verdicts
            .iter()
            .copied()
            .filter_map(|(node, verdict)| match verdict {
                Verdict::Seen(seen) | Verdict::Hidden(seen) => {
                    Some((seen.abs_diff(at_share), node, verdict))
                }
                _ => None,
            })
            .min_by_key(|&(distance, node, _)| (distance, node))
            .map(|(_, node, verdict)| (node, verdict));
        let verdicts: Vec<Verdict> = record.verdicts.iter().map(|&(_, v)| v).collect();
        (near, verdicts)
    };
    let without = Cells::of(&two_rooms(false));
    let with = Cells::of(&two_rooms(true));
    let (near_without, verdicts_without) = near_share(&without);
    let (near_with, verdicts_with) = near_share(&with);
    let (Some((node_without, verdict)), Some((node_with, verdict_with))) =
        (near_without, near_with)
    else {
        panic!("precondition: room 2 holds a split judged on sampled pairs");
    };
    println!(
        "C11 split nearest the share ({at_share} of {COLLAPSE_PAIRS}): {verdict:?} at node \
         {node_without}, {node_with} with the pillar"
    );
    assert!(
        node_with > node_without,
        "precondition: the pillar's nodes come ahead of the split in the tree"
    );
    assert_eq!(verdict, verdict_with, "the split sees the same pairs");
    assert_eq!(
        verdicts_without, verdicts_with,
        "every split's verdict is unchanged"
    );
    let (min, max) = ([10.0, 10.0, 10.0], [P - 10.0, P - 10.0, 500.0]);
    assert_eq!(
        cells_in_box(&with.runtime, min, max),
        cells_in_box(&without.runtime, min, max),
        "room 2's cells and portals are unchanged by the pillar"
    );

    // Brushes reversed, and separately every brush's sides reversed, so a
    // dependence on either order shows on its own. Ids may renumber, so the
    // rows compare counts and geometry rather than digests.
    let counts = |cells: &Cells| {
        (
            cells.runtime.cells.interior_cell_count(),
            cells.runtime.portals.len(),
        )
    };
    let brushes_reversed = {
        let mut map_data = two_rooms(true).parse();
        map_data.brush_volumes.reverse();
        Cells::of_map_data(map_data)
    };
    let sides_reversed = {
        let mut map_data = two_rooms(true).parse();
        for brush in &mut map_data.brush_volumes {
            brush.planes.reverse();
            brush.sides.reverse();
        }
        Cells::of_map_data(map_data)
    };
    for (order, reordered) in [
        ("brushes reversed", &brushes_reversed),
        ("sides reversed", &sides_reversed),
    ] {
        assert_eq!(
            counts(reordered),
            counts(&with),
            "{order}: the same interior cell and portal counts"
        );
        assert_eq!(
            shape(reordered),
            shape(&with),
            "{order}: the same cells and portals"
        );
    }

    // Compiled twice.
    assert_eq!(key(&Cells::of(&two_rooms(true))), key(&with));
}

/// A room's interior as Quake-unit min and max corners.
type Interior = ([f64; 3], [f64; 3]);

/// Room 2 as `two_rooms` builds it, with room 1, interior `room1`, moved;
/// with `door`, room 1 is parted by a wall on room 2's wall planes, y 496
/// and 528, whose doorway a door closes.
fn room_two_beside(room1: Interior, door: bool) -> MapText {
    let mut map = MapText::new();
    map.hall([P, P, 512.0])
        .solid([0.0, 496.0, 0.0], [650.0, 528.0, 400.0]);
    let (min, max) = room1;
    hall_between(&mut map, min, max);
    if door {
        let (x0, x1) = (min[0], max[0]);
        let (gap0, gap1) = (x0 + 400.0, x0 + 460.0);
        map.solid([x0, 496.0, min[2]], [gap0, 528.0, max[2]])
            .solid([gap1, 496.0, min[2]], [x1, 528.0, max[2]])
            .solid([gap0, 496.0, min[2] + 100.0], [gap1, 528.0, max[2]]);
        map.mover(
            "door_room1",
            &[([gap0, 496.0, min[2]], [gap1, 528.0, min[2] + 100.0])],
            96.0,
        );
    }
    map
}

/// Room 1 as `two_rooms` places it, then moved so the world's bounds grow:
/// west 700 u, south (the move that flipped a room-2 verdict through the
/// world box before the region keys left it), taller, and with a lower
/// floor.
const ROOM_ONE: Interior = ([-700.0, 200.0, 0.0], [-188.0, 712.0, 256.0]);
const ROOM_ONE_GROWN: [(&str, Interior); 4] = [
    ("west", ([-1400.0, 200.0, 0.0], [-888.0, 712.0, 256.0])),
    ("south", ([-700.0, -400.0, 0.0], [-188.0, 112.0, 256.0])),
    ("taller", ([-700.0, 200.0, 0.0], [-188.0, 712.0, 900.0])),
    (
        "lower floor",
        ([-700.0, 200.0, -300.0], [-188.0, 712.0, 256.0]),
    ),
];

/// A judged split by what it judged: its plane and each side's open keys.
type SplitSides = ([u8; 32], Vec<RegionKey>, Vec<RegionKey>);

fn bits(points: &[DVec3]) -> Vec<[u64; 3]> {
    points
        .iter()
        .map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
        .collect()
}

fn box_bits(b: &Aabb) -> [u64; 6] {
    [b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z].map(f64::to_bits)
}

/// Each judged split by its sides, with its verdict, and when undone the
/// merged side's open bounds and samples, as bits.
type JudgedOutcome = (Verdict, Option<([u64; 6], Vec<[u64; 3]>)>);

/// Each judged split's outcome by its sides. Two splits in one build can
/// share sides, such as two with no open space on one plane; they must
/// share an outcome too, so a collision is asserted rather than dropped.
fn judged_by_sides(record: &CollapseRecord) -> HashMap<SplitSides, JudgedOutcome> {
    let mut judged: HashMap<SplitSides, JudgedOutcome> = HashMap::new();
    for split in &record.judged {
        let sides = (split.plane, split.front.clone(), split.back.clone());
        let outcome = (
            split.verdict,
            split
                .merged
                .as_ref()
                .map(|(open, samples)| (box_bits(open), bits(samples))),
        );
        if let Some(earlier) = judged.get(&sides) {
            assert_eq!(
                earlier, &outcome,
                "two splits in one build with the same sides get the same outcome"
            );
        } else {
            judged.insert(sides, outcome);
        }
    }
    judged
}

#[test]
fn collapse_gives_a_split_with_the_same_sides_the_same_verdict_and_samples_as_the_world_grows() {
    // C11 under world growth (Owner ruling, 2026-12-02): a split judged with
    // the same two sides, the same open sub-leaves, gets the same verdict,
    // and when undone the same merged open space and samples; every tier
    // leaf with the same open sub-leaves draws bit-equal samples. Whether
    // the partition gives room 2 the same splits as room 1 moves is the
    // partition's matter, recorded below, not asserted.
    let base = Cells::of(&room_two_beside(ROOM_ONE, false));
    let base_record = record_of(&base);
    let base_judged = judged_by_sides(&base_record);
    let base_samples: HashMap<Vec<RegionKey>, Vec<[u64; 3]>> = base_record
        .leaf_samples
        .iter()
        .filter(|(keys, _)| !keys.is_empty())
        .map(|(keys, samples)| (keys.clone(), bits(samples)))
        .collect();
    let room_two = ([10.0, 10.0, 10.0], [P - 10.0, P - 10.0, 500.0]);
    let base_room_two = cells_in_box(&base.runtime, room_two.0, room_two.1);
    for (name, room1) in ROOM_ONE_GROWN {
        let grown = Cells::of(&room_two_beside(room1, false));
        let record = record_of(&grown);
        let judged = judged_by_sides(&record);
        let shared: Vec<&SplitSides> = judged
            .keys()
            .filter(|sides| base_judged.contains_key(*sides))
            .collect();
        let sampled = shared
            .iter()
            .filter(|sides| {
                matches!(
                    base_judged[**sides].0,
                    Verdict::Seen(_) | Verdict::Hidden(_)
                )
            })
            .count();
        let mut shared_leaves = 0;
        for (keys, samples) in &record.leaf_samples {
            if let Some(base_bits) = base_samples.get(keys) {
                shared_leaves += 1;
                assert_eq!(
                    &bits(samples),
                    base_bits,
                    "{name}: a tier leaf with the same open sub-leaves draws the same samples"
                );
            }
        }
        println!(
            "C11 world growth, {name}: {} of {} judged splits keep their sides ({sampled} judged \
             on sampled pairs), {shared_leaves} tier leaves keep their open sub-leaves; room 2's \
             shipped cells equal: {}",
            shared.len(),
            base_judged.len(),
            cells_in_box(&grown.runtime, room_two.0, room_two.1) == base_room_two
        );
        // West and south are the owner's cases. Taller and lower floor cut
        // room 2's open sub-leaves before the pass, so few sides survive;
        // what does survive is still held to the same verdict.
        if matches!(name, "west" | "south") {
            assert!(
                sampled > 0,
                "precondition, {name}: a split judged on sampled pairs keeps its sides"
            );
            assert!(
                shared_leaves > 0,
                "precondition, {name}: a tier leaf keeps its open sub-leaves"
            );
        }
        for sides in shared {
            assert_eq!(
                judged[sides], base_judged[sides],
                "{name}: a split with the same sides gets the same verdict and merged side"
            );
        }
    }
}

#[test]
fn collapse_merges_three_sides_to_the_same_samples_in_either_order() {
    // C11, P7: a merged side's samples depend on which sides merged, not the
    // order the tree merged them in, whatever the draws' weights.
    let side = |offset: f64, n: usize, weight: f64| -> Vec<Sample> {
        (0..n)
            .map(|i| {
                let point = DVec3::new(
                    offset + i as f64 * 0.37,
                    (i * i) as f64 * 0.11,
                    offset * 0.5,
                );
                Sample::new(point, weight * (1.0 + (i % 3) as f64))
            })
            .collect()
    };
    let points = |samples: &[Sample]| samples.iter().map(|s| s.point).collect::<Vec<_>>();
    let (a, b, c) = (
        side(1.0, 30, 1.0),
        side(50.0, 30, 40.0),
        side(-20.0, 30, 0.0),
    );
    let left = merged_samples(merged_samples(a.clone(), b.clone()), c.clone());
    let right = merged_samples(a.clone(), merged_samples(b.clone(), c.clone()));
    let at_once = merged_samples(merged_samples(a, c), b);
    assert_eq!(left.len(), COLLAPSE_MERGED_SAMPLES);
    assert_eq!(
        bits(&points(&left)),
        bits(&points(&right)),
        "(A ∪ B) ∪ C keeps what A ∪ (B ∪ C) keeps"
    );
    assert_eq!(
        bits(&points(&left)),
        bits(&points(&at_once)),
        "(A ∪ C) ∪ B keeps the same"
    );
    // Weight leads the rank: B's draws, forty times A's weight, take most
    // of the kept set, and C's, weightless, take none while others remain.
    let from = |samples: &[Sample], offset: f64| {
        samples.iter().filter(|s| s.point.z == offset * 0.5).count()
    };
    assert!(
        from(&left, 50.0) > from(&left, 1.0),
        "the heavier side keeps more samples"
    );
    assert_eq!(from(&left, -20.0), 0, "a weightless side keeps none");
}

#[test]
fn collapse_reads_no_door_in_another_room_on_a_room_two_split_as_the_world_grows() {
    // C11, C3: a door in room 1 on room 2's wall planes is no door to room
    // 2's splits on those planes, before or after the world grows, and with
    // solid in the void between. The door guard reads each side's own open
    // leaves one at a time, never the void-spanning region that reaches the
    // door across the world, nor a box over the side's solid leaves.
    let in_room_two = |cells: &Cells, node: usize| {
        let tree = cells.full_tree();
        let (lo, hi) = (engine([0.0, 0.0, 0.0]), engine([P, P, 512.0]));
        let (lo, hi) = (
            lo.min(hi) - DVec3::splat(1e-3),
            lo.max(hi) + DVec3::splat(1e-3),
        );
        let mut leaves = Vec::new();
        collect_leaves(tree, &BspChild::Node(node), &mut leaves);
        let open: Vec<usize> = leaves
            .into_iter()
            .filter(|&l| !tree.leaves[l].is_solid && !cells.full_exterior.contains(&l))
            .collect();
        !open.is_empty()
            && open.iter().all(|&l| {
                let b = &tree.leaves[l].bounds;
                b.min.cmpge(lo).all() && b.max.cmple(hi).all()
            })
    };
    // Room 1 must span y 496–528 to hold the door, so it grows west and
    // taller, never south. The last variant adds a solid brush in the void
    // below room 1, across the door's planes: a box over a side's solid
    // leaves as well as its open ones would run from room 2 over the door.
    for (name, room1, void_brush) in [
        ("as placed", ROOM_ONE, false),
        (ROOM_ONE_GROWN[0].0, ROOM_ONE_GROWN[0].1, false),
        (ROOM_ONE_GROWN[2].0, ROOM_ONE_GROWN[2].1, false),
        ("solid in the void", ROOM_ONE, true),
    ] {
        let mut map = room_two_beside(room1, true);
        if void_brush {
            map.solid([-400.0, 400.0, -200.0], [-40.0, 620.0, -100.0]);
        }
        let cells = Cells::of(&map);
        let door = cells
            .partition
            .doors
            .first()
            .expect("room 1's door is recognised");
        let tree = cells.full_tree();
        let on_door_plane = |node: usize| {
            let entry = &tree.nodes[node];
            let plane = (entry.plane_normal, entry.plane_distance);
            door.planes.iter().any(|&(n, d)| {
                planes_equivalent((n, d), plane) || planes_equivalent((-n, -d), plane)
            })
        };
        let record = record_of(&cells);
        let room_two_on_door_planes: Vec<(usize, Verdict)> = record
            .verdicts
            .iter()
            .copied()
            .filter(|&(node, _)| on_door_plane(node) && in_room_two(&cells, node))
            .collect();
        let doors_kept = record
            .verdicts
            .iter()
            .filter(|&&(_, v)| v == Verdict::Door)
            .count();
        // What the guard read before it skipped the void: every full-tree
        // leaf under the split, exterior included.
        let void_reading = room_two_on_door_planes
            .iter()
            .filter(|&&(node, _)| {
                let entry = &tree.nodes[node];
                door.splits(
                    (entry.plane_normal, entry.plane_distance),
                    &region_bounds(tree, &BspChild::Node(node)),
                )
            })
            .count();
        // What the guard read before it read open leaves alone: the grid
        // boxes of every full-tree leaf under the split but the exterior,
        // solid ones included.
        let tier = &cells.partition.tier;
        let solid_reading = room_two_on_door_planes
            .iter()
            .filter(|&&(node, _)| {
                let entry = &tree.nodes[node];
                let mut leaves = Vec::new();
                collect_leaves(tree, &BspChild::Node(node), &mut leaves);
                let mut geometry = Aabb::empty();
                for leaf in leaves
                    .into_iter()
                    .filter(|l| !cells.full_exterior.contains(l))
                {
                    let bounds = tier.regions.quantised_bounds(leaf);
                    if bounds.is_valid() {
                        geometry.expand_aabb(bounds);
                    }
                }
                door.splits((entry.plane_normal, entry.plane_distance), &geometry)
            })
            .count();
        println!(
            "C11 door elsewhere, {name}: room-2 splits on door planes {room_two_on_door_planes:?}, \
             {void_reading} of them doors when read through the void, {solid_reading} when read \
             over solid leaves; {doors_kept} splits kept as door planes"
        );
        assert!(
            !room_two_on_door_planes.is_empty(),
            "precondition, {name}: room 2 holds a judged split on a plane of room 1's door"
        );
        assert!(
            doors_kept > 0,
            "precondition, {name}: the door's own planes are kept as door planes"
        );
        for (node, verdict) in room_two_on_door_planes {
            assert_ne!(
                verdict,
                Verdict::Door,
                "{name}: room 2's split at node {node} is no door plane"
            );
        }
    }
}

fn collect_leaves(tree: &BspTree, child: &BspChild, out: &mut Vec<usize>) {
    match *child {
        BspChild::Leaf(leaf) => out.push(leaf),
        BspChild::Node(node) => {
            collect_leaves(tree, &tree.nodes[node].front, out);
            collect_leaves(tree, &tree.nodes[node].back, out);
        }
    }
}

#[test]
fn collapse_on_two_threads_gives_each_compile_its_cells_alone() {
    // C12, P8: door planes reach the pass with the compile.
    let (door, doorless) = (three_rooms(true), three_rooms(false));
    let (door_cells, doorless_cells) = (Cells::of(&door), Cells::of(&doorless));
    let leaked = collapse_recorded(
        doorless_cells.full_tree(),
        doorless_cells.partition.tier.clone(),
        &doorless_cells.full_exterior,
        &door_cells.partition.doors,
        &[],
        &[],
        doorless_cells.partition.pitch_m,
    )
    .0;
    assert_ne!(
        tier_key(&leaked),
        tier_key(&doorless_cells.tier),
        "precondition: the door's planes, leaked into the doorless compile, would change it"
    );
    let compiled = |map: &MapText| {
        let cells = Cells::of(map);
        (key(&cells), tier_key(&cells.tier))
    };
    let alone = (compiled(&door), compiled(&doorless));
    let together = std::thread::scope(|scope| {
        let with_door = scope.spawn(|| compiled(&door));
        let without_door = scope.spawn(|| compiled(&doorless));
        (
            with_door.join().expect("door compile"),
            without_door.join().expect("doorless compile"),
        )
    });
    assert_eq!(together, alone);
}

/// The collapsed tier's record: which nodes stay tier splits, and each
/// tier leaf's full-tree leaves.
fn tier_key(tier: &OccluderTier) -> (Vec<bool>, Vec<(usize, usize)>) {
    (
        tier.node_is_tier.clone(),
        tier.leaves
            .iter()
            .map(|leaf| (leaf.leaf_range.start, leaf.leaf_range.end))
            .collect(),
    )
}

#[test]
fn collapse_and_the_tier_build_hold_no_static_thread_local_or_environment_state() {
    // C12, P8: nothing the pass or the tier reads lives outside the compile.
    for (name, source) in [
        ("collapse.rs", include_str!("collapse.rs")),
        ("collapse/guards.rs", include_str!("collapse/guards.rs")),
        ("collapse/seeds.rs", include_str!("collapse/seeds.rs")),
        (
            "cell_cap.rs",
            include_str!("../../partition/brush_bsp/cell_cap.rs"),
        ),
        (
            "occluder_tier.rs",
            include_str!("../../partition/brush_bsp/occluder_tier.rs"),
        ),
    ] {
        for (number, line) in source.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            assert!(
                !code.contains("thread_local!")
                    && !code.contains("std::env")
                    && !code.contains("env::var")
                    && !has_static_item(code),
                "{name}:{}: {line}",
                number + 1
            );
        }
    }
}

#[test]
fn a_split_hint_keeps_a_split_the_pass_would_undo_and_the_hinted_map_builds() {
    // H1 (owner ruling, 2026-12-02): as with a door plane, the pass never
    // undoes a split a `stream_split_volume` matches a runtime portal on, so
    // a hint that resolves before the pass resolves after it. The hint
    // straddles the attached wall's prism plane across the open floor, the
    // split C1 shows the pass undoing.
    let bare = attached_wall(P);
    let mut hinted = attached_wall(P);
    hinted.brush_entity(
        "stream_split_volume",
        &[],
        &[([584.0, 600.0, 8.0], [616.0, 1000.0, 200.0])],
    );
    let bare_cells = Cells::of(&bare);
    assert_eq!(
        cell_in(&bare_cells.runtime, BEHIND_WEST),
        cell_in(&bare_cells.runtime, BEHIND_EAST),
        "precondition: without the hint the pass undoes the split"
    );

    let cells = Cells::of(&hinted);
    assert_eq!(
        cells.map_data.streaming_split_regions.len(),
        1,
        "the hint parses"
    );
    assert_ne!(
        cell_in(&cells.runtime, BEHIND_WEST),
        cell_in(&cells.runtime, BEHIND_EAST),
        "the hinted split stays"
    );
    assert_eq!(
        record_of(&cells)
            .verdicts
            .iter()
            .filter(|&&(_, verdict)| verdict == Verdict::Hint)
            .count(),
        1,
        "one split is kept for the hint"
    );
    try_compile(&hinted).expect("the hinted map builds: its seam matches the kept split's portal");
}

#[test]
fn a_split_hint_keeps_every_split_it_crosses_and_the_map_builds() {
    // H1, hint scope (owner ruling, 2026-12-02, by delegation): a hint keeps
    // every split whose pre-pass portal it matches, as it seams every portal
    // it matches, not only the one its author meant. This hint runs the hall's
    // depth along the attached wall's prism plane, across the wall's own
    // planes.
    let mut map = attached_wall(P);
    map.brush_entity(
        "stream_split_volume",
        &[],
        &[([584.0, 8.0, 8.0], [616.0, P - 8.0, 200.0])],
    );
    let cells = Cells::of(&map);
    let tree = cells.full_tree();
    let tier = &cells.partition.tier;
    let hint = CheckedSplitRegion::check(&cells.map_data.streaming_split_regions[0])
        .expect("the hint validates");
    let pockets = portals::interior_pockets(tree, tier, &cells.full_exterior);
    let pre_pass = CellTree::build(tree, tier, &cells.full_exterior, &pockets);
    let crossed: BTreeSet<usize> =
        portals::generate_runtime_portals_at_nodes(tree, tier, &pre_pass)
            .into_iter()
            .filter(|(_, portal)| hint.matches(portal))
            .map(|(node, _)| node)
            .collect();
    println!("hint scope: the hint crosses the pre-pass splits at nodes {crossed:?}");
    assert!(
        crossed.len() >= 2,
        "precondition: the hint crosses more than one split before the pass"
    );
    for node in &crossed {
        assert!(
            cells.tier.node_is_tier[*node],
            "the split at node {node}, which the hint crosses, stays a tier split"
        );
    }
    try_compile(&map).expect("the hinted map builds: its seams match the kept splits' portals");
}

/// True when `code` names `static` other than as the `'static` lifetime.
fn has_static_item(code: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    code.match_indices("static").any(|(at, _)| {
        let before = code[..at].chars().next_back();
        let after = code[at + "static".len()..].chars().next();
        before != Some('\'') && !before.is_some_and(ident) && !after.is_some_and(ident)
    })
}
