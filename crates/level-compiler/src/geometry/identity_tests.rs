// Stable face identity and canonical corner order on hand-built faces:
// every rotation of one polygon, coincident faces, and triangle ids.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::HashSet;

use glam::DVec3;

use super::*;
use crate::map_data::TextureProjection;
use crate::partition::{Aabb, BspLeaf};

/// A face's corners as emitted, in emission order, read back from its fan.
pub(crate) fn emitted_corners(geo: &GeometryResult, face: usize) -> Vec<[f32; 3]> {
    let range = geo.face_index_ranges[face];
    let section = &geo.geometry;
    let indices = &section.indices
        [range.index_offset as usize..(range.index_offset + range.index_count) as usize];
    let mut loop_indices = vec![indices[0], indices[1]];
    loop_indices.extend(indices.chunks(3).map(|tri| tri[2]));
    loop_indices
        .iter()
        .map(|&index| section.vertices[index as usize].position)
        .collect()
}

fn quad(corners: [[f64; 3]; 4], texture: &str) -> Face {
    let vertices: Vec<DVec3> = corners.iter().map(|&c| DVec3::from(c)).collect();
    Face {
        source_side: SourceSideDigest::of_polygon(&vertices),
        vertices,
        normal: DVec3::Y,
        distance: 0.0,
        texture: texture.to_string(),
        tex_projection: TextureProjection::default(),
        brush_index: 0,
    }
}

pub(crate) fn one_leaf(face_indices: Vec<usize>) -> BspTree {
    BspTree {
        nodes: Vec::new(),
        leaves: vec![BspLeaf {
            face_indices,
            bounds: Aabb {
                min: DVec3::splat(-10.0),
                max: DVec3::splat(10.0),
            },
            is_solid: false,
            defining_planes: Vec::new(),
        }],
    }
}

/// A floor quad wound so its normal points up (+Y), starting at `start`.
fn floor(start: usize, texture: &str) -> Face {
    let corners = [
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
    ];
    quad(std::array::from_fn(|k| corners[(start + k) % 4]), texture)
}

// Every rotation of one polygon emits the same vertices in the same order,
// starting at its least corner, with its winding kept.
#[test]
fn every_rotation_of_a_face_emits_its_least_corner_first() {
    let emitted: Vec<GeometryResult> = (0..4)
        .map(|start| {
            extract_geometry(
                &[floor(start, "floor")],
                &one_leaf(vec![0]),
                &HashSet::new(),
            )
        })
        .collect();
    for geo in &emitted {
        assert_eq!(geo.geometry.vertices, emitted[0].geometry.vertices);
        assert_eq!(geo.geometry.indices, emitted[0].geometry.indices);
        assert_eq!(geo.face_ids, emitted[0].face_ids);
    }
    let corners = emitted_corners(&emitted[0], 0);
    assert_eq!(corners[0], [0.0, 0.0, 0.0], "starts at the least corner");
    assert_eq!(corners[1], [0.0, 0.0, 1.0], "keeps the authored winding");
}

// RW-5: coincident faces with different textures are different faces: they
// share the geometry part and differ in the variant. Coincident faces alike
// in every way are interchangeable and still get distinct ids, numbered by
// occurrence.
#[test]
fn coincident_faces_take_distinct_ids() {
    let faces = [floor(0, "a"), floor(2, "b"), floor(1, "a")];
    let geo = extract_geometry(&faces, &one_leaf(vec![0, 1, 2]), &HashSet::new());
    let ids: HashSet<StableFaceId> = geo.face_ids.iter().copied().collect();
    assert_eq!(ids.len(), 3);
    assert!(
        geo.face_ids
            .iter()
            .all(|id| id.geometry == geo.face_ids[0].geometry)
    );

    // Which of the two equal faces is the first occurrence is traversal
    // order; the set of ids is not.
    let swapped = extract_geometry(&faces, &one_leaf(vec![2, 1, 0]), &HashSet::new());
    let swapped_ids: HashSet<StableFaceId> = swapped.face_ids.iter().copied().collect();
    assert_eq!(swapped_ids, ids);
    assert_eq!(
        swapped.face_ids[1], geo.face_ids[1],
        "the `b` face keeps its id"
    );
}

// A triangle's id is its face's id and its ordinal in the face's fan, found
// from the index-buffer offset a tracer reports.
#[test]
fn triangle_ids_name_the_face_and_the_fan_ordinal() {
    let faces = [floor(0, "a"), floor(0, "b")];
    let geo = extract_geometry(&faces, &one_leaf(vec![0, 1]), &HashSet::new());
    let expected = [
        (0, geo.face_ids[0], 0),
        (3, geo.face_ids[0], 1),
        (6, geo.face_ids[1], 0),
        (9, geo.face_ids[1], 1),
    ];
    for (offset, face, ordinal) in expected {
        assert_eq!(geo.triangle_id(offset), StableTriangleId { face, ordinal });
    }
}
