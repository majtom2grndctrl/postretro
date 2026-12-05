// Faces per (brush side, pre-collapse pocket): every face is convex and
// listed in one leaf of its own pocket; an edit re-cuts only the faces of
// brushes it touches or buries unless it moves an occluder-tier split; a
// collapse flip, a pocket join or split and a seal turned into a leak and
// back re-cut nothing else.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 3)

use std::collections::BTreeSet;

use glam::DVec3;

use super::face_pocket_test_fixtures::{
    assert_warm_chain_equals_cold, faces_by_brush, recut_faces, tier_splits, touched_by,
};
use super::pocket_premise_tests::{partition_fixture_set, shipped_cells_of_dev_map};
use super::quake_pitch_m;
use super::test_fixtures::{MapText, P};
use super::{ShippedCells, classify};
use crate::fixture_pipeline::GATE_FIXTURES;
use crate::map_data::{BrushVolume, Face};
use crate::partition::find_leaf_for_point;
use crate::partition::occluder_classify::OccluderVerdict;
use crate::portals;

fn cells_of(map: &MapText) -> ShippedCells {
    built(map).1
}

/// The map's world brushes and its partition as the pipeline ships it.
fn built(map: &MapText) -> (Vec<BrushVolume>, ShippedCells) {
    let map_data = map.parse();
    let cells = ShippedCells::of_map(&map_data, quake_pitch_m()).expect("fixture partitions");
    (map_data.brush_volumes, cells)
}

// ---- G1 ----

/// Whether `face` is a convex polygon on its own plane: every turn bends the
/// same way about its normal, and it encloses area.
fn is_convex(face: &Face) -> bool {
    let v = &face.vertices;
    if v.len() < 3 {
        return false;
    }
    let (mut positive, mut negative) = (false, false);
    let mut twice_area = DVec3::ZERO;
    for i in 0..v.len() {
        let (a, b, c) = (v[i], v[(i + 1) % v.len()], v[(i + 2) % v.len()]);
        let turn = (b - a).cross(c - b).dot(face.normal);
        positive |= turn > 1e-9;
        negative |= turn < -1e-9;
        twice_area += a.cross(b);
    }
    !(positive && negative) && twice_area.dot(face.normal).abs() > 1e-12
}

/// G1 over one partition: each face is convex and listed in exactly one
/// leaf, an interior leaf naming its pre-collapse pocket, and the leaf a
/// sample just in front of the face's centroid falls in belongs to that
/// pocket. Returns the faces checked and the samples that fell in solid or
/// exterior space, where a sliver of a face lies within tolerance of it.
fn assert_faces_listed_in_their_own_pocket(name: &str, cells: &ShippedCells) -> (usize, usize) {
    let tree = &cells.partition.result.tree;
    let faces = &cells.partition.result.faces;
    let exterior = &cells.full_exterior;
    let pockets = portals::interior_pockets(tree, &cells.partition.tier, exterior);
    let mut listing = vec![Vec::new(); faces.len()];
    for (leaf, entry) in tree.leaves.iter().enumerate() {
        for &face in &entry.face_indices {
            listing[face].push(leaf);
        }
    }
    let mut unsampled = 0;
    for (index, face) in faces.iter().enumerate() {
        assert!(is_convex(face), "{name}: face {index} is convex");
        let [leaf] = listing[index][..] else {
            panic!(
                "{name}: face {index} is listed in leaves {:?}",
                listing[index]
            );
        };
        assert!(
            !tree.leaves[leaf].is_solid && !exterior.contains(&leaf),
            "{name}: face {index} is listed in an interior leaf"
        );
        assert_eq!(
            pockets.pocket_of(leaf),
            leaf,
            "{name}: face {index} is listed in the leaf naming its pocket"
        );
        let centroid = face.vertices.iter().copied().sum::<DVec3>() / face.vertices.len() as f64;
        let front = find_leaf_for_point(tree, centroid + face.normal * 2e-3);
        if tree.leaves[front].is_solid || exterior.contains(&front) {
            unsampled += 1;
            continue;
        }
        assert_eq!(
            pockets.pocket_of(front),
            leaf,
            "{name}: face {index} is listed in the pocket in front of it"
        );
    }
    (faces.len(), unsampled)
}

/// Pairs of drawn faces on one oriented plane whose interiors overlap by
/// more than a millimetre: two faces drawn over each other.
fn overlapping_coplanar_pairs(faces: &[Face]) -> Vec<(usize, usize)> {
    // Separating axis over both polygons' in-plane edge normals.
    let separated = |a: &Face, b: &Face| {
        [(a, b), (b, a)].iter().any(|(p, q)| {
            let n = p.vertices.len();
            let centroid = p.vertices.iter().copied().sum::<DVec3>() / n as f64;
            (0..n).any(|i| {
                let (s, e) = (p.vertices[i], p.vertices[(i + 1) % n]);
                let mut out = (e - s).cross(p.normal);
                if out.length_squared() < 1e-24 {
                    return false;
                }
                out = out.normalize();
                if (centroid - s).dot(out) > 0.0 {
                    out = -out;
                }
                q.vertices.iter().all(|&v| (v - s).dot(out) >= -1e-3)
            })
        })
    };
    let mut pairs = Vec::new();
    for i in 0..faces.len() {
        for j in i + 1..faces.len() {
            let (a, b) = (&faces[i], &faces[j]);
            if (a.normal - b.normal).length() < 1e-4
                && (a.distance - b.distance).abs() < 1e-3
                && !separated(a, b)
            {
                pairs.push((i, j));
            }
        }
    }
    pairs
}

// G1: every emitted face is convex and listed in one leaf of its own pocket,
// and the coverage proof finds no unproven span, on every gate fixture.
#[test]
fn every_face_is_convex_and_listed_in_one_leaf_of_its_own_pocket_on_every_gate_fixture() {
    for &name in GATE_FIXTURES {
        let cells = shipped_cells_of_dev_map(name);
        let (checked, unsampled) = assert_faces_listed_in_their_own_pocket(name, &cells);
        assert!(checked > 0, "{name}: emits faces");
        assert_eq!(unsampled, 0, "{name}: every face fronts open space");
        assert_eq!(
            overlapping_coplanar_pairs(&cells.partition.result.faces),
            Vec::<(usize, usize)>::new(),
            "{name}: no two faces draw over each other"
        );

        let (geometry, brushes) = crate::geometry::extract_geometry_with_brushes(
            &cells.partition.result.faces,
            &cells.runtime.cells.tree,
            &cells.runtime.cells.exterior_cells,
        );
        assert_eq!(
            geometry.face_index_ranges.len(),
            checked,
            "{name}: geometry draws every face"
        );
        let report = crate::coverage_proof::prove_coverage(
            &geometry,
            &brushes,
            &crate::governor::Governor::new(1, false),
        );
        assert!(
            report.unproven.is_empty(),
            "{name}: the coverage proof passes: {} unproven span(s), {:.6} m",
            report.unproven.len(),
            report.unproven_length()
        );
    }
    // The leaky room lists no face: its every pocket is exterior.
    for (name, map) in partition_fixture_set() {
        let (_, unsampled) = assert_faces_listed_in_their_own_pocket(name, &cells_of(&map));
        assert_eq!(unsampled, 0, "{name}: every face fronts open space");
    }
}

// ---- G2 ----

/// A sealed hall 1024 × 1024 × 256 u holding an occluding wall out from its
/// west wall (600 u long, full height) and two crates under the occluder
/// floor height, so both crates are exempt detail. Brushes: the hall's six
/// slabs, then the wall (6), crate A at x `crate_x` (7) and crate B (8).
fn crate_room(wall_y: f64, crate_x: f64) -> MapText {
    let mut map = MapText::new();
    map.hall([1024.0, 1024.0, 256.0])
        .solid([0.0, wall_y, 0.0], [600.0, wall_y + 32.0, 256.0])
        .solid([crate_x, 200.0, 0.0], [crate_x + 48.0, 248.0, 32.0])
        .solid([800.0, 800.0, 0.0], [848.0, 848.0, 40.0])
        .light([700.0, 300.0, 200.0], 800.0);
    map
}

/// The two builds of an edit: their partitions, tier splits, and the faces
/// of brushes the edit neither touches nor buries that one build holds and
/// the other does not.
struct EditOutcome {
    before: ShippedCells,
    after: ShippedCells,
    recut_untouched: usize,
    untouched_with_faces: usize,
}

impl EditOutcome {
    fn of(before: &MapText, after: &MapText, edited: &[usize]) -> Self {
        let ((before_brushes, before), (after_brushes, after)) = (built(before), built(after));
        let touched = touched_by(&before_brushes, &after_brushes, edited);
        let recut_untouched =
            recut_faces(&before.partition.result, &after.partition.result, |brush| {
                !touched.contains(&brush)
            });
        let untouched_with_faces = faces_by_brush(&before.partition.result)
            .keys()
            .filter(|brush| !touched.contains(brush))
            .count();
        Self {
            before,
            after,
            recut_untouched,
            untouched_with_faces,
        }
    }

    fn tier_moved(&self) -> bool {
        tier_splits(&self.before.partition) != tier_splits(&self.after.partition)
    }
}

/// Brush `brush`'s verdict alone, and the occluding sections' members.
fn classified(map: &MapText, brush: usize) -> (OccluderVerdict, Vec<Vec<usize>>) {
    let classification = classify(&map.parse().brush_volumes).expect("classifies");
    let sections = classification
        .occluding_sections()
        .into_iter()
        .map(<[usize]>::to_vec)
        .collect();
    (classification.verdicts[brush], sections)
}

// G2: a detail brush moved inside a room, moving no occluder-tier split,
// re-cuts no face of a brush it neither touches nor buries; the same move
// re-cut the hall's walls and ceiling while faces followed full-tree leaves.
#[test]
fn a_detail_move_that_moves_no_tier_split_recuts_no_untouched_brush() {
    let (before, after) = (crate_room(496.0, 200.0), crate_room(496.0, 264.0));
    assert_eq!(classified(&before, 6).0, OccluderVerdict::Occludes);
    assert_ne!(classified(&after, 7).0, OccluderVerdict::Occludes);
    let edit = EditOutcome::of(&before, &after, &[7]);
    assert!(!edit.tier_moved(), "precondition: the crate is detail");
    assert!(
        edit.untouched_with_faces >= 6,
        "walls, ceiling, the occluder and crate B keep faces"
    );
    assert_eq!(edit.recut_untouched, 0, "no untouched brush is re-cut");
}

// P25: an occluder moved moves tier splits, and may re-cut faces of brushes
// it never touches: here the wall's planes cross the far walls.
#[test]
fn an_occluder_move_moves_tier_splits_and_may_recut_untouched_brushes() {
    let edit = EditOutcome::of(&crate_room(496.0, 200.0), &crate_room(560.0, 200.0), &[6]);
    assert!(edit.tier_moved(), "the occluder's planes are tier splits");
    assert!(
        edit.recut_untouched > 0,
        "pinned: the moved split re-cuts the far walls"
    );
}

/// A corridor 1024 u long and 144 u (3.7 m) wide, 160 u tall, with two
/// pillars 24 × 40 u across it: each alone is under the occluder floor
/// width, so exempt. Pillar A stands at x 500; pillar B at `b_x` and y 72,
/// flush beside A (y 32–72) when `b_x` is 500, where the two make one
/// cluster section 80 u (2 m) wide, more than half the corridor's width.
fn pillar_corridor(b_x: f64) -> MapText {
    let mut map = MapText::new();
    map.hall([1024.0, 144.0, 160.0])
        .solid([500.0, 32.0, 0.0], [524.0, 72.0, 160.0])
        .solid([b_x, 72.0, 0.0], [b_x + 24.0, 112.0, 160.0])
        .light([200.0, 72.0, 120.0], 800.0);
    map
}

// P25: a detail brush moved flush beside another forms an occluding section,
// which moves tier splits; such a move may re-cut untouched brushes.
#[test]
fn a_detail_move_forming_an_occluding_section_moves_tier_splits() {
    let (apart, flush) = (pillar_corridor(700.0), pillar_corridor(500.0));
    for brush in [6, 7] {
        assert_ne!(classified(&flush, brush).0, OccluderVerdict::Occludes);
    }
    assert!(
        classified(&apart, 6).1.is_empty(),
        "apart, no section occludes"
    );
    assert_eq!(
        classified(&flush, 6).1,
        vec![vec![6, 7]],
        "flush, the pair is one occluding section"
    );
    let edit = EditOutcome::of(&apart, &flush, &[7]);
    assert!(edit.tier_moved(), "the flush pair occludes as one section");
    assert!(
        edit.recut_untouched > 0,
        "pinned: the section's planes re-cut the corridor's walls"
    );
}

/// A hall four and a half pitches long, one wide and 128 u (3.3 m) tall,
/// with a low wall across it 64 u thick and 70 u (1.8 m) tall: under the
/// see-over height, so exempt, and over half a grid line's slice, so the
/// cap refuses a line through it at every rank. It stands at `x` (centred).
fn low_wall_hall(x: f64) -> MapText {
    let mut map = MapText::new();
    map.hall([4.5 * P, P, 128.0])
        .solid([x - 32.0, 0.0, 0.0], [x + 32.0, P, 70.0])
        .light([0.5 * P, 0.5 * P, 100.0], 2000.0);
    map
}

// P25: a detail brush moved into a grid line's slice closes the slice past
// grid first's open share, which moves tier splits.
#[test]
fn a_detail_move_into_a_grid_lines_slice_moves_tier_splits() {
    let (clear, in_slice) = (low_wall_hall(1.5 * P), low_wall_hall(2.0 * P));
    for map in [&clear, &in_slice] {
        assert_ne!(classified(map, 6).0, OccluderVerdict::Occludes, "detail");
    }
    let edit = EditOutcome::of(&clear, &in_slice, &[6]);
    assert!(
        edit.tier_moved(),
        "the grid line's open-slice guard reads it"
    );
    assert!(
        edit.recut_untouched > 0,
        "pinned: the moved grid line re-cuts the hall's walls"
    );
}

/// A sealed hall 1024 × 1024 × 256 u with a free-standing wall 400 u
/// (10.2 m) long, too short for the open span in front of it, so exempt;
/// and an exempt pillar 24 × 24 u at `pillar` (min corner).
fn short_wall_room(pillar: [f64; 2]) -> MapText {
    let mut map = MapText::new();
    map.hall([1024.0, 1024.0, 256.0])
        .solid([300.0, 496.0, 0.0], [700.0, 528.0, 256.0])
        .solid(
            [pillar[0], pillar[1], 0.0],
            [pillar[0] + 24.0, pillar[1] + 24.0, 256.0],
        )
        .light([500.0, 800.0, 200.0], 800.0);
    map
}

// P25: a detail brush moved against a wall's open face bounds the open span
// the wall is judged against, flipping its occluder verdict, which moves
// tier splits.
#[test]
fn a_detail_move_flipping_a_neighbours_verdict_moves_tier_splits() {
    let (away, against) = (
        short_wall_room([100.0, 800.0]),
        short_wall_room([700.0, 528.0]),
    );
    assert_ne!(classified(&away, 6).0, OccluderVerdict::Occludes);
    assert_eq!(
        classified(&against, 6).0,
        OccluderVerdict::Occludes,
        "the pillar bounds the wall's open span"
    );
    assert_ne!(classified(&against, 7).0, OccluderVerdict::Occludes);
    let edit = EditOutcome::of(&away, &against, &[7]);
    assert!(edit.tier_moved(), "the wall's verdict flips");
    assert!(
        edit.recut_untouched > 0,
        "pinned: the wall's new tier planes re-cut the far walls"
    );
}

// ---- G3 ----

/// A sealed hall one pitch square and 512 u tall with an occluding wall out
/// from its west wall (`collapse_tests`' attached wall), whose free end's
/// prism plane splits the open floor behind it; with `pillars`, a row of
/// separate exempt pillars 100 u past the wall's end that hides most of each
/// side from the other.
fn attached_wall_room(pillars: bool) -> MapText {
    let mut map = MapText::new();
    map.hall([P, P, 512.0])
        .solid([0.0, 496.0, 0.0], [600.0, 528.0, 256.0])
        .light([300.0, 200.0, 300.0], 800.0);
    if pillars {
        let mut y = 560.0;
        while y + 24.0 <= 1008.0 {
            map.solid([700.0, y, 0.0], [724.0, y + 24.0, 512.0]);
            y += 32.0;
        }
    }
    map
}

const BEHIND_WEST: [f64; 3] = [300.0, 800.0, 100.0];
const BEHIND_EAST: [f64; 3] = [900.0, 800.0, 100.0];

// P13: a same-room edit flipping a tier split's collapse verdict re-cuts no
// face of an unedited brush.
#[test]
fn a_same_room_edit_flipping_a_collapse_verdict_recuts_no_unedited_face() {
    let (_, before) = built(&attached_wall_room(false));
    let (after_brushes, after) = built(&attached_wall_room(true));
    assert_eq!(
        tier_splits(&before.partition),
        tier_splits(&after.partition),
        "precondition: the pillars are detail"
    );
    let cell = |cells: &ShippedCells, q| {
        find_leaf_for_point(&cells.runtime.cells.tree, super::test_fixtures::engine(q))
    };
    assert_eq!(
        cell(&before, BEHIND_WEST),
        cell(&before, BEHIND_EAST),
        "precondition: the collapse undoes the split before the edit"
    );
    assert_ne!(
        cell(&after, BEHIND_WEST),
        cell(&after, BEHIND_EAST),
        "precondition: the pillars keep the split"
    );
    // The hall's six slabs and the wall (0..7) are unedited; the pillars,
    // added after them, stand on the floor and reach the ceiling.
    const UNEDITED: usize = 7;
    let pillars: Vec<usize> = (UNEDITED..after_brushes.len()).collect();
    let touched = touched_by(&after_brushes, &after_brushes, &pillars);
    assert!(touched.contains(&0) && !touched.contains(&6));
    let recut = recut_faces(&before.partition.result, &after.partition.result, |brush| {
        brush < UNEDITED && !touched.contains(&brush)
    });
    assert_eq!(recut, 0, "no unedited brush's face is re-cut");
}

/// `pocket_tests`' lane: a block parting one tier leaf into a west and an
/// east pocket, pierced by an 8 × 8 u tunnel at y 380–388 when `tunnel`.
/// Brushes: the hall's six, the wall's three, then the block's four.
fn lane(tunnel: bool) -> MapText {
    let mut map = MapText::new();
    map.hall([960.0, 512.0, 192.0])
        .solid([0.0, 256.0, 0.0], [80.0, 272.0, 192.0])
        .solid([144.0, 256.0, 0.0], [816.0, 272.0, 192.0])
        .solid([880.0, 256.0, 0.0], [960.0, 272.0, 192.0])
        .light([480.0, 128.0, 160.0], 800.0);
    map.solid([330.0, 272.0, 0.0], [630.0, 512.0, 40.0])
        .solid([330.0, 272.0, 48.0], [630.0, 512.0, 192.0])
        .solid(
            [330.0, 272.0, 40.0],
            [630.0, if tunnel { 380.0 } else { 388.0 }, 48.0],
        )
        .solid([330.0, 388.0, 40.0], [630.0, 512.0, 48.0]);
    map
}

fn pocket_count(cells: &ShippedCells) -> usize {
    let tree = &cells.partition.result.tree;
    let pockets = portals::interior_pockets(tree, &cells.partition.tier, &cells.full_exterior);
    (0..tree.leaves.len())
        .filter(|&leaf| !tree.leaves[leaf].is_solid && !cells.full_exterior.contains(&leaf))
        .map(|leaf| pockets.pocket_of(leaf))
        .collect::<BTreeSet<_>>()
        .len()
}

// P14: an edit joining or splitting two pockets of one tier leaf moves only
// listings: it re-cuts only faces of brushes it touches or buries, and a warm
// build through the stage cache equals cold at each step.
#[test]
fn an_edit_joining_or_splitting_pockets_recuts_only_touched_brushes_and_equals_cold() {
    let (joined, split) = (lane(true), lane(false));
    let edit = EditOutcome::of(&joined, &split, &[11]);
    assert!(!edit.tier_moved(), "precondition: the block is detail");
    assert_eq!(
        pocket_count(&edit.after),
        pocket_count(&edit.before) + 1,
        "closing the tunnel splits a pocket in two"
    );
    assert!(edit.untouched_with_faces > 0);
    assert_eq!(edit.recut_untouched, 0, "only touched brushes re-cut");
    let rejoin = EditOutcome::of(&split, &joined, &[11]);
    assert_eq!(
        rejoin.recut_untouched, 0,
        "reopening it re-cuts none either"
    );
    assert_warm_chain_equals_cold(
        "P14",
        &[
            ("joined", joined.clone()),
            ("split", split),
            ("rejoined", joined),
        ],
    );
}

/// Two sealed rooms 512 × 512 × 128 u apart, the east one holding a crate;
/// with `leak`, the east room's north wall stops 32 u under its ceiling, so
/// that room opens on the void and the west room stays sealed.
fn leaky_room(leak: bool) -> MapText {
    let mut map = MapText::new();
    let room = |map: &mut MapText, ox: f64, top: f64| {
        map.solid([ox - 16.0, -16.0, -16.0], [ox + 528.0, 528.0, 0.0])
            .solid([ox - 16.0, -16.0, 128.0], [ox + 528.0, 528.0, 144.0])
            .solid([ox - 16.0, -16.0, 0.0], [ox, 528.0, 128.0])
            .solid([ox + 512.0, -16.0, 0.0], [ox + 528.0, 528.0, 128.0])
            .solid([ox, -16.0, 0.0], [ox + 512.0, 0.0, 128.0])
            .solid([ox, 512.0, 0.0], [ox + 512.0, 528.0, top]);
    };
    room(&mut map, 0.0, 128.0);
    room(&mut map, 1024.0, if leak { 96.0 } else { 128.0 });
    map.solid([1224.0, 200.0, 0.0], [1288.0, 264.0, 48.0])
        .light([256.0, 128.0, 96.0], 400.0)
        .light([1280.0, 128.0, 96.0], 400.0);
    map
}

// P15: a seal turned into a leak and back. The leak floods the east room, so
// it lists no face there and re-cuts no face of the sealed west room; the
// reseal re-cuts no face the first seal held; a warm build through the stage
// cache equals cold at each step.
#[test]
fn a_seal_turned_into_a_leak_and_back_recuts_nothing_and_equals_cold() {
    const WEST_ROOM: usize = 6;
    let (sealed, leaking) = (cells_of(&leaky_room(false)), cells_of(&leaky_room(true)));
    let east_faces = |cells: &ShippedCells| {
        faces_by_brush(&cells.partition.result)
            .iter()
            .filter(|(brush, _)| **brush >= WEST_ROOM)
            .map(|(_, faces)| faces.len())
            .sum::<usize>()
    };
    assert!(east_faces(&sealed) > 0);
    assert_eq!(east_faces(&leaking), 0, "the leaking room lists no face");
    assert_eq!(
        recut_faces(
            &sealed.partition.result,
            &leaking.partition.result,
            |brush| { brush < WEST_ROOM }
        ),
        0,
        "the leak re-cuts no face of the sealed room"
    );
    let resealed = cells_of(&leaky_room(false));
    assert_eq!(
        recut_faces(&sealed.partition.result, &resealed.partition.result, |_| {
            true
        }),
        0,
        "the reseal re-cuts no face the first seal held"
    );
    assert_warm_chain_equals_cold(
        "P15",
        &[
            ("sealed", leaky_room(false)),
            ("leak", leaky_room(true)),
            ("resealed", leaky_room(false)),
        ],
    );
}

/// Run with `-- --ignored --nocapture`.
#[test]
#[ignore = "partitions the measurement maps; run on demand"]
fn faces_are_listed_in_their_own_pocket_and_never_overlap_on_the_measurement_maps() {
    for name in ["e24-environment-test", "campaign-test", "stress-street"] {
        let cells = shipped_cells_of_dev_map(name);
        let (checked, unsampled) = assert_faces_listed_in_their_own_pocket(name, &cells);
        let overlaps = overlapping_coplanar_pairs(&cells.partition.result.faces);
        println!(
            "{name}: {checked} faces, {unsampled} centroid samples in solid or exterior, \
             {} overlapping coplanar pair(s)",
            overlaps.len()
        );
        assert!(overlaps.is_empty(), "{name}: {overlaps:?}");
    }
}
