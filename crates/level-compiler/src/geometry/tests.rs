use super::texture_projection::engine_to_quake;
use super::*;
use crate::map_data::TextureProjection;
use crate::partition::{Aabb, BspLeaf};
use postretro_level_format::geometry::GeometrySection;

/// Shared empty exterior set for tests that don't exercise exterior
/// culling — matches the no-op pass-through shape used by upstream
/// call sites before the exterior-cull flood-fill was introduced.
fn no_exterior() -> HashSet<usize> {
    HashSet::new()
}

fn default_projection() -> TextureProjection {
    TextureProjection::Standard {
        u_offset: 0.0,
        v_offset: 0.0,
        angle: 0.0,
        scale_u: 1.0,
        scale_v: 1.0,
    }
}

fn triangle_face() -> Face {
    Face {
        vertices: vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(0.0, 1.0, 0.0),
        ],
        normal: DVec3::Z,
        distance: 0.0,
        texture: "test".to_string(),
        tex_projection: default_projection(),
        brush_index: 0,
        source_side: Default::default(),
    }
}

fn quad_face() -> Face {
    Face {
        vertices: vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::new(0.0, 1.0, 0.0),
        ],
        normal: DVec3::Z,
        distance: 0.0,
        texture: "test".to_string(),
        tex_projection: default_projection(),
        brush_index: 0,
        source_side: Default::default(),
    }
}

fn pentagon_face() -> Face {
    Face {
        vertices: vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(1.5, 1.0, 0.0),
            DVec3::new(0.5, 1.5, 0.0),
            DVec3::new(-0.5, 1.0, 0.0),
        ],
        normal: DVec3::Z,
        distance: 0.0,
        texture: "test".to_string(),
        tex_projection: default_projection(),
        brush_index: 0,
        source_side: Default::default(),
    }
}

fn hexagon_face() -> Face {
    Face {
        vertices: vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(1.5, 0.5, 0.0),
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::new(-0.5, 0.5, 0.0),
        ],
        normal: DVec3::Z,
        distance: 0.0,
        texture: "test".to_string(),
        tex_projection: default_projection(),
        brush_index: 0,
        source_side: Default::default(),
    }
}

fn make_tree_with_empty_leaves(leaves: Vec<(Vec<usize>, bool)>) -> BspTree {
    let bsp_leaves: Vec<BspLeaf> = leaves
        .into_iter()
        .map(|(face_indices, is_solid)| BspLeaf {
            face_indices,
            bounds: Aabb {
                min: DVec3::ZERO,
                max: DVec3::ONE,
            },
            is_solid,
            defining_planes: Vec::new(),
        })
        .collect();

    BspTree {
        nodes: Vec::new(),
        leaves: bsp_leaves,
    }
}

// -- Fan triangulation tests --

#[test]
fn triangulate_triangle_produces_one_triangle() {
    let faces = vec![triangle_face()];
    let tree = make_tree_with_empty_leaves(vec![(vec![0], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    assert_eq!(section.faces.len(), 1);
    assert_eq!(
        section.indices.len(),
        3,
        "triangle should produce 3 indices"
    );
    assert_eq!(result.face_index_ranges[0].index_count, 3);
}

#[test]
fn triangulate_quad_produces_two_triangles() {
    let faces = vec![quad_face()];
    let tree = make_tree_with_empty_leaves(vec![(vec![0], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    assert_eq!(section.indices.len(), 6, "quad should produce 6 indices");
    assert_eq!(result.face_index_ranges[0].index_count, 6);

    // Verify fan pattern: (0,1,2), (0,2,3)
    assert_eq!(section.indices[0], 0);
    assert_eq!(section.indices[1], 1);
    assert_eq!(section.indices[2], 2);
    assert_eq!(section.indices[3], 0);
    assert_eq!(section.indices[4], 2);
    assert_eq!(section.indices[5], 3);
}

#[test]
fn triangulate_pentagon_produces_three_triangles() {
    let faces = vec![pentagon_face()];
    let tree = make_tree_with_empty_leaves(vec![(vec![0], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    assert_eq!(
        section.indices.len(),
        9,
        "pentagon should produce 9 indices"
    );
    assert_eq!(result.face_index_ranges[0].index_count, 9);
}

#[test]
fn triangulate_hexagon_produces_four_triangles() {
    let faces = vec![hexagon_face()];
    let tree = make_tree_with_empty_leaves(vec![(vec![0], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    assert_eq!(
        section.indices.len(),
        12,
        "hexagon should produce 12 indices"
    );
    assert_eq!(result.face_index_ranges[0].index_count, 12);

    // Fan pattern: (0,1,2), (0,2,3), (0,3,4), (0,4,5)
    for tri in 0..4 {
        let base = tri * 3;
        assert_eq!(
            section.indices[base], 0,
            "triangle {tri} should fan from v0"
        );
        assert_eq!(section.indices[base + 1], (tri + 1) as u32);
        assert_eq!(section.indices[base + 2], (tri + 2) as u32);
    }
}

// -- Index validity --

#[test]
fn indices_are_in_bounds() {
    let faces = vec![quad_face(), pentagon_face()];
    let tree = make_tree_with_empty_leaves(vec![(vec![0, 1], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    let vertex_count = section.vertices.len() as u32;
    for &idx in &section.indices {
        assert!(
            idx < vertex_count,
            "index {idx} out of bounds (vertex count: {vertex_count})"
        );
    }
}

// -- Face metadata completeness --

#[test]
fn face_index_counts_sum_to_total_indices() {
    let faces = vec![
        triangle_face(),
        quad_face(),
        pentagon_face(),
        hexagon_face(),
    ];
    let tree = make_tree_with_empty_leaves(vec![(vec![0, 1, 2, 3], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    let sum: u32 = result.face_index_ranges.iter().map(|r| r.index_count).sum();
    assert_eq!(sum, section.indices.len() as u32);
}

// -- Vertex positions passthrough --

#[test]
fn vertex_positions_pass_through_unchanged_from_the_least_corner() {
    let faces = vec![Face {
        vertices: vec![
            DVec3::new(-2.0, 3.0, -1.0),
            DVec3::new(-5.0, 6.0, -4.0),
            DVec3::new(-8.0, 9.0, -7.0),
        ],
        normal: DVec3::Y,
        distance: 0.0,
        texture: "test".to_string(),
        tex_projection: default_projection(),
        brush_index: 0,
        source_side: Default::default(),
    }];
    let tree = make_tree_with_empty_leaves(vec![(vec![0], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    // The positions pass through exactly, rotated to start at the least
    // corner with the winding kept.
    let positions: Vec<[f32; 3]> = section.vertices.iter().map(|v| v.position).collect();
    assert_eq!(
        positions,
        [[-8.0, 9.0, -7.0], [-2.0, 3.0, -1.0], [-5.0, 6.0, -4.0]]
    );
}

// -- Leaf ordering --

#[test]
fn faces_ordered_by_empty_leaf() {
    let faces = vec![triangle_face(), quad_face(), pentagon_face()];
    let tree = make_tree_with_empty_leaves(vec![
        (vec![0], false),    // empty leaf 0
        (vec![1, 2], false), // empty leaf 1
    ]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    assert_eq!(section.faces.len(), 3);
    assert_eq!(section.faces[0].leaf_index, 0);
    assert_eq!(section.faces[1].leaf_index, 1);
    assert_eq!(section.faces[2].leaf_index, 1);
}

#[test]
fn solid_leaves_skipped_in_geometry() {
    let faces = vec![triangle_face(), quad_face(), pentagon_face()];
    // Leaf 0: solid (face 0 -- skipped)
    // Leaf 1: empty (faces 1, 2 -- raw BSP index 1)
    let tree = make_tree_with_empty_leaves(vec![
        (vec![0], true),     // BSP leaf 0: solid -- skipped
        (vec![1, 2], false), // BSP leaf 1: empty
    ]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    // Only faces from the empty leaf should appear, with raw BSP index
    assert_eq!(section.faces.len(), 2);
    assert_eq!(section.faces[0].leaf_index, 1);
    assert_eq!(section.faces[1].leaf_index, 1);
}

#[test]
fn leaf_index_is_raw_bsp_index_not_sequential() {
    // BSP tree: solid, empty, solid, empty, empty
    // Raw BSP indices:  0(solid), 1(empty), 2(solid), 3(empty), 4(empty)
    // Sequential empty: -, 0, -, 1, 2
    //
    // Tree leaf ids (1, 3, 4) are preserved as runtime cell ids through
    // Cells / CellLocator / locate_cell; the pipeline's tree is the cell
    // view, whose leaves are cells.
    // leaf_index in FaceMeta must match these so the BVH leaf's cell_id
    // lines up with the visible-cell bitmask at runtime.
    let faces = vec![
        triangle_face(), // face 0 -> BSP leaf 1
        quad_face(),     // face 1 -> BSP leaf 3
        pentagon_face(), // face 2 -> BSP leaf 4
    ];
    let tree = make_tree_with_empty_leaves(vec![
        (vec![], true),   // BSP leaf 0: solid
        (vec![0], false), // BSP leaf 1: empty (face 0)
        (vec![], true),   // BSP leaf 2: solid
        (vec![1], false), // BSP leaf 3: empty (face 1)
        (vec![2], false), // BSP leaf 4: empty (face 2)
    ]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    assert_eq!(section.faces.len(), 3);
    // Must be raw BSP leaf indices, not sequential (0, 1, 2)
    assert_eq!(
        section.faces[0].leaf_index, 1,
        "should be raw BSP index 1, not sequential 0"
    );
    assert_eq!(
        section.faces[1].leaf_index, 3,
        "should be raw BSP index 3, not sequential 1"
    );
    assert_eq!(
        section.faces[2].leaf_index, 4,
        "should be raw BSP index 4, not sequential 2"
    );
}

#[test]
fn leaf_face_ranges_are_contiguous() {
    let faces = vec![
        triangle_face(),
        quad_face(),
        pentagon_face(),
        hexagon_face(),
    ];
    let tree = make_tree_with_empty_leaves(vec![
        (vec![0, 1], false), // empty leaf 0
        (vec![2, 3], false), // empty leaf 1
    ]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    // Empty leaf 0 faces should come before empty leaf 1 faces
    let last_leaf0_idx = section
        .faces
        .iter()
        .rposition(|f| f.leaf_index == 0)
        .unwrap();
    let first_leaf1_idx = section
        .faces
        .iter()
        .position(|f| f.leaf_index == 1)
        .unwrap();
    assert!(last_leaf0_idx < first_leaf1_idx);
}

// -- Empty input --

#[test]
fn empty_input_produces_empty_output() {
    let faces: Vec<Face> = Vec::new();
    let tree = BspTree {
        nodes: Vec::new(),
        leaves: Vec::new(),
    };
    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    assert!(section.vertices.is_empty());
    assert!(section.indices.is_empty());
    assert!(section.faces.is_empty());
    assert!(result.texture_names.names.is_empty());
}

// -- Every face produces at least one triangle --

#[test]
fn every_face_produces_triangles() {
    let faces = vec![
        triangle_face(),
        quad_face(),
        pentagon_face(),
        hexagon_face(),
    ];
    let tree = make_tree_with_empty_leaves(vec![(vec![0, 1, 2, 3], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());

    for (i, range) in result.face_index_ranges.iter().enumerate() {
        assert!(
            range.index_count >= 3,
            "face {i} has only {} indices (need at least 3)",
            range.index_count
        );
    }
}

// -- GeometrySection round-trip --

#[test]
fn geometry_section_round_trip() {
    let faces = vec![triangle_face(), quad_face(), pentagon_face()];
    let tree = make_tree_with_empty_leaves(vec![(vec![0], false), (vec![1, 2], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;
    let bytes = section.to_bytes();
    let restored = GeometrySection::from_bytes(&bytes).unwrap();

    assert_eq!(*section, restored);
}

// -- Texture name deduplication --

#[test]
fn texture_names_deduplicated() {
    let mut face_a = triangle_face();
    face_a.texture = "metal/floor".to_string();
    let mut face_b = quad_face();
    face_b.texture = "concrete/wall".to_string();
    let mut face_c = pentagon_face();
    face_c.texture = "metal/floor".to_string(); // duplicate

    let faces = vec![face_a, face_b, face_c];
    let tree = make_tree_with_empty_leaves(vec![(vec![0, 1, 2], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());

    assert_eq!(result.texture_names.names.len(), 2);
    assert_eq!(result.texture_names.names[0], "metal/floor");
    assert_eq!(result.texture_names.names[1], "concrete/wall");
}

#[test]
fn same_texture_gets_same_index() {
    let mut face_a = triangle_face();
    face_a.texture = "metal/floor".to_string();
    let mut face_b = quad_face();
    face_b.texture = "concrete/wall".to_string();
    let mut face_c = pentagon_face();
    face_c.texture = "metal/floor".to_string();

    let faces = vec![face_a, face_b, face_c];
    let tree = make_tree_with_empty_leaves(vec![(vec![0, 1, 2], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    // Face 0 and 2 share texture "metal/floor" -> index 0
    // Face 1 has "concrete/wall" -> index 1
    assert_eq!(section.faces[0].texture_index, 0);
    assert_eq!(section.faces[1].texture_index, 1);
    assert_eq!(section.faces[2].texture_index, 0);
}

// -- UV computation --

#[test]
fn vertices_have_uv_coordinates() {
    let faces = vec![triangle_face()];
    let tree = make_tree_with_empty_leaves(vec![(vec![0], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    // Every vertex should have finite UVs
    for vert in &section.vertices {
        assert!(vert.uv[0].is_finite(), "u should be finite");
        assert!(vert.uv[1].is_finite(), "v should be finite");
    }
}

#[test]
fn valve_projection_produces_nonzero_uvs() {
    // A face with Valve projection on non-axis-aligned axes should produce
    // non-zero UVs for vertices away from origin.
    let face = Face {
        vertices: vec![
            DVec3::new(0.0, 0.0, -2.54),   // 100 Quake units forward
            DVec3::new(-2.54, 0.0, -2.54), // 100 right, 100 forward
            DVec3::new(-2.54, 0.0, 0.0),   // 100 right
        ],
        normal: DVec3::Y,
        distance: 0.0,
        texture: "test_valve".to_string(),
        tex_projection: TextureProjection::Valve {
            u_axis: DVec3::new(1.0, 0.0, 0.0),
            u_offset: 0.0,
            v_axis: DVec3::new(0.0, 0.0, -1.0),
            v_offset: 0.0,
            scale_u: 1.0,
            scale_v: 1.0,
        },
        brush_index: 0,
        source_side: Default::default(),
    };

    let faces = vec![face];
    let tree = make_tree_with_empty_leaves(vec![(vec![0], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    // At least one vertex should have non-zero UVs
    let has_nonzero = section
        .vertices
        .iter()
        .any(|v| v.uv[0].abs() > 0.01 || v.uv[1].abs() > 0.01);
    assert!(has_nonzero, "Valve projection should produce non-zero UVs");
}

#[test]
fn standard_projection_with_offset_produces_nonzero_uvs() {
    // A face with non-zero offsets and scale
    let face = Face {
        vertices: vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(2.54, 0.0, 0.0), // 100 Quake units in engine X
            DVec3::new(2.54, 2.54, 0.0),
            DVec3::new(0.0, 2.54, 0.0),
        ],
        normal: DVec3::NEG_Z,
        distance: 0.0,
        texture: "test_offset".to_string(),
        tex_projection: TextureProjection::Standard {
            u_offset: 32.0,
            v_offset: 16.0,
            angle: 0.0,
            scale_u: 1.0,
            scale_v: 1.0,
        },
        brush_index: 0,
        source_side: Default::default(),
    };

    let faces = vec![face];
    let tree = make_tree_with_empty_leaves(vec![(vec![0], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    // The vertex at origin should have UVs equal to the offsets (32, 16)
    let v0 = &section.vertices[0];
    assert!(
        (v0.uv[0] - 32.0).abs() < 0.01,
        "u at origin should be offset (32.0), got {}",
        v0.uv[0]
    );
    assert!(
        (v0.uv[1] - 16.0).abs() < 0.01,
        "v at origin should be offset (16.0), got {}",
        v0.uv[1]
    );
}

// -- Face → brush table --

// The table follows the leaf-ordered walk: one entry per output face,
// naming that face's source brush, with an exterior leaf's face absent.
#[test]
fn extract_geometry_with_brushes_names_each_output_faces_brush() {
    let faces: Vec<Face> = [("a", 3), ("b", 1), ("c", 2), ("d", 5)]
        .into_iter()
        .map(|(texture, brush_index)| Face {
            texture: texture.to_string(),
            brush_index,
            ..triangle_face()
        })
        .collect();
    let tree = make_tree_with_empty_leaves(vec![
        (vec![2, 0], false),
        (vec![3], false),
        (vec![1], false),
    ]);
    let exterior = HashSet::from([1]);

    let (result, face_brushes) = extract_geometry_with_brushes(&faces, &tree, &exterior);

    assert_eq!(face_brushes.len(), result.geometry.faces.len());
    let names = &result.texture_names.names;
    let sources: Vec<&str> = result
        .geometry
        .faces
        .iter()
        .map(|meta| names[meta.texture_index as usize].as_str())
        .collect();
    assert_eq!(sources, ["c", "a", "b"]);
    assert_eq!(face_brushes, [Some(2), Some(3), Some(1)]);
}

// The flag is the brush's, whatever the side wears, and it finds a face where
// the leaf walk put it.
#[test]
fn flag_see_through_faces_flags_every_face_of_a_see_through_brush() {
    let faces: Vec<Face> = [("grate", 3), ("wall", 1), ("trim", 3), ("wall", 2)]
        .into_iter()
        .map(|(texture, brush_index)| Face {
            texture: texture.to_string(),
            brush_index,
            ..triangle_face()
        })
        .collect();
    let tree = make_tree_with_empty_leaves(vec![(vec![1, 2], false), (vec![0, 3], false)]);
    let (mut result, face_brushes) = extract_geometry_with_brushes(&faces, &tree, &HashSet::new());
    assert_eq!(face_brushes, [Some(1), Some(3), Some(3), Some(2)]);

    result.flag_see_through_faces(&face_brushes, &[false, false, false, true]);
    let flags: Vec<bool> = (0..4).map(|face| result.is_see_through(face)).collect();
    assert_eq!(flags, [false, true, true, false]);

    result.flag_see_through_faces(&face_brushes, &[false; 4]);
    assert!(
        result.see_through.is_empty(),
        "an opaque map keeps no flags"
    );
}

// Each sub-face of a cut face takes its parent's brush; a face the cut
// emptied leaves no post-cut entry.
#[test]
fn remap_per_face_follows_the_cut_and_drops_an_emptied_face() {
    let remapped = remap_per_face(&[Some(4), Some(7), Some(9)], &[0..2, 2..2, 2..3]);
    assert_eq!(remapped, [Some(4), Some(4), Some(9)]);
}

// -- Coordinate transform round-trip --

#[test]
fn engine_to_quake_inverts_quake_to_engine() {
    let original = DVec3::new(100.0, -50.0, 75.0);
    let engine = DVec3::new(-original.y, original.z, -original.x);
    let recovered = engine_to_quake(engine);

    assert!(
        (recovered - original).length() < 1e-5,
        "round trip failed: {original} -> {engine} -> {recovered}"
    );
}

// -- Tangent-space basis tests --

#[test]
fn every_vertex_has_orthonormal_tangent_basis() {
    // A Z-facing face with Standard projection should produce
    // a well-formed tangent basis.
    let faces = vec![quad_face()];
    let tree = make_tree_with_empty_leaves(vec![(vec![0], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    for vert in &section.vertices {
        let n = vert.decode_normal();
        let t = vert.decode_tangent();

        // Normal is unit length
        let n_len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!(
            (n_len - 1.0).abs() < 0.01,
            "normal not unit length: {n_len}"
        );

        // Tangent is unit length
        let t_len = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        assert!(
            (t_len - 1.0).abs() < 0.01,
            "tangent not unit length: {t_len}"
        );

        // Normal and tangent are approximately perpendicular
        let dot = n[0] * t[0] + n[1] * t[1] + n[2] * t[2];
        assert!(
            dot.abs() < 0.05,
            "normal and tangent not perpendicular: dot={dot}"
        );

        // Bitangent (cross product) is unit length
        let bx = n[1] * t[2] - n[2] * t[1];
        let by = n[2] * t[0] - n[0] * t[2];
        let bz = n[0] * t[1] - n[1] * t[0];
        let b_len = (bx * bx + by * by + bz * bz).sqrt();
        assert!(
            (b_len - 1.0).abs() < 0.05,
            "bitangent not unit length: {b_len}"
        );
    }
}

#[test]
fn bitangent_sign_consistent_across_face() {
    let faces = vec![hexagon_face()];
    let tree = make_tree_with_empty_leaves(vec![(vec![0], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());
    let section = &result.geometry;

    // All vertices in a single face should have the same bitangent sign
    let first_sign = section.vertices[0].bitangent_sign();
    for vert in &section.vertices {
        assert_eq!(
            vert.bitangent_sign(),
            first_sign,
            "bitangent sign inconsistent within face"
        );
    }
}

#[test]
fn tangent_basis_for_axis_aligned_normals() {
    // Test faces with different axis-aligned normals.
    let normals = [
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Z,
        DVec3::NEG_Z,
    ];

    for normal in &normals {
        let face = Face {
            vertices: vec![
                DVec3::ZERO,
                DVec3::new(1.0, 0.0, 0.0),
                DVec3::new(1.0, 1.0, 0.0),
            ],
            normal: *normal,
            distance: 0.0,
            texture: "test".to_string(),
            tex_projection: default_projection(),
            brush_index: 0,
            source_side: Default::default(),
        };
        let faces = vec![face];
        let tree = make_tree_with_empty_leaves(vec![(vec![0], false)]);

        let result = extract_geometry(&faces, &tree, &no_exterior());

        for vert in &result.geometry.vertices {
            let n = vert.decode_normal();
            let t = vert.decode_tangent();

            let n_len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!(
                (n_len - 1.0).abs() < 0.01,
                "normal not unit for face normal {:?}: len={n_len}",
                normal
            );

            let t_len = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
            assert!(
                (t_len - 1.0).abs() < 0.01,
                "tangent not unit for face normal {:?}: len={t_len}",
                normal
            );

            let dot = n[0] * t[0] + n[1] * t[1] + n[2] * t[2];
            assert!(dot.abs() < 0.05, "n.t={dot} for face normal {:?}", normal);
        }
    }
}

#[test]
fn tangent_basis_with_valve_projection() {
    let face = Face {
        vertices: vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, -1.0),
        ],
        normal: DVec3::Y,
        distance: 0.0,
        texture: "test".to_string(),
        tex_projection: TextureProjection::Valve {
            u_axis: DVec3::new(1.0, 0.0, 0.0),
            u_offset: 0.0,
            v_axis: DVec3::new(0.0, 0.0, -1.0),
            v_offset: 0.0,
            scale_u: 1.0,
            scale_v: 1.0,
        },
        brush_index: 0,
        source_side: Default::default(),
    };

    let faces = vec![face];
    let tree = make_tree_with_empty_leaves(vec![(vec![0], false)]);

    let result = extract_geometry(&faces, &tree, &no_exterior());

    for vert in &result.geometry.vertices {
        let n = vert.decode_normal();
        let t = vert.decode_tangent();

        let dot = n[0] * t[0] + n[1] * t[1] + n[2] * t[2];
        assert!(
            dot.abs() < 0.05,
            "n.t not perpendicular with Valve projection: {dot}"
        );
    }
}
