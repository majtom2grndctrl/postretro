use std::collections::HashSet;

use glam::DVec3;

use super::convex::{convex_contains, convex_overlaps, convex_subtract, polygon_area};
use super::planes::planes_match_oriented;
use super::*;
use crate::map_data::{BrushPlane, BrushSide, Face, TextureProjection};
use crate::partition::InteriorPockets;
use crate::partition::brush_bsp::build_bsp_from_brushes;

fn tex_projection() -> TextureProjection {
    TextureProjection::default()
}

/// Canonical test fixture — BSP-builder tests' `box_brush` leaves `sides` empty.
fn box_brush_with_sides(min: DVec3, max: DVec3, texture: &str) -> BrushVolume {
    box_brush_with_sides_per_face(
        min,
        max,
        [texture, texture, texture, texture, texture, texture],
    )
}

pub(super) fn box_brush_with_sides_per_face(
    min: DVec3,
    max: DVec3,
    textures: [&str; 6],
) -> BrushVolume {
    // Winding chosen so the polygon normal matches the outward face normal (right-hand rule).
    let sides = vec![
        // +X
        BrushSide {
            vertices: vec![
                DVec3::new(max.x, min.y, min.z),
                DVec3::new(max.x, min.y, max.z),
                DVec3::new(max.x, max.y, max.z),
                DVec3::new(max.x, max.y, min.z),
            ],
            normal: DVec3::X,
            distance: max.x,
            texture: textures[0].to_string(),
            tex_projection: tex_projection(),
        },
        // -X
        BrushSide {
            vertices: vec![
                DVec3::new(min.x, min.y, min.z),
                DVec3::new(min.x, max.y, min.z),
                DVec3::new(min.x, max.y, max.z),
                DVec3::new(min.x, min.y, max.z),
            ],
            normal: DVec3::NEG_X,
            distance: -min.x,
            texture: textures[1].to_string(),
            tex_projection: tex_projection(),
        },
        // +Y
        BrushSide {
            vertices: vec![
                DVec3::new(min.x, max.y, min.z),
                DVec3::new(max.x, max.y, min.z),
                DVec3::new(max.x, max.y, max.z),
                DVec3::new(min.x, max.y, max.z),
            ],
            normal: DVec3::Y,
            distance: max.y,
            texture: textures[2].to_string(),
            tex_projection: tex_projection(),
        },
        // -Y
        BrushSide {
            vertices: vec![
                DVec3::new(min.x, min.y, min.z),
                DVec3::new(min.x, min.y, max.z),
                DVec3::new(max.x, min.y, max.z),
                DVec3::new(max.x, min.y, min.z),
            ],
            normal: DVec3::NEG_Y,
            distance: -min.y,
            texture: textures[3].to_string(),
            tex_projection: tex_projection(),
        },
        // +Z
        BrushSide {
            vertices: vec![
                DVec3::new(min.x, min.y, max.z),
                DVec3::new(max.x, min.y, max.z),
                DVec3::new(max.x, max.y, max.z),
                DVec3::new(min.x, max.y, max.z),
            ],
            normal: DVec3::Z,
            distance: max.z,
            texture: textures[4].to_string(),
            tex_projection: tex_projection(),
        },
        // -Z
        BrushSide {
            vertices: vec![
                DVec3::new(min.x, min.y, min.z),
                DVec3::new(max.x, min.y, min.z),
                DVec3::new(max.x, max.y, min.z),
                DVec3::new(min.x, max.y, min.z),
            ],
            normal: DVec3::NEG_Z,
            distance: -min.z,
            texture: textures[5].to_string(),
            tex_projection: tex_projection(),
        },
    ];

    BrushVolume {
        planes: vec![
            BrushPlane {
                normal: DVec3::X,
                distance: max.x,
            },
            BrushPlane {
                normal: DVec3::NEG_X,
                distance: -min.x,
            },
            BrushPlane {
                normal: DVec3::Y,
                distance: max.y,
            },
            BrushPlane {
                normal: DVec3::NEG_Y,
                distance: -min.y,
            },
            BrushPlane {
                normal: DVec3::Z,
                distance: max.z,
            },
            BrushPlane {
                normal: DVec3::NEG_Z,
                distance: -min.z,
            },
        ],
        sides,
        aabb: Aabb { min, max },
    }
}

#[derive(Clone, Copy)]
enum WedgeHalf {
    XLessEqualZ,
    XGreaterEqualZ,
}

fn wedge_brush_with_sides(min: DVec3, max: DVec3, half: WedgeHalf, texture: &str) -> BrushVolume {
    debug_assert!(
        ((max.x - min.x) - (max.z - min.z)).abs() < 1e-9,
        "test wedge split assumes a square X/Z footprint"
    );

    let tex = texture.to_string();
    let diagonal = DVec3::new(1.0, 0.0, -1.0).normalize();
    let diagonal_distance = diagonal.dot(DVec3::new(min.x, 0.0, min.z));

    let (planes, sides) = match half {
        WedgeHalf::XLessEqualZ => {
            let planes = vec![
                BrushPlane {
                    normal: DVec3::NEG_X,
                    distance: -min.x,
                },
                BrushPlane {
                    normal: DVec3::Y,
                    distance: max.y,
                },
                BrushPlane {
                    normal: DVec3::NEG_Y,
                    distance: -min.y,
                },
                BrushPlane {
                    normal: DVec3::Z,
                    distance: max.z,
                },
                BrushPlane {
                    normal: diagonal,
                    distance: diagonal_distance,
                },
            ];
            let sides = vec![
                BrushSide {
                    vertices: vec![
                        DVec3::new(min.x, min.y, min.z),
                        DVec3::new(min.x, min.y, max.z),
                        DVec3::new(min.x, max.y, max.z),
                        DVec3::new(min.x, max.y, min.z),
                    ],
                    normal: DVec3::NEG_X,
                    distance: -min.x,
                    texture: tex.clone(),
                    tex_projection: tex_projection(),
                },
                BrushSide {
                    vertices: vec![
                        DVec3::new(min.x, max.y, min.z),
                        DVec3::new(min.x, max.y, max.z),
                        DVec3::new(max.x, max.y, max.z),
                    ],
                    normal: DVec3::Y,
                    distance: max.y,
                    texture: tex.clone(),
                    tex_projection: tex_projection(),
                },
                BrushSide {
                    vertices: vec![
                        DVec3::new(min.x, min.y, min.z),
                        DVec3::new(max.x, min.y, max.z),
                        DVec3::new(min.x, min.y, max.z),
                    ],
                    normal: DVec3::NEG_Y,
                    distance: -min.y,
                    texture: tex.clone(),
                    tex_projection: tex_projection(),
                },
                BrushSide {
                    vertices: vec![
                        DVec3::new(min.x, min.y, max.z),
                        DVec3::new(max.x, min.y, max.z),
                        DVec3::new(max.x, max.y, max.z),
                        DVec3::new(min.x, max.y, max.z),
                    ],
                    normal: DVec3::Z,
                    distance: max.z,
                    texture: tex.clone(),
                    tex_projection: tex_projection(),
                },
                BrushSide {
                    vertices: vec![
                        DVec3::new(min.x, min.y, min.z),
                        DVec3::new(min.x, max.y, min.z),
                        DVec3::new(max.x, max.y, max.z),
                        DVec3::new(max.x, min.y, max.z),
                    ],
                    normal: diagonal,
                    distance: diagonal_distance,
                    texture: tex,
                    tex_projection: tex_projection(),
                },
            ];
            (planes, sides)
        }
        WedgeHalf::XGreaterEqualZ => {
            let normal = -diagonal;
            let distance = -diagonal_distance;
            let planes = vec![
                BrushPlane {
                    normal: DVec3::X,
                    distance: max.x,
                },
                BrushPlane {
                    normal: DVec3::Y,
                    distance: max.y,
                },
                BrushPlane {
                    normal: DVec3::NEG_Y,
                    distance: -min.y,
                },
                BrushPlane {
                    normal: DVec3::NEG_Z,
                    distance: -min.z,
                },
                BrushPlane { normal, distance },
            ];
            let sides = vec![
                BrushSide {
                    vertices: vec![
                        DVec3::new(max.x, min.y, min.z),
                        DVec3::new(max.x, max.y, min.z),
                        DVec3::new(max.x, max.y, max.z),
                        DVec3::new(max.x, min.y, max.z),
                    ],
                    normal: DVec3::X,
                    distance: max.x,
                    texture: tex.clone(),
                    tex_projection: tex_projection(),
                },
                BrushSide {
                    vertices: vec![
                        DVec3::new(min.x, max.y, min.z),
                        DVec3::new(max.x, max.y, max.z),
                        DVec3::new(max.x, max.y, min.z),
                    ],
                    normal: DVec3::Y,
                    distance: max.y,
                    texture: tex.clone(),
                    tex_projection: tex_projection(),
                },
                BrushSide {
                    vertices: vec![
                        DVec3::new(min.x, min.y, min.z),
                        DVec3::new(max.x, min.y, min.z),
                        DVec3::new(max.x, min.y, max.z),
                    ],
                    normal: DVec3::NEG_Y,
                    distance: -min.y,
                    texture: tex.clone(),
                    tex_projection: tex_projection(),
                },
                BrushSide {
                    vertices: vec![
                        DVec3::new(min.x, min.y, min.z),
                        DVec3::new(min.x, max.y, min.z),
                        DVec3::new(max.x, max.y, min.z),
                        DVec3::new(max.x, min.y, min.z),
                    ],
                    normal: DVec3::NEG_Z,
                    distance: -min.z,
                    texture: tex.clone(),
                    tex_projection: tex_projection(),
                },
                BrushSide {
                    vertices: vec![
                        DVec3::new(min.x, min.y, min.z),
                        DVec3::new(max.x, min.y, max.z),
                        DVec3::new(max.x, max.y, max.z),
                        DVec3::new(min.x, max.y, min.z),
                    ],
                    normal,
                    distance,
                    texture: tex,
                    tex_projection: tex_projection(),
                },
            ];
            (planes, sides)
        }
    };

    BrushVolume {
        planes,
        sides,
        aabb: Aabb { min, max },
    }
}

fn face_count_in_leaves(tree: &BspTree) -> usize {
    tree.leaves.iter().map(|l| l.face_indices.len()).sum()
}

fn face_lies_on_either_orientation(face: &Face, normal: DVec3, distance: f64) -> bool {
    planes_match_oriented(face.normal, face.distance, normal, distance)
        || planes_match_oriented(face.normal, face.distance, -normal, -distance)
}

#[test]
fn single_box_brush_emits_six_faces() {
    let brushes = vec![box_brush_with_sides(
        DVec3::splat(0.0),
        DVec3::splat(10.0),
        "wall",
    )];
    let mut tree = build_bsp_from_brushes(&brushes).expect("single box should build");
    let result = extract_faces(&mut tree, &brushes);

    assert_eq!(
        result.faces.len(),
        6,
        "simple box has six visible quad sides — got {}",
        result.faces.len()
    );
    assert!(result.coplanar_conflicts.is_empty());

    assert_eq!(
        face_count_in_leaves(&tree),
        6,
        "every face must appear in exactly one leaf"
    );
    for leaf in &tree.leaves {
        if !leaf.face_indices.is_empty() {
            assert!(
                !leaf.is_solid,
                "only empty leaves should carry face indices"
            );
        }
    }
}

#[test]
fn narrow_air_gap_produces_facing_walls() {
    // Two brushes separated by a 2-unit gap in Z. The gap is an empty
    // leaf sandwiched between two solid brushes.
    let brushes = vec![
        box_brush_with_sides(
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(20.0, 20.0, 10.0),
            "wall",
        ),
        box_brush_with_sides(
            DVec3::new(0.0, 0.0, 12.0),
            DVec3::new(20.0, 20.0, 22.0),
            "wall",
        ),
    ];
    let mut tree = build_bsp_from_brushes(&brushes).expect("narrow gap should build");
    let result = extract_faces(&mut tree, &brushes);

    assert_eq!(
        result.faces.len(),
        12,
        "two disjoint boxes with an air gap should emit 12 faces"
    );

    let mut has_plus_z_at_top_of_a = false;
    let mut has_neg_z_at_bottom_of_b = false;
    for face in &result.faces {
        if face.normal.z > 0.99 && (face.distance - 10.0).abs() < 1e-6 {
            has_plus_z_at_top_of_a = true;
        }
        if face.normal.z < -0.99 && (face.distance - (-12.0)).abs() < 1e-6 {
            has_neg_z_at_bottom_of_b = true;
        }
    }
    assert!(
        has_plus_z_at_top_of_a,
        "brush A should emit a +Z face on top at Z=10"
    );
    assert!(
        has_neg_z_at_bottom_of_b,
        "brush B should emit a -Z face on bottom at Z=12"
    );
}

#[test]
fn abutting_brushes_do_not_emit_shared_boundary_face() {
    // Opposite-normal touching sides (brush A's +X, brush B's -X) are both
    // buried in solid — Pass 1 leaves them with empty hulls. The shared plane
    // contributes zero output faces.
    let brushes = vec![
        box_brush_with_sides(
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(10.0, 10.0, 10.0),
            "wall",
        ),
        box_brush_with_sides(
            DVec3::new(10.0, 0.0, 0.0),
            DVec3::new(20.0, 10.0, 10.0),
            "wall",
        ),
    ];
    let mut tree = build_bsp_from_brushes(&brushes).expect("abutting boxes should build");
    let result = extract_faces(&mut tree, &brushes);

    for face in &result.faces {
        let on_shared_plane =
            face.normal.x.abs() > 0.99 && (face.distance.abs() - 10.0).abs() < 1e-6;
        assert!(
            !on_shared_plane,
            "no face should lie on the shared X=10 plane (normal={:?}, distance={})",
            face.normal, face.distance
        );
    }
}

#[test]
fn step_back_ledge_strip_narrower_than_ten_cm_keeps_its_face() {
    // A box sits 2.54 cm (one inch) back from the box below it, exposing a
    // strip of the lower box's top. The BSP splits at the upper box's wall
    // plane and calls the strip open; a split tolerance of 0.1 m would drop
    // it, leaving a see-through hole.
    let inset = 0.0254;
    let brushes = vec![
        box_brush_with_sides(
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(10.0, 10.0, 5.0),
            "wall",
        ),
        box_brush_with_sides(
            DVec3::new(inset, 0.0, 5.0),
            DVec3::new(10.0, 10.0, 10.0),
            "wall",
        ),
    ];
    let mut tree = build_bsp_from_brushes(&brushes).expect("stepped boxes should build");
    let result = extract_faces(&mut tree, &brushes);

    let strip_area: f64 = result
        .faces
        .iter()
        .filter(|f| f.normal.z > 0.99 && (f.distance - 5.0).abs() < 1e-6)
        .map(|f| polygon_area(&f.vertices, DVec3::Z))
        .sum();
    let expected = inset * 10.0;
    assert!(
        (strip_area - expected).abs() < 1e-6,
        "exposed ledge strip must keep its full area: got {strip_area}, expected {expected}"
    );
}

#[test]
fn sloped_side_strip_narrower_than_ten_cm_keeps_its_face() {
    // A box buries a wedge's sloped side except an 8 cm band along one
    // edge, the movement-feel shape: a sloped brush meeting a wall. The BSP
    // splits at the box's wall plane and calls the band open; a split
    // tolerance of 0.1 m would drop it, leaving a see-through hole.
    let band = 0.08;
    let brushes = vec![
        wedge_brush_with_sides(
            DVec3::ZERO,
            DVec3::splat(10.0),
            WedgeHalf::XLessEqualZ,
            "wall",
        ),
        box_brush_with_sides(DVec3::new(0.0, band, 0.0), DVec3::splat(10.0), "wall"),
    ];
    let mut tree = build_bsp_from_brushes(&brushes).expect("wedge and box should build");
    let result = extract_faces(&mut tree, &brushes);

    let slope = DVec3::new(1.0, 0.0, -1.0).normalize();
    let band_area: f64 = result
        .faces
        .iter()
        .filter(|f| f.normal.dot(slope) > 0.99 && f.distance.abs() < 1e-6)
        .map(|f| polygon_area(&f.vertices, slope))
        .sum();
    let expected = band * 10.0 * 2.0_f64.sqrt();
    assert!(
        (band_area - expected).abs() < 1e-6,
        "exposed sloped band must keep its full area: got {band_area}, expected {expected}"
    );
}

#[test]
fn abutting_wedge_brushes_do_not_emit_shared_boundary_face() {
    let min = DVec3::ZERO;
    let max = DVec3::splat(32.0);
    let diagonal = DVec3::new(1.0, 0.0, -1.0).normalize();
    let diagonal_distance = 0.0;

    let a = wedge_brush_with_sides(min, max, WedgeHalf::XLessEqualZ, "wall");
    let b = wedge_brush_with_sides(min, max, WedgeHalf::XGreaterEqualZ, "wall");

    for brushes in [vec![a.clone(), b.clone()], vec![b, a]] {
        let mut tree = build_bsp_from_brushes(&brushes).expect("abutting wedges should build");
        let result = extract_faces(&mut tree, &brushes);

        for face in &result.faces {
            assert!(
                !face_lies_on_either_orientation(face, diagonal, diagonal_distance),
                "no face should lie on the shared diagonal plane (normal={:?}, distance={})",
                face.normal,
                face.distance
            );
        }
    }
}

#[test]
fn wedges_forming_cuboid_emit_only_outer_cuboid_planes() {
    let min = DVec3::ZERO;
    let max = DVec3::splat(32.0);
    let brushes = vec![
        wedge_brush_with_sides(min, max, WedgeHalf::XLessEqualZ, "wall"),
        wedge_brush_with_sides(min, max, WedgeHalf::XGreaterEqualZ, "wall"),
    ];
    let mut tree = build_bsp_from_brushes(&brushes).expect("wedge cuboid should build");
    let result = extract_faces(&mut tree, &brushes);

    let mut planes = std::collections::BTreeSet::new();
    for face in &result.faces {
        let key = if planes_match_oriented(face.normal, face.distance, DVec3::X, max.x) {
            "+X"
        } else if planes_match_oriented(face.normal, face.distance, DVec3::NEG_X, -min.x) {
            "-X"
        } else if planes_match_oriented(face.normal, face.distance, DVec3::Y, max.y) {
            "+Y"
        } else if planes_match_oriented(face.normal, face.distance, DVec3::NEG_Y, -min.y) {
            "-Y"
        } else if planes_match_oriented(face.normal, face.distance, DVec3::Z, max.z) {
            "+Z"
        } else if planes_match_oriented(face.normal, face.distance, DVec3::NEG_Z, -min.z) {
            "-Z"
        } else {
            panic!(
                "unexpected emitted plane normal={:?} distance={}",
                face.normal, face.distance
            );
        };
        planes.insert(key);
    }

    let expected = ["+X", "-X", "+Y", "-Y", "+Z", "-Z"].into_iter().collect();
    assert_eq!(
        planes, expected,
        "wedge cuboid should cover exactly the six outer planes"
    );
}

#[test]
fn standalone_wedge_emits_five_faces() {
    let brushes = vec![wedge_brush_with_sides(
        DVec3::ZERO,
        DVec3::splat(32.0),
        WedgeHalf::XLessEqualZ,
        "wall",
    )];
    let mut tree = build_bsp_from_brushes(&brushes).expect("single wedge should build");
    let result = extract_faces(&mut tree, &brushes);

    assert_eq!(
        result.faces.len(),
        5,
        "standalone triangular prism should emit its five side/cap faces"
    );
    assert_eq!(
        face_count_in_leaves(&tree),
        5,
        "each standalone wedge face should appear in one leaf"
    );
}

#[test]
fn coplanar_identical_brushes_dedup_to_the_first_in_content_order() {
    // Polygons are mutually contained (identical shape), so dedup keeps the
    // side first in content order: equal source polygons, so the texture
    // name decides, in either brush order. Conflicts fire because textures
    // differ.
    let zero = || {
        box_brush_with_sides(
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(10.0, 10.0, 10.0),
            "brush_zero",
        )
    };
    let one = || {
        box_brush_with_sides(
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(10.0, 10.0, 10.0),
            "brush_one",
        )
    };
    for (brushes, winner, loser) in [(vec![zero(), one()], 1, 0), (vec![one(), zero()], 0, 1)] {
        let mut tree = build_bsp_from_brushes(&brushes).expect("stacked boxes should build");
        let result = extract_faces(&mut tree, &brushes);

        assert_eq!(
            result.faces.len(),
            6,
            "stacked identical boxes should dedup to a single box's six faces"
        );
        for face in &result.faces {
            assert_eq!(face.brush_index, winner, "brush_one's sides come first");
            assert_eq!(
                face.texture, "brush_one",
                "surviving face should carry the winner's texture"
            );
        }

        // One conflict per side pair (six sides).
        assert_eq!(
            result.coplanar_conflicts.len(),
            6,
            "each of the six coplanar same-orientation pairs should emit a texture conflict"
        );
        for conflict in &result.coplanar_conflicts {
            assert_eq!(conflict.winner_brush, winner);
            assert_eq!(conflict.loser_brush, loser);
            assert_eq!(conflict.winner_texture, "brush_one");
            assert_eq!(conflict.loser_texture, "brush_zero");
        }
    }
}

#[test]
fn spatially_disjoint_coplanar_sides_both_emit() {
    // Both have +Z faces coplanar at Z=10 but hulls are disjoint (X=0..5 vs X=10..15).
    // The tree splits on X=5 and X=10, placing each hull in a different empty leaf —
    // they never collide so dedup never fires.
    let brushes = vec![
        box_brush_with_sides(
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(5.0, 5.0, 10.0),
            "wall",
        ),
        box_brush_with_sides(
            DVec3::new(10.0, 0.0, 0.0),
            DVec3::new(15.0, 5.0, 10.0),
            "wall",
        ),
    ];
    let mut tree = build_bsp_from_brushes(&brushes).expect("two disjoint boxes should build");
    let result = extract_faces(&mut tree, &brushes);

    assert_eq!(
        result.faces.len(),
        12,
        "two disjoint boxes should emit 12 faces total with no false dedup"
    );
    assert!(
        result.coplanar_conflicts.is_empty(),
        "disjoint hulls should not produce coplanar conflicts"
    );

    let plus_z_from_zero = result
        .faces
        .iter()
        .any(|f| f.brush_index == 0 && f.normal.z > 0.99);
    let plus_z_from_one = result
        .faces
        .iter()
        .any(|f| f.brush_index == 1 && f.normal.z > 0.99);
    assert!(plus_z_from_zero, "brush 0 should own a +Z face");
    assert!(plus_z_from_one, "brush 1 should own a +Z face");
}

#[test]
fn convex_contains_recognises_inner_outer_relationships() {
    // All polygons live on Z=0 with +Z normal, CCW from above.
    let normal = DVec3::Z;
    let big = vec![
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(10.0, 0.0, 0.0),
        DVec3::new(10.0, 10.0, 0.0),
        DVec3::new(0.0, 10.0, 0.0),
    ];
    let small_inside = vec![
        DVec3::new(2.0, 2.0, 0.0),
        DVec3::new(8.0, 2.0, 0.0),
        DVec3::new(8.0, 8.0, 0.0),
        DVec3::new(2.0, 8.0, 0.0),
    ];
    let partial_overlap = vec![
        DVec3::new(5.0, 5.0, 0.0),
        DVec3::new(15.0, 5.0, 0.0),
        DVec3::new(15.0, 15.0, 0.0),
        DVec3::new(5.0, 15.0, 0.0),
    ];
    let disjoint = vec![
        DVec3::new(20.0, 20.0, 0.0),
        DVec3::new(25.0, 20.0, 0.0),
        DVec3::new(25.0, 25.0, 0.0),
        DVec3::new(20.0, 25.0, 0.0),
    ];

    assert!(convex_contains(&big, &small_inside, normal));
    assert!(!convex_contains(&small_inside, &big, normal));
    assert!(!convex_contains(&big, &partial_overlap, normal));
    assert!(!convex_contains(&partial_overlap, &big, normal));
    assert!(!convex_contains(&big, &disjoint, normal));
    // Identical polygons mutually contain each other — required for first-arrival dedup.
    assert!(convex_contains(&big, &big, normal));
}

#[test]
fn coplanar_matching_textures_emit_no_conflict() {
    // Same stacked configuration as above, same texture on both brushes.
    // Dedup runs, but no conflict is reported.
    let brushes = vec![
        box_brush_with_sides(
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(10.0, 10.0, 10.0),
            "wall",
        ),
        box_brush_with_sides(
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(10.0, 10.0, 10.0),
            "wall",
        ),
    ];
    let mut tree = build_bsp_from_brushes(&brushes).expect("matched boxes should build");
    let result = extract_faces(&mut tree, &brushes);

    assert_eq!(result.faces.len(), 6);
    assert!(
        result.coplanar_conflicts.is_empty(),
        "matching textures should not emit a conflict"
    );
}

/// Six slabs enclosing `[min, max]`, overlapping along every room edge the
/// way mappers build rooms: the X and Y walls span the full Z extent and the
/// floor and ceiling span the full X/Y extent.
fn overlapping_room(min: DVec3, max: DVec3, wall: f64, texture: &str) -> Vec<BrushVolume> {
    vec![
        box_brush_with_sides(min, DVec3::new(min.x + wall, max.y, max.z), texture),
        box_brush_with_sides(DVec3::new(max.x - wall, min.y, min.z), max, texture),
        box_brush_with_sides(min, DVec3::new(max.x, min.y + wall, max.z), texture),
        box_brush_with_sides(DVec3::new(min.x, max.y - wall, min.z), max, texture),
        box_brush_with_sides(min, DVec3::new(max.x, max.y, min.z + wall), texture),
        box_brush_with_sides(DVec3::new(min.x, min.y, max.z - wall), max, texture),
    ]
}

fn assert_no_overlapping_coplanar_faces(faces: &[Face]) {
    for (i, a) in faces.iter().enumerate() {
        for b in &faces[i + 1..] {
            if planes_match_oriented(a.normal, a.distance, b.normal, b.distance) {
                assert!(
                    !convex_overlaps(&a.vertices, &b.vertices, a.normal),
                    "brush {} and brush {} emit overlapping faces on plane {:?}/{} — they z-fight",
                    a.brush_index,
                    b.brush_index,
                    a.normal,
                    a.distance,
                );
            }
        }
    }
}

#[test]
fn overlapping_room_walls_emit_only_linked_faces() {
    // Corner-overlapping walls make coplanar sides land in one leaf, where
    // containment dedup unlinks the smaller one. The returned vec must not
    // keep it: the watertightness check reads the whole vec, and a stale
    // face there is reported as an open edge around its outline.
    let brushes = overlapping_room(DVec3::ZERO, DVec3::new(640.0, 512.0, 192.0), 16.0, "wall");
    let mut tree = build_bsp_from_brushes(&brushes).expect("room should build");
    let result = extract_faces(&mut tree, &brushes);

    let mut links = vec![0usize; result.faces.len()];
    for leaf in &tree.leaves {
        for &fi in &leaf.face_indices {
            links[fi] += 1;
        }
    }
    for (fi, count) in links.iter().enumerate() {
        assert_eq!(
            *count, 1,
            "face {fi} is linked from {count} leaves (expected 1)"
        );
    }
    let report = crate::partition::check_watertight(&result.faces);
    assert!(
        report.is_watertight(),
        "overlapping room should be closed, got {} open edge(s): {:?}",
        report.open_edge_count,
        report.samples,
    );
}

#[test]
fn partially_overlapping_coplanar_wall_emits_single_layer() {
    // The +Y wall is two brushes overlapping over x = 300..400. Their inner
    // sides share the visible plane y = 496 and neither contains the other.
    // That overlap must be drawn once, or the two faces z-fight in view.
    let (min, max, wall) = (DVec3::ZERO, DVec3::new(640.0, 512.0, 192.0), 16.0);
    let mut brushes = overlapping_room(min, max, wall, "wall");
    brushes.remove(3);
    brushes.push(box_brush_with_sides(
        DVec3::new(0.0, 496.0, 0.0),
        DVec3::new(400.0, 512.0, 192.0),
        "wall",
    ));
    brushes.push(box_brush_with_sides(
        DVec3::new(300.0, 496.0, 0.0),
        DVec3::new(640.0, 512.0, 192.0),
        "wall",
    ));
    let mut tree = build_bsp_from_brushes(&brushes).expect("room should build");
    let result = extract_faces(&mut tree, &brushes);

    assert_no_overlapping_coplanar_faces(&result.faces);

    // The interior face of the +Y wall is still covered exactly: x 16..624
    // between the floor and ceiling at z 16..176.
    let inner_area: f64 = result
        .faces
        .iter()
        .filter(|f| planes_match_oriented(f.normal, f.distance, DVec3::NEG_Y, -496.0))
        .map(|f| polygon_area(&f.vertices, f.normal))
        .sum();
    assert!(
        (inner_area - 608.0 * 160.0).abs() < 1e-6,
        "inner +Y wall face should cover 608x160, covers {inner_area}"
    );

    let report = crate::partition::check_watertight(&result.faces);
    assert!(
        report.is_watertight(),
        "room should be closed, got {} open edge(s): {:?}",
        report.open_edge_count,
        report.samples,
    );
}

#[test]
fn partial_overlap_with_mismatched_textures_is_free_of_brush_order() {
    // An exposed corner overlap: the west wall's top and bottom partially
    // overlap the south wall's. The side first in content order keeps each
    // partial overlap, so either brush order emits the same faces, and the
    // loser's mismatched texture is reported.
    let west = || box_brush_with_sides(DVec3::ZERO, DVec3::new(16.0, 512.0, 192.0), "west");
    let south = || box_brush_with_sides(DVec3::ZERO, DVec3::new(640.0, 16.0, 192.0), "south");
    let extract = |brushes: Vec<BrushVolume>| {
        let mut tree = build_bsp_from_brushes(&brushes).expect("corner should build");
        let result = extract_faces(&mut tree, &brushes);
        assert_no_overlapping_coplanar_faces(&result.faces);
        let report = crate::partition::check_watertight(&result.faces);
        assert!(
            report.is_watertight(),
            "corner should be closed, got {} open edge(s): {:?}",
            report.open_edge_count,
            report.samples,
        );
        let mut faces: Vec<String> = result
            .faces
            .iter()
            .map(|face| format!("{} {:?}", face.texture, face.vertices))
            .collect();
        faces.sort();
        let mut conflicts: Vec<(String, String)> = result
            .coplanar_conflicts
            .iter()
            .map(|c| (c.winner_texture.clone(), c.loser_texture.clone()))
            .collect();
        conflicts.sort();
        (faces, conflicts)
    };

    let (faces, conflicts) = extract(vec![west(), south()]);
    assert_eq!(extract(vec![south(), west()]), (faces, conflicts.clone()));
    // West wins its -X side (contains the south's), south the -Y side
    // (contains the west's end cap); the top and bottom partial overlaps
    // each report one more.
    assert_eq!(conflicts.len(), 4, "conflicts: {conflicts:?}");
    let wins = |texture: &str| conflicts.iter().filter(|(w, _)| w == texture).count();
    assert!(
        wins("west") >= 1 && wins("south") >= 1,
        "conflicts: {conflicts:?}"
    );
}

#[test]
fn convex_subtract_tiles_the_difference() {
    let normal = DVec3::Z;
    let square = |x0: f64, y0: f64, x1: f64, y1: f64| {
        vec![
            DVec3::new(x0, y0, 0.0),
            DVec3::new(x1, y0, 0.0),
            DVec3::new(x1, y1, 0.0),
            DVec3::new(x0, y1, 0.0),
        ]
    };
    let subject = square(0.0, 0.0, 10.0, 10.0);
    let total =
        |pieces: &[Vec<DVec3>]| -> f64 { pieces.iter().map(|p| polygon_area(p, normal)).sum() };

    let partial = square(5.0, 5.0, 15.0, 15.0);
    let pieces = convex_subtract(&subject, &partial, normal);
    assert!((total(&pieces) - 75.0).abs() < 1e-9);
    assert!(pieces.iter().all(|p| !convex_overlaps(p, &partial, normal)));

    let hole = square(2.0, 2.0, 8.0, 8.0);
    let pieces = convex_subtract(&subject, &hole, normal);
    assert!((total(&pieces) - 64.0).abs() < 1e-9);
    assert!(pieces.iter().all(|p| !convex_overlaps(p, &hole, normal)));

    // Edge-sharing and disjoint neighbours leave the subject whole.
    let abutting = square(10.0, 0.0, 20.0, 10.0);
    assert!(!convex_overlaps(&subject, &abutting, normal));
    assert_eq!(
        convex_subtract(&subject, &abutting, normal),
        vec![subject.clone()]
    );
    let disjoint = square(20.0, 20.0, 30.0, 30.0);
    assert_eq!(
        convex_subtract(&subject, &disjoint, normal),
        vec![subject.clone()]
    );

    // Fully covered → nothing left.
    assert!(convex_subtract(&hole, &subject, normal).is_empty());
}

/// Extract `brushes` with the whole tree below one occluder-tier leaf, so
/// every side's fragment takes the burying-brush subtraction, each leaf its
/// own pocket and nothing exterior.
fn extract_below_one_tier_leaf(brushes: &[BrushVolume]) -> (BspTree, FaceExtractionResult) {
    let mut tree = build_bsp_from_brushes(brushes).expect("tree builds");
    let node_is_tier = vec![false; tree.nodes.len()];
    let pockets = InteriorPockets::new((0..tree.leaves.len()).collect());
    let exterior = HashSet::new();
    let result = extract_pocket_faces(
        &mut tree,
        brushes,
        &PocketScope {
            node_is_tier: &node_is_tier,
            pockets: &pockets,
            exterior: &exterior,
            see_through: &vec![false; brushes.len()],
        },
    );
    (tree, result)
}

/// The floor's top faces (+Z at z 0) as sorted corner bits.
fn floor_tops(faces: &[Face]) -> Vec<Vec<[u64; 3]>> {
    let mut tops: Vec<Vec<[u64; 3]>> = faces
        .iter()
        .filter(|face| face.normal == DVec3::Z && face.distance == 0.0)
        .map(|face| {
            let mut corners: Vec<[u64; 3]> = face
                .vertices
                .iter()
                .map(|v| [v.x, v.y, v.z].map(|c| (c + 0.0).to_bits()))
                .collect();
            corners.sort_unstable();
            corners
        })
        .collect();
    tops.sort();
    tops
}

// Inside one tier leaf, a crate standing on a floor subtracts its
// cross-section from the floor's top: the convex pieces left tile the top
// less the crate's footprint, none lies under the crate, and brush order
// moves no piece. A brush touching the top from below buries nothing.
#[test]
fn a_burying_brush_subtracts_its_cross_section_in_content_order() {
    let floor = box_brush_with_sides(
        DVec3::new(0.0, 0.0, -1.0),
        DVec3::new(10.0, 10.0, 0.0),
        "floor",
    );
    let crate_on_top = box_brush_with_sides(
        DVec3::new(2.0, 3.0, 0.0),
        DVec3::new(4.0, 6.0, 2.0),
        "crate",
    );
    let under = box_brush_with_sides(
        DVec3::new(1.0, 1.0, -3.0),
        DVec3::new(9.0, 9.0, -1.0),
        "under",
    );
    let brushes = vec![floor.clone(), crate_on_top.clone(), under.clone()];
    let (_, result) = extract_below_one_tier_leaf(&brushes);
    let tops: Vec<&Face> = result
        .faces
        .iter()
        .filter(|face| face.normal == DVec3::Z && face.distance == 0.0)
        .collect();
    assert!(tops.len() > 1, "the footprint parts the top into pieces");
    let area: f64 = tops
        .iter()
        .map(|face| polygon_area(&face.vertices, DVec3::Z))
        .sum();
    assert!((area - (100.0 - 6.0)).abs() < 1e-9, "top area {area}");
    let footprint = [
        DVec3::new(2.0, 3.0, 0.0),
        DVec3::new(4.0, 3.0, 0.0),
        DVec3::new(4.0, 6.0, 0.0),
        DVec3::new(2.0, 6.0, 0.0),
    ];
    for face in &tops {
        assert!(!convex_overlaps(&face.vertices, &footprint, DVec3::Z));
    }

    let reversed = vec![under, crate_on_top, floor];
    let (_, reversed) = extract_below_one_tier_leaf(&reversed);
    assert_eq!(floor_tops(&reversed.faces), floor_tops(&result.faces));
}

// A brush overlapping a side by no more than the BSP's classification
// tolerance only touches it: the side stays whole.
#[test]
fn a_brush_within_the_classification_tolerance_buries_nothing() {
    let floor = box_brush_with_sides(
        DVec3::new(0.0, 0.0, -1.0),
        DVec3::new(10.0, 10.0, 0.0),
        "floor",
    );
    // Its bottom sits 0.5 mm into the floor, under the 1 mm tolerance; it
    // stands clear of the floor's top otherwise, beside its +X edge.
    let beside = box_brush_with_sides(
        DVec3::new(10.0 - 5e-4, 0.0, -1.0),
        DVec3::new(12.0, 10.0, 2.0),
        "wall",
    );
    let (_, result) = extract_below_one_tier_leaf(&[floor, beside]);
    assert_eq!(floor_tops(&result.faces).len(), 1, "the top stays one face");
}

/// One node splitting at x = 1 (front x > 1 into leaf 1, back into leaf 0),
/// two open leaves, each its own pocket.
pub(super) fn split_at_x_one_tree() -> BspTree {
    let leaf = || BspLeaf {
        face_indices: Vec::new(),
        bounds: Aabb {
            min: DVec3::splat(-8.0),
            max: DVec3::splat(8.0),
        },
        is_solid: false,
        defining_planes: Vec::new(),
    };
    BspTree {
        nodes: vec![BspNode {
            plane_normal: DVec3::X,
            plane_distance: 1.0,
            front: BspChild::Leaf(1),
            back: BspChild::Leaf(0),
            parent: None,
        }],
        leaves: vec![leaf(), leaf()],
    }
}

/// A floor quad at z = 0 spanning x in [0, `x_max`], y in [0, 1].
fn floor_strip(x_max: f64) -> Vec<DVec3> {
    vec![
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(x_max, 0.0, 0.0),
        DVec3::new(x_max, 1.0, 0.0),
        DVec3::new(0.0, 1.0, 0.0),
    ]
}

fn list_strip(tree: &BspTree, x_max: f64, exterior: &HashSet<usize>) -> pocket_listing::Listing {
    let node_is_tier = vec![false; tree.nodes.len()];
    let pockets = InteriorPockets::new(vec![0, 1]);
    pocket_listing::list_piece(
        tree,
        &BspChild::Node(0),
        &floor_strip(x_max),
        (DVec3::Z, 0.0),
        false,
        &PocketScope {
            node_is_tier: &node_is_tier,
            pockets: &pockets,
            exterior,
            see_through: &[],
        },
    )
}

#[test]
fn list_piece_fronting_two_pockets_lists_in_the_larger_area_pocket() {
    let tree = split_at_x_one_tree();
    let none = HashSet::new();
    // x in [0, 4]: area 3 in front of the split (leaf 1), area 1 behind it.
    assert_eq!(
        list_strip(&tree, 4.0, &none),
        pocket_listing::Listing::Pocket(1)
    );
    // Mirror: the same strip but mostly behind, via a plane the other way.
    let mut flipped = split_at_x_one_tree();
    flipped.nodes[0].front = BspChild::Leaf(0);
    flipped.nodes[0].back = BspChild::Leaf(1);
    assert_eq!(
        list_strip(&flipped, 4.0, &none),
        pocket_listing::Listing::Pocket(0)
    );
}

#[test]
fn list_piece_with_equal_area_in_two_pockets_lists_in_the_lower_pocket() {
    let tree = split_at_x_one_tree();
    let none = HashSet::new();
    // x in [0, 2]: area 1 each side of the split.
    assert_eq!(
        list_strip(&tree, 2.0, &none),
        pocket_listing::Listing::Pocket(0)
    );
}

#[test]
fn list_piece_with_equal_area_in_a_pocket_and_the_exterior_lists_in_the_pocket() {
    let tree = split_at_x_one_tree();
    // Leaf 0 (back) is exterior, leaf 1 an interior pocket; areas tie, and
    // the interior beats the exterior though the exterior leaf is lower.
    let exterior: HashSet<usize> = [0].into_iter().collect();
    assert_eq!(
        list_strip(&tree, 2.0, &exterior),
        pocket_listing::Listing::Pocket(1)
    );
    // The exterior wins with more area: flipped, leaf 0 takes the x > 1 side.
    let mut flipped = split_at_x_one_tree();
    flipped.nodes[0].front = BspChild::Leaf(0);
    flipped.nodes[0].back = BspChild::Leaf(1);
    assert_eq!(
        list_strip(&flipped, 4.0, &exterior),
        pocket_listing::Listing::Exterior
    );
}
