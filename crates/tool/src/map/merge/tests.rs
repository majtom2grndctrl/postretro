//! `map merge-brushes`: the merge rule, scope, linked groups, idempotence,
//! byte preservation and the command's file handling.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;
use std::path::Path;

use glam::DVec3;

use super::rule::Shape;
use super::{Merged, merge};
use crate::map::save;
use crate::map::test_maps::{
    cuboid, entity, map, parse, placed_cuboid, plain, planes_brush, worldspawn,
};

const CUBE: [f64; 3] = [64.0; 3];

fn merged(text: &str, linked_groups: bool) -> Merged {
    merge(&parse(text), linked_groups).expect("the merge verifies")
}

/// Brush count of `brushes` in one worldspawn after merging.
fn world_merge(brushes: &[String]) -> usize {
    let result = merged(&map(&[worldspawn(brushes)]), false);
    assert_eq!(
        parse(&result.text).brush_count(),
        result.report.brushes_after
    );
    result.report.brushes_after
}

fn lines(faces: &str) -> Vec<&str> {
    faces.split_inclusive('\n').collect()
}

/// A box one cube wide at cube coordinates `cell`.
fn cell(cell: [i32; 3]) -> String {
    let min = cell.map(|axis| f64::from(axis) * 64.0);
    plain(min, min.map(|axis| axis + 64.0))
}

fn volumes(text: &str) -> Vec<f64> {
    let document = parse(text);
    document
        .entities
        .iter()
        .flat_map(|entity| &entity.brushes)
        .map(|brush| Shape::from_brush(0, brush).expect("a solid").solid.volume)
        .collect()
}

/// The +y texture axis line of [`cuboid`], and the same shifted 16 texels.
const SIDE_AXES: &str = "[ -1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1";
const SHIFTED_SIDE_AXES: &str = "[ -1 0 0 16 ] [ 0 0 -1 0 ] 0 1 1";

// --- The rule: boxes ---

#[test]
fn two_abutting_boxes_become_one_built_from_their_own_lines() {
    let (a, b) = (cell([0, 0, 0]), cell([1, 0, 0]));
    let far = cell([9, 9, 9]);
    let result = merged(
        &map(&[worldspawn(&[a.clone(), b.clone(), far.clone()])]),
        false,
    );

    // The first brush keeps its place and lines, loses its abutting face
    // and gains the one face of the second on a plane it lacked. The third
    // brush's comment is renumbered as TrenchBroom would.
    let joined = format!("{}{}", lines(&a)[..5].concat(), lines(&b)[5]);
    assert_eq!(result.text, map(&[worldspawn(&[joined, far])]));
    assert_eq!(result.report.brushes_before, 3);
    assert_eq!(result.report.brushes_after, 2);
    assert_eq!(result.report.merged.get("worldspawn"), Some(&1));
    assert!((volumes(&result.text)[0] - 2.0 * 64.0 * 64.0 * 64.0).abs() < 1e-6);
}

#[test]
fn merging_runs_to_a_fixpoint() {
    let row: Vec<String> = (0..4).map(|x| cell([x, 0, 0])).collect();
    assert_eq!(world_merge(&row), 1);

    // A 2x2 slab needs a second round: rows first, then the two rows.
    let slab = [
        cell([0, 0, 0]),
        cell([1, 0, 0]),
        cell([0, 1, 0]),
        cell([1, 1, 0]),
    ];
    assert_eq!(world_merge(&slab), 1);

    let mut block = Vec::new();
    for z in 0..3 {
        for y in 0..3 {
            for x in 0..3 {
                block.push(cell([x, y, z]));
            }
        }
    }
    assert_eq!(world_merge(&block), 1);
}

#[test]
fn file_order_does_not_have_to_follow_space() {
    let row = [
        cell([2, 0, 0]),
        cell([0, 0, 0]),
        cell([3, 0, 0]),
        cell([1, 0, 0]),
    ];
    assert_eq!(world_merge(&row), 1);
}

#[test]
fn a_shared_plane_must_draw_the_same_on_both_brushes() {
    let a = cell([0, 0, 0]);
    let min = [64.0, 0.0, 0.0];
    let max = [128.0, 64.0, 64.0];

    let other_texture = cuboid(min, max, ["wall", "wall", "wall", "wall", "trim", "wall"]);
    assert_eq!(world_merge(&[a.clone(), other_texture]), 2);

    let other_case = cuboid(min, max, ["wall", "wall", "wall", "wall", "Wall", "wall"]);
    assert_eq!(world_merge(&[a.clone(), other_case]), 2);

    let shifted = plain(min, max).replace(SIDE_AXES, SHIFTED_SIDE_AXES);
    assert_eq!(world_merge(&[a.clone(), shifted]), 2);

    let extra_field = plain(min, max).replace(SIDE_AXES, &format!("{SIDE_AXES} 0 1 0"));
    assert_eq!(world_merge(&[a.clone(), extra_field]), 2);

    // Same value, different spelling: still the same surface.
    let respelled = plain(min, max).replace(SIDE_AXES, "[ -1.0 0 -0 0 ] [ 0 0 -1 0 ] 0.0 1 1e0");
    assert_eq!(world_merge(&[a, respelled]), 1);
}

#[test]
fn the_abutting_faces_and_unshared_ends_may_differ() {
    // Only the hidden pair and the two far ends carry other textures.
    let a = cuboid(
        [0.0; 3],
        CUBE,
        ["end_a", "wall", "wall", "wall", "wall", "hidden_a"],
    );
    let b = cuboid(
        [64.0, 0.0, 0.0],
        [128.0, 64.0, 64.0],
        ["hidden_b", "wall", "wall", "wall", "wall", "end_b"],
    );
    let result = merged(&map(&[worldspawn(&[a, b])]), false);
    assert_eq!(result.report.brushes_after, 1);
    assert!(result.text.contains("end_a") && result.text.contains("end_b"));
    assert!(!result.text.contains("hidden"));
}

#[test]
fn boxes_whose_union_is_not_one_box_stay_apart() {
    let a = cell([0, 0, 0]);
    let apart = |min: [f64; 3], max: [f64; 3]| world_merge(&[a.clone(), plain(min, max)]);

    assert_eq!(apart([64.0, 0.0, 0.0], [128.0, 64.0, 96.0]), 2, "taller");
    assert_eq!(apart([64.0, 16.0, 0.0], [128.0, 48.0, 64.0]), 2, "narrower");
    assert_eq!(apart([64.0, 32.0, 0.0], [128.0, 96.0, 64.0]), 2, "offset");
    assert_eq!(apart([65.0, 0.0, 0.0], [128.0, 64.0, 64.0]), 2, "a gap");
    assert_eq!(
        apart([32.0, 0.0, 0.0], [128.0, 64.0, 64.0]),
        2,
        "overlapping"
    );
    assert_eq!(
        apart([64.0, 64.0, 0.0], [128.0, 128.0, 64.0]),
        2,
        "edge to edge"
    );
    assert_eq!(
        apart([64.00001, 0.0, 0.0], [128.0, 64.0, 64.0]),
        1,
        "within tolerance"
    );
    assert_eq!(
        apart([64.001, 0.0, 0.0], [128.0, 64.0, 64.0]),
        2,
        "beyond tolerance"
    );
}

#[test]
fn standard_format_boxes_merge_too() {
    let standard = |faces: String| -> String {
        lines(&faces)
            .iter()
            .map(|line| format!("{} wall 0 0 0 1 1\n", line.split(" wall ").next().unwrap()))
            .collect()
    };
    let result = merged(
        &map(&[worldspawn(&[
            standard(cell([0, 0, 0])),
            standard(cell([0, 0, 1])),
        ])]),
        false,
    );
    assert_eq!(result.report.brushes_after, 1);
    assert!(!result.text.contains('['));
}

// --- The rule: Standard-format projection axes ---

/// A triangular prism cut along `x = y`, its two halves sharing the long
/// side `x + y = 64`. `long_sides` are that side's face line on each half;
/// `surface` follows every face's points.
fn split_prism(long_sides: [&str; 2], surface: &str) -> [String; 2] {
    let face = |normal: [f64; 3], on: [f64; 3]| {
        let line = planes_brush(&[(normal, on)], "wall");
        format!("{} wall {surface}\n", line.split(" wall ").next().unwrap())
    };
    let ends = format!(
        "{}{}",
        face([0.0, 0.0, -1.0], [0.0; 3]),
        face([0.0, 0.0, 1.0], [0.0, 0.0, 64.0])
    );
    [
        format!(
            "{}{}{} wall {surface}\n{ends}",
            face([0.0, -1.0, 0.0], [0.0; 3]),
            face([-1.0, 1.0, 0.0], [0.0; 3]),
            long_sides[0]
        ),
        format!(
            "{}{}{} wall {surface}\n{ends}",
            face([-1.0, 0.0, 0.0], [0.0; 3]),
            face([1.0, -1.0, 0.0], [0.0; 3]),
            long_sides[1]
        ),
    ]
}

/// One plane within tolerance, leaning a millionth to either side of 45
/// degrees: the compiler projects the first along x and the second along y.
const LEANING_LONG_SIDES: [&str; 2] = [
    "( 32 32 0 ) ( 1000096 -1000033 0 ) ( 32 32 1 )",
    "( 32 32 0 ) ( 1000097 -1000032 0 ) ( 32 32 1 )",
];
const STANDARD: &str = "0 0 0 1 1";
const VALVE: &str = "[ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1";

#[test]
fn standard_faces_that_project_along_different_axes_are_not_one_surface() {
    let halves = split_prism(LEANING_LONG_SIDES, STANDARD);
    assert_eq!(world_merge(&halves), 2);

    // Valve 220 states its axes on the line, so the same halves merge.
    let halves = split_prism(LEANING_LONG_SIDES, VALVE);
    assert_eq!(world_merge(&halves), 1);
}

#[test]
fn a_standard_face_too_near_a_projection_tie_is_not_merged() {
    // Exactly 45 degrees on both halves. The compiler picks the axis from
    // its own single-precision normal, which this tool does not reproduce.
    let exact = "( 32 32 0 ) ( 64 0 0 ) ( 32 32 1 )";
    assert_eq!(world_merge(&split_prism([exact; 2], STANDARD)), 2);
    assert_eq!(world_merge(&split_prism([exact; 2], VALVE)), 1);

    // A long side that plainly leans one way projects one way.
    let leaning = [
        "( 40 24 0 ) ( 80 0 0 ) ( 40 24 1 )",
        "( 40 24 0 ) ( 80 0 0 ) ( 40 24 1 )",
    ];
    assert_eq!(world_merge(&split_prism(leaning, STANDARD)), 1);
}

// --- The rule: brushes that are not boxes ---

/// A box written the way [`planes_brush`] writes every brush, so its faces
/// draw like a wedge's where the two share a plane.
fn plane_box(min: [f64; 3], max: [f64; 3]) -> String {
    planes_brush(
        &[
            ([-1.0, 0.0, 0.0], min),
            ([0.0, -1.0, 0.0], min),
            ([0.0, 0.0, -1.0], min),
            ([0.0, 0.0, 1.0], max),
            ([0.0, 1.0, 0.0], max),
            ([1.0, 0.0, 0.0], max),
        ],
        "wall",
    )
}

/// A cube cut along its diagonal: the half with `y <= x`, then the other.
fn wedges() -> [String; 2] {
    let floor = ([0.0, 0.0, -1.0], [0.0, 0.0, 0.0]);
    let roof = ([0.0, 0.0, 1.0], [0.0, 0.0, 64.0]);
    [
        planes_brush(
            &[
                ([0.0, -1.0, 0.0], [0.0, 0.0, 0.0]),
                ([1.0, 0.0, 0.0], [64.0, 0.0, 0.0]),
                ([-1.0, 1.0, 0.0], [0.0, 0.0, 0.0]),
                floor,
                roof,
            ],
            "wall",
        ),
        planes_brush(
            &[
                ([-1.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
                ([0.0, 1.0, 0.0], [0.0, 64.0, 0.0]),
                ([1.0, -1.0, 0.0], [0.0, 0.0, 0.0]),
                floor,
                roof,
            ],
            "wall",
        ),
    ]
}

#[test]
fn two_wedges_on_a_diagonal_become_the_box_they_were_cut_from() {
    let [low, high] = wedges();
    let result = merged(&map(&[worldspawn(&[low, high])]), false);
    assert_eq!(result.report.brushes_after, 1);
    assert_eq!(parse(&result.text).entities[0].brushes[0].faces.len(), 6);
    let volume = volumes(&result.text)[0];
    assert!((volume - 64.0 * 64.0 * 64.0).abs() < 1e-6, "{volume}");
}

#[test]
fn a_wedge_and_a_box_become_a_trapezoid_prism() {
    let [low, _] = wedges();
    let beside = plane_box([64.0, 0.0, 0.0], [128.0, 64.0, 64.0]);
    let result = merged(&map(&[worldspawn(&[low, beside])]), false);
    assert_eq!(result.report.brushes_after, 1);
    assert_eq!(parse(&result.text).entities[0].brushes[0].faces.len(), 6);
    let volume = volumes(&result.text)[0];
    assert!((volume - 1.5 * 64.0 * 64.0 * 64.0).abs() < 1e-6, "{volume}");
}

#[test]
fn a_ramp_cut_across_its_width_merges_back() {
    let ramp = |from: f64, to: f64| {
        planes_brush(
            &[
                ([0.0, 0.0, -1.0], [0.0, 0.0, 0.0]),
                ([-1.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
                ([0.0, -1.0, 0.0], [0.0, from, 0.0]),
                ([0.0, 1.0, 0.0], [0.0, to, 0.0]),
                ([1.0, 0.0, 2.0], [64.0, 0.0, 0.0]),
            ],
            "wall",
        )
    };
    assert_eq!(world_merge(&[ramp(0.0, 8.0), ramp(8.0, 16.0)]), 1);
    assert_eq!(
        world_merge(&[ramp(0.0, 8.0), ramp(8.0, 16.0), ramp(16.0, 40.0)]),
        1
    );
}

#[test]
fn a_union_with_a_dent_is_not_merged() {
    // The wedge sits on a box twice its width: the faces share a plane back
    // to back, but the union has a reflex corner where the slope lands.
    let wedge = planes_brush(
        &[
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            ([0.0, -1.0, 0.0], [0.0, 0.0, 0.0]),
            ([1.0, 1.0, 0.0], [64.0, 0.0, 0.0]),
            ([0.0, 0.0, -1.0], [0.0, 0.0, 0.0]),
            ([0.0, 0.0, 1.0], [0.0, 0.0, 64.0]),
        ],
        "wall",
    );
    let wide = plane_box([0.0, -64.0, 0.0], [128.0, 0.0, 64.0]);
    assert_eq!(world_merge(&[wedge.clone(), wide]), 2);

    // The same wedge on a box exactly as wide leaves no dent.
    let fitted = plane_box([0.0, -64.0, 0.0], [64.0, 0.0, 64.0]);
    assert_eq!(world_merge(&[wedge, fitted]), 1);
}

#[test]
fn a_brush_that_is_not_a_closed_solid_is_left_alone_and_counted() {
    let open: String = lines(&cell([1, 0, 0]))[..5].concat();
    let result = merged(&map(&[worldspawn(&[cell([0, 0, 0]), open])]), false);
    assert_eq!(result.report.brushes_after, 2);
    assert_eq!(result.report.not_solid, 1);
}

// --- Scope ---

#[test]
fn brushes_never_merge_across_entities_or_inside_other_brush_entities() {
    let group = |number: usize, class: &str, cells: &[[i32; 3]]| {
        let brushes: Vec<String> = cells.iter().map(|&at| cell(at)).collect();
        entity(number, &[("classname", class)], &brushes)
    };
    let text = map(&[
        worldspawn(&[cell([0, 0, 0])]),
        // Touches the worldspawn brush, and holds a pair of its own.
        group(1, "func_group", &[[1, 0, 0], [2, 0, 0]]),
        group(2, "trigger_volume", &[[0, 4, 0], [1, 4, 0]]),
        group(3, "fluid_volume", &[[0, 6, 0], [1, 6, 0]]),
        group(4, "kinematic_mover", &[[0, 8, 0], [1, 8, 0]]),
    ]);
    let result = merged(&text, true);

    let after: Vec<usize> = parse(&result.text)
        .entities
        .iter()
        .map(|entity| entity.brushes.len())
        .collect();
    assert_eq!(after, [1, 1, 2, 2, 2]);
    assert_eq!(result.report.merged.len(), 1);
    assert_eq!(result.report.merged.get("func_group"), Some(&1));
    // Everything from the first untouched entity on is the same bytes.
    let tail = &text[text.find("// entity 2").unwrap()..];
    assert!(result.text.ends_with(tail));
}

// --- Linked groups ---

/// A quarter turn about the vertical, then a move: how a second instance
/// of a linked group sits.
fn turned(point: DVec3) -> DVec3 {
    DVec3::new(512.0 - point.y, 256.0 + point.x, point.z + 32.0)
}

fn linked_group(number: usize, id: &str, brushes: &[String]) -> String {
    let tb_id = number.to_string();
    entity(
        number,
        &[
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "pillar"),
            ("_tb_id", &tb_id),
            ("_tb_linked_group_id", id),
        ],
        brushes,
    )
}

fn pair(place: impl Fn(DVec3) -> DVec3 + Copy) -> Vec<String> {
    vec![
        placed_cuboid([0.0; 3], CUBE, ["wall"; 6], place),
        placed_cuboid([64.0, 0.0, 0.0], [128.0, 64.0, 64.0], ["wall"; 6], place),
    ]
}

fn two_instances() -> String {
    map(&[
        worldspawn(&[]),
        linked_group(1, "link-a", &pair(|point| point)),
        linked_group(2, "link-a", &pair(turned)),
    ])
}

#[test]
fn linked_groups_are_skipped_and_counted_by_default() {
    let text = two_instances();
    let result = merged(&text, false);

    assert_eq!(result.text, text);
    assert_eq!(result.report.brushes_after, 4);
    assert!(result.report.merged.is_empty());
    let linked = &result.report.linked;
    assert!(!linked.requested);
    assert_eq!(
        (linked.link_ids, linked.brushes, linked.mergeable),
        (1, 4, 2)
    );
    assert_eq!(linked.irregular_brushes, 0);
}

#[test]
fn the_opt_in_merges_every_instance_of_a_link_alike() {
    let result = merged(&two_instances(), true);
    let document = parse(&result.text);

    assert_eq!(result.report.brushes_after, 2);
    assert_eq!(result.report.merged.get("func_group"), Some(&2));
    assert_eq!(result.report.linked.mergeable, 2);
    for group in &document.entities[1..] {
        assert_eq!(group.brushes.len(), 1);
        assert_eq!(group.brushes[0].faces.len(), 6);
        assert_eq!(group.property("_tb_linked_group_id"), Some("link-a"));
    }
    // Both instances took the same faces in the same order.
    let own = |entity: usize| -> Vec<DVec3> {
        document.entities[entity].brushes[0]
            .faces
            .iter()
            .map(|face| face.points[0])
            .collect()
    };
    let expected: Vec<DVec3> = own(1).into_iter().map(turned).collect();
    assert_eq!(own(2), expected);
}

#[test]
fn a_merge_one_instance_cannot_make_is_made_in_none() {
    // The second instance's side face is shifted on one brush: its two
    // brushes no longer draw alike there, so neither instance merges.
    let mut shifted = pair(turned);
    shifted[1] = shifted[1].replace(SIDE_AXES, SHIFTED_SIDE_AXES);
    let text = map(&[
        worldspawn(&[]),
        linked_group(1, "link-a", &pair(|point| point)),
        linked_group(2, "link-a", &shifted),
    ]);
    let result = merged(&text, true);
    assert_eq!(result.text, text);
    assert_eq!(result.report.linked.mergeable, 0);
    assert_eq!(result.report.linked.brushes, 4);
}

#[test]
fn instances_that_are_not_copies_of_each_other_are_left_alone() {
    // The first brush is textured apart, so no turn of the pair onto
    // itself swaps its two brushes.
    let marked = |place: fn(DVec3) -> DVec3| {
        let mut brushes = pair(place);
        brushes[0] = brushes[0].replace("wall", "trim");
        brushes
    };
    let unchanged = |second: Vec<String>| {
        let text = map(&[
            worldspawn(&[]),
            linked_group(1, "link-a", &marked(|point| point)),
            linked_group(2, "link-a", &second),
        ]);
        let result = merged(&text, true);
        assert_eq!(result.text, text);
        assert_eq!(result.report.linked.link_ids, 0);
        result.report.linked.irregular_brushes
    };

    let mut extra = marked(turned);
    extra.push(cell([9, 9, 9]));
    assert_eq!(unchanged(extra), 5, "another brush");

    let mut moved = marked(turned);
    moved[1] = placed_cuboid(
        [64.0, 0.0, 0.0],
        [128.0, 64.0, 64.0],
        ["wall"; 6],
        |point| turned(point) + DVec3::Z,
    );
    assert_eq!(unchanged(moved), 4, "one brush moved");

    let mut retextured = marked(turned);
    retextured[1] = retextured[1].replace("wall", "trim");
    assert_eq!(unchanged(retextured), 4, "another texture");

    let reordered: Vec<String> = marked(turned).into_iter().rev().collect();
    assert_eq!(unchanged(reordered), 4, "brushes in another order");
}

#[test]
fn an_instance_may_list_its_faces_in_another_order() {
    // A generator wrote the turned copy with each brush's faces in another
    // order. TrenchBroom never does, but it compares brushes, not order.
    let shuffled: Vec<String> = pair(turned)
        .iter()
        .map(|faces| {
            let lines = lines(faces);
            [&lines[2..], &lines[..2]].concat().concat()
        })
        .collect();
    let second = |placement: Option<&str>| {
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_id", "2"),
            ("_tb_linked_group_id", "link-a"),
        ];
        keys.extend(placement.map(|matrix| ("_tb_transformation", matrix)));
        map(&[
            worldspawn(&[]),
            linked_group(1, "link-a", &pair(|point| point)),
            entity(2, &keys, &shuffled),
        ])
    };

    // `turned`, row by row.
    let result = merged(&second(Some("0 -1 0 512 1 0 0 256 0 0 1 32 0 0 0 1")), true);
    assert_eq!(result.report.linked.irregular_brushes, 0);
    assert_eq!(result.report.brushes_after, 2);
    let volumes = volumes(&result.text);
    assert!((volumes[0] - volumes[1]).abs() < 1e-6, "{volumes:?}");
    // Still copies of each other, and nothing left to merge.
    let again = merged(&result.text, true);
    assert_eq!(again.text, result.text);
    assert_eq!(
        (again.report.linked.link_ids, again.report.linked.mergeable),
        (1, 0)
    );

    // The recorded placement is only a hint: with none, or a wrong one, the
    // motion is solved from the planes and the copy still proves out.
    for placement in [
        None,
        Some("1 0 0 512 0 1 0 256 0 0 1 32 0 0 0 1"),
        Some("bogus"),
    ] {
        let result = merged(&second(placement), true);
        assert_eq!(result.report.linked.irregular_brushes, 0);
        assert_eq!(result.report.brushes_after, 2);
    }
}

#[test]
fn a_mirrored_instance_still_matches() {
    let mirrored = |point: DVec3| DVec3::new(-point.x, point.y, point.z);
    // A mirror turns each face inside out; the editor restores the winding
    // by swapping two points.
    let rewound = |faces: String| -> String {
        lines(&faces)
            .iter()
            .map(|line| {
                let parts: Vec<&str> = line.splitn(4, ") ").collect();
                format!("{}) {}) {}) {}", parts[0], parts[2], parts[1], parts[3])
            })
            .collect()
    };
    let second: Vec<String> = pair(mirrored).into_iter().map(rewound).collect();
    let text = map(&[
        worldspawn(&[]),
        linked_group(1, "link-a", &pair(|point| point)),
        linked_group(2, "link-a", &second),
    ]);
    let result = merged(&text, true);
    assert_eq!(result.report.linked.irregular_brushes, 0);
    assert_eq!(result.report.brushes_after, 2);
}

#[test]
fn nested_links_are_never_merged() {
    let tb = |number: usize, extra: &[(&str, &str)]| {
        let id = number.to_string();
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_id", id.as_str()),
        ];
        keys.extend_from_slice(extra);
        entity(number, &keys, &pair(|point| point))
    };
    let text = map(&[
        worldspawn(&[]),
        tb(1, &[("_tb_linked_group_id", "outer")]),
        tb(2, &[("_tb_group", "1"), ("_tb_linked_group_id", "inner")]),
        tb(3, &[("_tb_linked_group_id", "inner")]),
        tb(4, &[("_tb_linked_group_id", "outer")]),
    ]);
    let result = merged(&text, true);
    assert_eq!(result.text, text);
    assert_eq!(result.report.linked.irregular_brushes, 8);
}

/// TrenchBroom gives an inner group one link id in every copy of the outer,
/// and gives every other group an id of its own.
#[test]
fn inner_groups_merge_with_the_link_or_group_they_follow() {
    let tb = |number: usize, link: &str, parent: Option<&str>| {
        let id = number.to_string();
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_id", id.as_str()),
            ("_tb_linked_group_id", link),
        ];
        keys.extend(parent.map(|parent| ("_tb_group", parent)));
        entity(number, &keys, &pair(|point| point))
    };
    let text = map(&[
        worldspawn(&[]),
        tb(1, "outer", None),
        tb(2, "inner", Some("1")),
        tb(3, "outer", None),
        tb(4, "inner", Some("3")),
        tb(5, "hall", None),
        tb(6, "shelf", Some("5")),
    ]);
    let result = merged(&text, true);
    assert_eq!(result.report.linked.irregular_brushes, 0);
    assert_eq!(result.report.brushes_after, 6);
}

#[test]
fn a_linked_instance_under_an_unresolved_parent_keeps_its_whole_link_from_merging() {
    let tb = |number: usize, id: &str, extra: &[(&str, &str)], brushes: &[String]| {
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_id", id),
        ];
        keys.extend_from_slice(extra);
        entity(number, &keys, brushes)
    };
    let moved = |point: DVec3| point + DVec3::new(0.0, 512.0, 0.0);
    let text = map(&[
        worldspawn(&[]),
        // Two groups claim id 7, so the first instance's parent is anyone's
        // guess; the second instance must not merge without it.
        tb(1, "7", &[], &[]),
        tb(2, "7", &[], &[]),
        tb(
            3,
            "3",
            &[("_tb_group", "7"), ("_tb_linked_group_id", "a")],
            &pair(|point| point),
        ),
        tb(4, "4", &[("_tb_linked_group_id", "a")], &pair(moved)),
    ]);
    let result = merged(&text, true);
    assert_eq!(result.text, text);
    assert_eq!(result.report.linked.irregular_brushes, 4);
    assert_eq!(result.report.linked.link_ids, 0);
}

#[test]
fn a_copy_with_its_faces_in_another_order_still_verifies_after_the_merge() {
    // No recorded placement: the copy is proved from its planes alone. The
    // merge drops a different line of each instance's first brush, so the
    // faces no longer line up by position afterwards.
    let reordered = |faces: String, order: [usize; 6]| -> String {
        let lines = lines(&faces);
        order.iter().map(|&face| lines[face]).collect()
    };
    let instance = |place: fn(DVec3) -> DVec3, order: [usize; 6]| -> Vec<String> {
        let mut brushes = pair(place);
        brushes[0] = reordered(brushes[0].clone(), order);
        brushes
    };
    let text = map(&[
        worldspawn(&[]),
        // +x, -x, +y, -y, +z, -z
        linked_group(1, "link-a", &instance(|point| point, [5, 0, 4, 1, 3, 2])),
        // +x, -y, +y, -x, +z, -z
        linked_group(
            2,
            "link-a",
            &instance(
                |point| point + DVec3::new(0.0, 512.0, 0.0),
                [5, 1, 4, 0, 3, 2],
            ),
        ),
    ]);
    let result = merge(&parse(&text), true).expect("a valid linked merge verifies");
    assert_eq!(result.report.brushes_after, 2);
    assert_eq!(result.report.linked.mergeable, 2);
    let again = merged(&result.text, true);
    assert_eq!(again.text, result.text);
    assert_eq!(again.report.linked.link_ids, 1);
}

// --- Idempotence and determinism ---

fn mixed_map() -> String {
    let [low, high] = wedges();
    let mut world: Vec<String> = Vec::new();
    for z in 0..2 {
        for y in 0..3 {
            for x in 0..3 {
                // One cell is textured apart, so the block cannot collapse
                // to a single brush.
                if (x, y, z) == (1, 1, 0) {
                    world.push(cell([x + 4, y, z]).replace("wall", "trim"));
                } else {
                    world.push(cell([x + 4, y, z]).replace("( 256 ", "( 256.0 "));
                }
            }
        }
    }
    world.push(low);
    world.push(high);
    map(&[
        worldspawn(&world),
        entity(
            1,
            &[("classname", "func_group")],
            &[cell([0, 8, 0]), cell([0, 9, 0]), cell([0, 10, 0])],
        ),
        linked_group(2, "link-a", &pair(|point| point)),
        linked_group(3, "link-a", &pair(turned)),
        entity(4, &[("classname", "light"), ("origin", "0 0 128")], &[]),
    ])
}

#[test]
fn a_second_run_changes_nothing() {
    for linked_groups in [false, true] {
        let first = merged(&mixed_map(), linked_groups);
        assert!(first.report.merged_away() > 0);
        let second = merged(&first.text, linked_groups);
        assert_eq!(second.text, first.text);
        assert_eq!(second.report.merged_away(), 0);
        assert!(second.report.merged.is_empty());
    }
}

#[test]
fn the_same_map_always_merges_the_same_way() {
    let text = mixed_map();
    assert_eq!(merged(&text, true).text, merged(&text, true).text);
}

#[test]
fn total_volume_is_unchanged() {
    let text = mixed_map();
    let before: f64 = volumes(&text).iter().sum();
    let after: f64 = volumes(&merged(&text, true).text).iter().sum();
    assert!((before - after).abs() < 1e-6, "{before} vs {after}");
}

// --- Verification ---

#[test]
fn a_corrupted_rewrite_of_one_brush_in_a_large_entity_is_caught() {
    // One mergeable pair among thousands of brushes that stay apart: a
    // tolerance scaled to the entity would hide a brush-sized error.
    let mut brushes = vec![cell([0, 0, 0]), cell([1, 0, 0])];
    for index in 0..3000 {
        brushes.push(cell([2 * (index % 60), 2 + 2 * (index / 60), 0]));
    }
    let text = map(&[worldspawn(&brushes)]);
    let document = parse(&text);
    let good = merged(&text, false).text;

    // The face the merged brush gained, pulled in by one unit.
    let gained = lines(&brushes[1])[5];
    assert_eq!(good.matches(gained).count(), 1);
    let corrupt = good.replace(gained, &gained.replace("( 128 ", "( 127 "));

    let plan = super::Plan::of(&document, false);
    assert_eq!(super::verify::verify(&document, &plan, &good), Ok(3001));
    let error = super::verify::verify(&document, &plan, &corrupt).expect_err("caught");
    assert_eq!(
        error,
        "internal error: the merged map has a brush that has an unplanned volume \
         (entity 0, brush 0)"
    );

    // A kept line retextured: the solid is right and the surface is not.
    let kept = lines(&brushes[0])[1];
    assert_eq!(good.matches(kept).count(), 1);
    let corrupt = good.replace(kept, &kept.replace("wall", "trim"));
    let error = super::verify::verify(&document, &plan, &corrupt).expect_err("caught");
    assert!(
        error.contains("a face line that is not the planned one"),
        "{error}"
    );

    // A brush the plan leaves alone, changed.
    let bystander = lines(&brushes[2])[0];
    assert_eq!(good.matches(bystander).count(), 1);
    let corrupt = good.replace(bystander, &bystander.replace("wall", "trim"));
    let error = super::verify::verify(&document, &plan, &corrupt).expect_err("caught");
    assert!(error.contains("is not the bytes it was"), "{error}");
}

// --- Byte preservation ---

#[test]
fn an_unmergeable_map_comes_back_byte_identical() {
    let text = "// by hand\r\n{\r\n\t\"classname\" \"worldspawn\"\r\n\r\n\t\"wad\" \"\"\r\n}\r\n";
    assert_eq!(merged(text, true).text, text);

    let apart = map(&[worldspawn(&[cell([0, 0, 0]), cell([2, 0, 0])])]);
    assert_eq!(merged(&apart, true).text, apart);
}

#[test]
fn only_the_merged_brushes_change_and_every_other_byte_survives() {
    let (a, b, far) = (cell([0, 0, 0]), cell([1, 0, 0]), cell([9, 9, 9]));
    // Odd but legal spellings, indentation and a comment between faces.
    let a_lines: Vec<String> = lines(&a)
        .iter()
        .map(|line| format!("\t{}", line.replace("( 0 0 0 )", "( 0.0 -0 0e0 )")))
        .collect();
    let a_text = format!(
        "{}  // keep this note\n{}",
        a_lines[..2].concat(),
        a_lines[2..].concat()
    );
    let b_text: String = lines(&b).iter().map(|line| format!("    {line}")).collect();

    let before_brushes = "// Game: Generic\n// Format: Valve\n// written by hand\n\n// entity 0\n{\n\
                          \"mapversion\" \"220\"\n\"classname\" \"worldspawn\"\n\"_zeta\" \"1.50\"\n\"_alpha\" \"x\"\n";
    let tail = format!(
        "}}\n// entity 1\n{{\n\"classname\" \"trigger_volume\"\n// brush 0\n{{\n{a}}}\n// brush 1\n{{\n{b}}}\n}}\n\
         // entity 2\n{{\n\"origin\" \"1 2 3\"\n\"classname\" \"light\"\n}}\n\n// trailing note"
    );
    let text = format!(
        "{before_brushes}// brush 0\n{{\n{a_text}}}\n// brush 1\n{{\n{b_text}}}\n// brush 2\n{{\n{far}}}\n{tail}"
    );
    let expected_brush = format!(
        "{}  // keep this note\n{}    {}",
        a_lines[..2].concat(),
        a_lines[2..5].concat(),
        lines(&b)[5]
    );
    let expected = format!(
        "{before_brushes}// brush 0\n{{\n{expected_brush}}}\n// brush 1\n{{\n{far}}}\n{tail}"
    );

    for ending in ["\n", "\r\n"] {
        let text = text.replace('\n', ending);
        let result = merged(&text, false);
        assert_eq!(result.text, expected.replace('\n', ending));
        assert_eq!(result.report.brushes_before, 5);
        assert_eq!(result.report.brushes_after, 4);
    }
}

#[test]
fn brush_comments_that_are_not_trenchbrooms_sequence_are_not_renumbered() {
    let brushes = [cell([0, 0, 0]), cell([1, 0, 0]), cell([9, 9, 9])];
    let write = |labels: [&str; 3]| -> String {
        let mut text = String::from("{\n\"classname\" \"worldspawn\"\n");
        for (label, faces) in labels.iter().zip(&brushes) {
            text.push_str(&format!("{label}{{\n{faces}}}\n"));
        }
        text + "}\n"
    };

    let odd = merged(
        &write(["// brush 5\n", "// brush 9\n", "// brush 3\n"]),
        false,
    )
    .text;
    assert!(odd.contains("// brush 5\n") && odd.contains("// brush 3\n"));
    assert!(
        !odd.contains("// brush 9"),
        "the removed brush takes its comment along"
    );

    let bare = merged(&write(["", "", ""]), false).text;
    assert!(!bare.contains("//"));
    assert_eq!(parse(&bare).brush_count(), 2);

    let named = merged(
        &write(["// floor\n", "// floor, east\n", "// brush 2\n"]),
        false,
    )
    .text;
    assert!(named.contains("// floor\n") && named.contains("// brush 2\n"));
    assert!(
        named.contains("// floor, east\n"),
        "a hand comment is never deleted"
    );
}

#[test]
fn a_renumbered_brush_comment_drops_its_leading_zeros_as_trenchbroom_writes_it() {
    let brushes = [cell([0, 0, 0]), cell([1, 0, 0]), cell([9, 9, 9])];
    let mut text = String::from("{\n\"classname\" \"worldspawn\"\n");
    for (label, faces) in ["// brush 00\n", "// brush 01\n", "// brush 02\n"]
        .iter()
        .zip(&brushes)
    {
        text.push_str(&format!("{label}{{\n{faces}}}\n"));
    }
    text.push_str("}\n");
    let result = merged(&text, false).text;
    // The first keeps its number and so its zeros; the last takes number 1.
    assert!(result.contains("// brush 00\n"), "{result}");
    assert!(result.contains("// brush 1\n"), "{result}");
    assert!(!result.contains("// brush 01"), "{result}");
    assert!(!result.contains("// brush 02"), "{result}");
}

// --- The command ---

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn run(args: &[&str]) -> Result<i32, String> {
    crate::map::run(os(args))
}

fn write_map(directory: &Path, text: &str) -> String {
    let path = directory.join("level.map");
    std::fs::write(&path, text).expect("the fixture writes");
    path.to_str().expect("utf-8 path").to_string()
}

#[test]
fn check_writes_nothing_and_a_real_run_is_idempotent_on_disk() {
    let directory = tempfile::tempdir().expect("tempdir");
    let text = mixed_map();
    let path = write_map(directory.path(), &text);
    let read = || std::fs::read_to_string(&path).expect("the map reads");

    assert_eq!(run(&["merge-brushes", &path, "--check"]), Ok(1));
    assert_eq!(read(), text, "--check leaves the file alone");

    assert_eq!(run(&["merge-brushes", &path]), Ok(0));
    let once = read();
    assert_eq!(once, merged(&text, false).text);
    assert_ne!(once, text);

    assert_eq!(run(&["merge-brushes", &path, "--check", "--json"]), Ok(0));
    assert_eq!(run(&["merge-brushes", &path]), Ok(0));
    assert_eq!(read(), once, "a second run is a no-op");

    assert_eq!(run(&["merge-brushes", "--linked-groups", &path]), Ok(0));
    assert_eq!(read(), merged(&text, true).text);

    let left: Vec<_> = std::fs::read_dir(directory.path())
        .expect("the directory lists")
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    assert_eq!(left, ["level.map"], "no temporary file is left behind");
}

#[test]
fn bad_input_exits_two_and_touches_nothing() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = write_map(
        directory.path(),
        "{\n\"classname\" \"worldspawn\"\n{\npatchDef2\n}\n}\n",
    );
    let missing = directory.path().join("absent.map");

    assert_eq!(run(&[]), Ok(2));
    assert_eq!(run(&["weld"]), Ok(2));
    assert_eq!(run(&["merge-brushes"]), Ok(2));
    assert_eq!(run(&["merge-brushes", &path, "--force"]), Ok(2));
    assert_eq!(run(&["merge-brushes", &path, &path]), Ok(2));
    assert_eq!(run(&["merge-brushes", missing.to_str().unwrap()]), Ok(2));
    assert_eq!(
        run(&["merge-brushes", &path]),
        Ok(2),
        "not a map this tool edits"
    );
    assert_eq!(run(&["--help"]), Ok(0));
}

#[test]
fn a_file_changed_since_it_was_read_is_not_overwritten() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = write_map(directory.path(), &mixed_map());
    let opened = save::open(Path::new(&path)).expect("the map opens");

    std::fs::write(&path, "someone else saved").expect("the rewrite lands");
    let refusal = opened
        .replace_with("merged")
        .expect_err("the save is refused");
    assert!(refusal.contains("changed on disk"), "{refusal}");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "someone else saved"
    );
}

#[cfg(unix)]
#[test]
fn a_save_keeps_the_files_mode_and_a_symlink_stays_a_link() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().expect("tempdir");
    let path = write_map(directory.path(), &mixed_map());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).expect("chmod");
    let link = directory.path().join("link.map");
    std::os::unix::fs::symlink(&path, &link).expect("symlink");

    assert_eq!(run(&["merge-brushes", link.to_str().unwrap()]), Ok(0));
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o640);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        merged(&mixed_map(), false).text
    );
}

// --- The report ---

#[test]
fn the_report_reads_the_same_for_people_and_agents() {
    let text = map(&[
        worldspawn(&[cell([0, 0, 0]), cell([1, 0, 0]), cell([2, 0, 0])]),
        linked_group(1, "link-a", &pair(|point| point)),
        linked_group(2, "link-a", &pair(turned)),
    ]);
    let report = merged(&text, false).report;
    assert_eq!(
        report.text("level.map", true),
        "level.map: 7 brushes -> 5 (2 would merge away)\n  worldspawn: 2\n  \
         linked groups: skipped 4 brushes under 1 link id; --linked-groups would merge away 2\n"
    );
    assert_eq!(
        report.json("a \"b\".map", false, &["warning: \"x\"".to_string()]),
        "{\"file\":\"a \\\"b\\\".map\",\"written\":false,\"brushes_before\":7,\"brushes_after\":5,\
         \"merged\":{\"worldspawn\":2},\"linked_groups\":{\"requested\":false,\"link_ids\":1,\
         \"brushes\":4,\"mergeable\":2,\"irregular_brushes\":0},\"not_solid\":0,\
         \"warnings\":[\"warning: \\\"x\\\"\"]}\n"
    );

    let report = merged(&text, true).report;
    assert_eq!(
        report.text("level.map", false),
        "level.map: 7 brushes -> 3 (4 merged away)\n  func_group: 2\n  worldspawn: 2\n  \
         linked groups: 2 of 4 brushes under 1 link id merged away, every instance alike\n"
    );
}

#[test]
fn the_report_counts_one_brush_as_one_brush() {
    let open: String = lines(&cell([5, 0, 0]))[..5].concat();
    let text = map(&[worldspawn(&[cell([0, 0, 0]), cell([1, 0, 0]), open])]);
    assert_eq!(
        merged(&text, false).report.text("level.map", false),
        "level.map: 3 brushes -> 2 (1 merged away)\n  worldspawn: 1\n  \
         1 brush left alone: not a closed convex solid\n"
    );

    let text = map(&[
        worldspawn(&[]),
        linked_group(1, "link-a", &[cell([0, 0, 0])]),
        linked_group(2, "link-b", &[cell([0, 4, 0])]),
    ]);
    assert_eq!(
        merged(&text, false).report.text("level.map", true),
        "level.map: 2 brushes -> 2 (0 would merge away)\n  \
         linked groups: skipped 2 brushes under 2 link ids; --linked-groups would merge away 0\n"
    );
    let text = map(&[worldspawn(&[]), linked_group(1, "link-a", &[cell([0; 3])])]);
    assert_eq!(
        merged(&text, true).report.text("level.map", false),
        "level.map: 1 brush -> 1 (0 merged away)\n  \
         linked groups: 0 of 1 brush under 1 link id merged away, every instance alike\n"
    );
}

#[test]
fn brushes_out_of_this_runs_reach_are_not_counted_as_not_solid() {
    let open: String = lines(&cell([0, 0, 0]))[..5].concat();
    let text = map(&[
        worldspawn(&[]),
        linked_group(1, "link-a", std::slice::from_ref(&open)),
        entity(2, &[("classname", "trigger_volume")], &[open]),
    ]);
    // Without the flag a linked group is skipped whole, solid or not.
    assert_eq!(merged(&text, false).report.not_solid, 0);
    assert_eq!(merged(&text, true).report.not_solid, 1);
}

#[test]
fn the_report_says_why_unresolved_groups_were_left_alone() {
    let looped = |number: usize, id: &str, parent: &str| {
        entity(
            number,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_id", id),
                ("_tb_group", parent),
            ],
            &[cell([0, 0, 0]), cell([1, 0, 0])],
        )
    };
    // Two unlinked groups that each claim the other as parent.
    let text = map(&[worldspawn(&[]), looped(1, "1", "2"), looped(2, "2", "1")]);
    let result = merged(&text, false);
    assert_eq!(result.text, text);
    assert_eq!(
        result.report.text("level.map", false),
        "level.map: 4 brushes -> 4 (0 merged away)\n  \
         4 brushes left alone: in linked groups whose copies differ or nest, or in groups \
         the file does not resolve (duplicate group id, parent loop); `unlink` a copy that \
         differs, or an inner group that nests, to free the rest\n"
    );
}

// --- Recorded splice-path output ---

fn dev_maps() -> Vec<std::path::PathBuf> {
    let root = std::path::PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"),
    )
    .join("../../content/dev/maps");
    let mut maps = Vec::new();
    let mut pending = vec![root];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("dev maps are readable") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name != "autosave") {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|extension| extension == "map") {
                maps.push(path);
            }
        }
    }
    maps.sort();
    maps
}

/// Every dev map, merged with and without linked groups, writes the bytes
/// the splice path wrote; `merge` itself checks each test's own maps.
#[test]
fn merge_matches_recorded_splice_output_on_every_dev_map() {
    let maps = dev_maps();
    assert!(maps.len() > 50, "found only {} dev maps", maps.len());
    let recording = std::env::var_os("POSTRETRO_MERGE_GOLDEN_RECORD").is_some();
    assert!(
        recording || super::golden::recorded_cases() >= 2 * maps.len(),
        "the record holds fewer cases than the dev maps alone"
    );
    for path in maps {
        let text = std::fs::read_to_string(&path).expect("a dev map reads");
        for linked_groups in [false, true] {
            let _ = merge(&parse(&text), linked_groups);
        }
    }
}
