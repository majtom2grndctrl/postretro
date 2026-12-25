// See-through brushes' sides in face extraction: each piece shows once, in
// front of it, buried by what the rules let bury it, and yields to opaque faces.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 3)

use std::collections::HashSet;

use glam::DVec3;
use postretro_test_log_capture::LogCapture;

use super::convex::{convex_overlaps, polygon_area};
use super::tests::{box_brush_with_sides_per_face, split_at_x_one_tree};
use super::*;
use crate::partition::InteriorPockets;
use crate::partition::brush_bsp::build_bsp_from_solid_brushes;

/// How a side reaches its leaf: the two walks extraction makes.
#[derive(Debug, Clone, Copy)]
enum Walk {
    /// Every node is a tier node, so a side clips down to single open leaves.
    Tier,
    /// The whole tree lies below one tier leaf, so a side is cut by burying
    /// brushes and only listed by the tree.
    BelowTier,
}

const WALKS: [Walk; 2] = [Walk::Tier, Walk::BelowTier];

/// Extract over `tree` with `pocket_of` naming each leaf's pocket.
fn extract_over(
    tree: &mut BspTree,
    brushes: &[BrushVolume],
    see_through: &[bool],
    walk: Walk,
    pocket_of: Vec<usize>,
) -> Vec<Face> {
    let node_is_tier = vec![matches!(walk, Walk::Tier); tree.nodes.len()];
    let pockets = InteriorPockets::new(pocket_of);
    let exterior = HashSet::new();
    extract_pocket_faces(
        tree,
        brushes,
        &PocketScope {
            node_is_tier: &node_is_tier,
            pockets: &pockets,
            exterior: &exterior,
            see_through,
        },
    )
    .faces
}

/// The faces of `brushes`, each paired with whether it is see-through, over
/// the tree of the opaque ones.
fn faces_of(brushes: &[(BrushVolume, bool)], walk: Walk) -> Vec<Face> {
    let (volumes, see_through): (Vec<BrushVolume>, Vec<bool>) = brushes.iter().cloned().unzip();
    let mut tree = build_bsp_from_solid_brushes(&volumes, &see_through).expect("tree builds");
    // The space around these fixtures' solids is all connected, so one tier
    // leaf holding the tree holds one pocket of it.
    let first_open = tree.leaves.iter().position(|leaf| !leaf.is_solid);
    let pocket_of = (0..tree.leaves.len())
        .map(|leaf| match (walk, first_open) {
            (Walk::BelowTier, Some(open)) if !tree.leaves[leaf].is_solid => open,
            _ => leaf,
        })
        .collect();
    extract_over(&mut tree, &volumes, &see_through, walk, pocket_of)
}

fn box_at(min: [f64; 3], max: [f64; 3], texture: &str) -> BrushVolume {
    trimmed_box_at(min, max, [texture; 6])
}

/// A box wearing `textures` on its +x, -x, +y, -y, +z and -z sides, each
/// wound about its outward normal as the parser winds it: coplanar
/// containment reads the winding, and the shared fixture's varies.
fn trimmed_box_at(min: [f64; 3], max: [f64; 3], textures: [&str; 6]) -> BrushVolume {
    let (min, max) = (DVec3::from_array(min), DVec3::from_array(max));
    let mut brush = box_brush_with_sides_per_face(min, max, textures);
    for side in &mut brush.sides {
        let corner = side.vertices[1];
        let turn = (corner - side.vertices[0]).cross(side.vertices[2] - corner);
        if turn.dot(side.normal) < 0.0 {
            side.vertices.reverse();
        }
    }
    brush
}

/// Area of brush `brush`'s faces on the oriented plane.
fn area_on(faces: &[Face], brush: usize, normal: DVec3, distance: f64) -> f64 {
    faces
        .iter()
        .filter(|face| {
            face.brush_index == brush
                && face.normal.dot(normal) > 0.999
                && (face.distance - distance).abs() < 2e-3
        })
        .map(|face| polygon_area(&face.vertices, normal))
        .sum()
}

fn close(area: f64, expected: f64) -> bool {
    (area - expected).abs() < 1e-3
}

/// The one-node tree split at x = 1 with its node facing +x or -x; leaf 1 is
/// x > 1 and leaf 0 is x < 1 either way.
fn split_tree(node_faces_plus_x: bool) -> BspTree {
    let mut tree = split_at_x_one_tree();
    if !node_faces_plus_x {
        let node = &mut tree.nodes[0];
        (node.plane_normal, node.plane_distance) = (DVec3::NEG_X, -1.0);
        (node.front, node.back) = (BspChild::Leaf(0), BspChild::Leaf(1));
    }
    tree
}

// The node match takes 0.1 mm and the split 1 mm: between the two a side
// went whole to both children, and both are open around a see-through brush.
#[test]
fn a_side_on_or_beside_a_split_plane_shows_once_in_the_cell_in_front_of_it() {
    for walk in WALKS {
        for node_faces_plus_x in [true, false] {
            for offset in [0.0, 5e-4, -5e-4] {
                for side_faces_plus_x in [true, false] {
                    let x = 1.0 + offset;
                    let (pane, normal, front_leaf) = if side_faces_plus_x {
                        (
                            box_at([-1.0, 0.0, 0.0], [x, 2.0, 2.0], "glass"),
                            DVec3::X,
                            1,
                        )
                    } else {
                        (
                            box_at([x, 0.0, 0.0], [3.0, 2.0, 2.0], "glass"),
                            DVec3::NEG_X,
                            0,
                        )
                    };
                    let mut tree = split_tree(node_faces_plus_x);
                    let faces = extract_over(&mut tree, &[pane], &[true], walk, vec![0, 1]);
                    let row = format!(
                        "{walk:?}, node +x {node_faces_plus_x}, side +x {side_faces_plus_x}, \
                         {offset} m off the plane"
                    );
                    let shown: Vec<usize> = (0..faces.len())
                        .filter(|&face| faces[face].normal == normal)
                        .collect();
                    assert_eq!(shown.len(), 1, "{row}: one face");
                    assert!(
                        tree.leaves[front_leaf].face_indices.contains(&shown[0]),
                        "{row}: listed in front of it"
                    );
                }
            }
        }
    }
}

#[test]
fn a_side_crossing_a_split_plane_is_still_cut_by_it() {
    let mut tree = split_tree(true);
    let pane = box_at([0.0, 0.0, 0.0], [3.0, 2.0, 2.0], "glass");
    extract_over(&mut tree, &[pane], &[true], Walk::Tier, vec![0, 1]);
    // Four sides cross x = 1 and each end lies on one side of it.
    assert_eq!(tree.leaves[0].face_indices.len(), 5);
    assert_eq!(tree.leaves[1].face_indices.len(), 5);
}

/// An opaque slab whose top is z = 0, x and y in 0..10.
fn floor() -> (BrushVolume, bool) {
    (box_at([0.0, 0.0, -1.0], [10.0, 10.0, 0.0], "floor"), false)
}

/// Two boxes touching at x = 4 over the floor, wearing `left` and `right`.
fn touching_panes(left: BrushVolume, right: BrushVolume) -> [(BrushVolume, bool); 3] {
    [floor(), (left, true), (right, true)]
}

const LEFT: ([f64; 3], [f64; 3]) = ([2.0, 2.0, 1.0], [4.0, 4.0, 3.0]);
const RIGHT: ([f64; 3], [f64; 3]) = ([4.0, 2.0, 1.0], [6.0, 4.0, 3.0]);

#[test]
fn touching_brushes_of_one_see_through_texture_show_no_face_between_them() {
    for walk in WALKS {
        let brushes = touching_panes(
            box_at(LEFT.0, LEFT.1, "test/glass"),
            box_at(RIGHT.0, RIGHT.1, "textures/Test/GLASS"),
        );
        let faces = faces_of(&brushes, walk);
        assert_eq!(area_on(&faces, 1, DVec3::X, 4.0), 0.0, "{walk:?}");
        assert_eq!(area_on(&faces, 2, DVec3::NEG_X, -4.0), 0.0, "{walk:?}");
        // Their outer ends are whole.
        assert!(close(area_on(&faces, 1, DVec3::NEG_X, -2.0), 4.0));
        assert!(close(area_on(&faces, 2, DVec3::X, 6.0), 4.0));
    }
}

#[test]
fn overlapping_brushes_of_one_see_through_texture_show_their_outer_surface_alone() {
    for walk in WALKS {
        let brushes = touching_panes(
            box_at([2.0, 2.0, 1.0], [5.0, 4.0, 3.0], "glass"),
            box_at(RIGHT.0, RIGHT.1, "glass"),
        );
        let faces = faces_of(&brushes, walk);
        let area: f64 = faces
            .iter()
            .filter(|face| face.brush_index != 0)
            .map(|face| polygon_area(&face.vertices, face.normal))
            .sum();
        // The surface of one 4 x 2 x 2 box.
        assert!(close(area, 4.0 * 8.0 + 2.0 * 4.0), "{walk:?}: {area}");
    }
}

#[test]
fn touching_brushes_of_two_see_through_textures_keep_both_faces_between_them() {
    for walk in WALKS {
        let brushes = touching_panes(
            box_at(LEFT.0, LEFT.1, "glass"),
            box_at(RIGHT.0, RIGHT.1, "grate"),
        );
        let faces = faces_of(&brushes, walk);
        assert!(close(area_on(&faces, 1, DVec3::X, 4.0), 4.0), "{walk:?}");
        assert!(
            close(area_on(&faces, 2, DVec3::NEG_X, -4.0), 4.0),
            "{walk:?}"
        );
    }
}

#[test]
fn a_see_through_brush_with_one_other_side_buries_nothing() {
    for walk in WALKS {
        // The right box wears glass where they touch and metal on its top.
        let trimmed = trimmed_box_at(
            RIGHT.0,
            RIGHT.1,
            ["glass", "glass", "glass", "glass", "metal", "glass"],
        );
        let brushes = touching_panes(box_at(LEFT.0, LEFT.1, "glass"), trimmed);
        let faces = faces_of(&brushes, walk);
        assert!(close(area_on(&faces, 1, DVec3::X, 4.0), 4.0), "{walk:?}");
        // The left box is glass all over, so it buries the right one's side.
        assert_eq!(area_on(&faces, 2, DVec3::NEG_X, -4.0), 0.0, "{walk:?}");
    }
}

#[test]
fn a_brush_on_the_floor_buries_the_floor_under_it_only_when_opaque() {
    for walk in WALKS {
        let stood = box_at([2.0, 3.0, 0.0], [4.0, 6.0, 2.0], "glass");
        let top = |see_through: bool| {
            let faces = faces_of(&[floor(), (stood.clone(), see_through)], walk);
            // The floor buries the brush's own underside either way.
            assert_eq!(area_on(&faces, 1, DVec3::NEG_Z, 0.0), 0.0, "{walk:?}");
            area_on(&faces, 0, DVec3::Z, 0.0)
        };
        assert!(close(top(true), 100.0), "{walk:?}: see-through");
        assert!(close(top(false), 100.0 - 6.0), "{walk:?}: opaque");
    }
}

/// The wall whose +x face is x = 1, y and z in 0..4, moved `shift` along y.
fn wall(shift: f64) -> BrushVolume {
    box_at([0.0, shift, 0.0], [1.0, 4.0 + shift, 4.0], "wall")
}

/// A box set in the wall with its +x face flush with the wall's.
fn flush(y: [f64; 2], z: [f64; 2], shift: f64, texture: &str) -> BrushVolume {
    box_at(
        [0.5, y[0] + shift, z[0]],
        [1.0, y[1] + shift, z[1]],
        texture,
    )
}

// Whichever contains the other, and whichever sorts first: the shift moves
// both sides' content digests.
#[test]
fn an_opaque_face_keeps_the_plane_it_shares_with_a_see_through_brushs_side() {
    let rows = [
        ("inside the wall face", [1.0, 2.0], [1.0, 2.0], 0.0),
        (
            "around the wall face",
            [-1.0, 5.0],
            [-1.0, 5.0],
            36.0 - 16.0,
        ),
        ("half over its edge", [2.0, 6.0], [1.0, 3.0], 8.0 - 4.0),
    ];
    for walk in WALKS {
        for shift in 0..6 {
            let shift = f64::from(shift);
            for (row, y, z, pane_area) in rows {
                let brushes = [(flush(y, z, shift, "glass"), true), (wall(shift), false)];
                let faces = faces_of(&brushes, walk);
                let row = format!("{walk:?}, {row}, shift {shift}");
                assert!(
                    close(area_on(&faces, 1, DVec3::X, 1.0), 16.0),
                    "{row}: the wall face is whole"
                );
                assert!(
                    close(area_on(&faces, 0, DVec3::X, 1.0), pane_area),
                    "{row}: the pane keeps what lies outside it"
                );
                let on_plane = |brush: usize| {
                    faces
                        .iter()
                        .filter(move |face| face.brush_index == brush && face.normal == DVec3::X)
                };
                assert!(
                    on_plane(0).all(|pane| on_plane(1).all(|wall| !convex_overlaps(
                        &pane.vertices,
                        &wall.vertices,
                        DVec3::X
                    ))),
                    "{row}: nothing is drawn twice"
                );
            }
        }
    }
}

#[test]
fn a_larger_opaque_side_still_replaces_the_wall_face_it_covers() {
    let brushes = [
        (flush([-1.0, 5.0], [-1.0, 5.0], 0.0, "panel"), false),
        (wall(0.0), false),
    ];
    let faces = faces_of(&brushes, Walk::BelowTier);
    assert_eq!(area_on(&faces, 1, DVec3::X, 1.0), 0.0);
    assert!(close(area_on(&faces, 0, DVec3::X, 1.0), 36.0));
}

#[test]
fn opaque_trim_on_a_see_through_brush_yields_to_the_wall_too() {
    let trimmed = trimmed_box_at(
        [0.5, -1.0, -1.0],
        [1.0, 5.0, 5.0],
        ["metal", "glass", "glass", "glass", "glass", "glass"],
    );
    for walk in WALKS {
        let faces = faces_of(&[(trimmed.clone(), true), (wall(0.0), false)], walk);
        assert!(
            close(area_on(&faces, 1, DVec3::X, 1.0), 16.0),
            "{walk:?}: the wall face is whole"
        );
        assert!(
            close(area_on(&faces, 0, DVec3::X, 1.0), 20.0),
            "{walk:?}: the trim keeps the rest"
        );
    }
}

#[test]
fn a_yielding_side_warns_once_per_pair_of_textures_and_says_what_to_do() {
    let brushes = [
        (flush([0.5, 1.0], [1.0, 2.0], 0.0, "test/glass"), true),
        (flush([1.5, 2.0], [1.0, 2.0], 0.0, "test/glass"), true),
        (flush([2.5, 3.0], [1.0, 2.0], 0.0, "test/grate"), true),
        // Its own texture: nothing visible is lost.
        (flush([3.0, 3.5], [1.0, 2.0], 0.0, "wall"), true),
        (wall(0.0), false),
    ];
    let capture = LogCapture::start();
    faces_of(&brushes, Walk::BelowTier);
    let warnings: Vec<String> = capture
        .records()
        .into_iter()
        .filter(|record| record.level == log::Level::Warn)
        .map(|record| record.message)
        .collect();
    assert_eq!(warnings.len(), 2, "{warnings:#?}");
    for (warning, texture) in warnings.iter().zip(["test/glass", "test/grate"]) {
        assert!(warning.contains(&format!("'{texture}'")), "{warning}");
        assert!(warning.contains("'wall'"), "{warning}");
        assert!(warning.contains("Move the see-through brush"), "{warning}");
    }
}
