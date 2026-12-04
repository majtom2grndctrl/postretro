// Sub-face identity after the oversize cut: the id table follows the cut.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use super::*;

// The face → id table follows the cut: an uncut face keeps its id and each
// sub-face takes an id from its parent's and its own corners in fan order.
#[test]
fn cut_sub_faces_take_ids_from_their_parent_and_their_corners() {
    let before = floor_faces(&[
        &square(-5.0, -5.0, 1.0),
        &square(0.0, 0.0, 9.0),
        &square(20.0, 20.0, 1.0),
    ]);
    let parent_ids: Vec<_> = (0..3).map(|face| before.face_id(face)).collect();
    let (geometry, _, cut, _) = cut_square();
    assert_eq!(geometry.face_ids.len(), geometry.geometry.faces.len());
    for (parent, range) in cut.face_remap.iter().enumerate() {
        let ids = &geometry.face_ids[range.clone()];
        if range.len() == 1 && !cut.cut_parents.iter().any(|c| c.parent as usize == parent) {
            assert_eq!(ids, [parent_ids[parent]]);
        } else {
            for (face, id) in range.clone().zip(ids) {
                let corners = crate::geometry::identity_tests::emitted_corners(&geometry, face);
                assert_eq!(*id, parent_ids[parent].sub_face(&corners));
            }
        }
    }
    let distinct: std::collections::HashSet<_> = geometry.face_ids.iter().collect();
    assert_eq!(distinct.len(), geometry.face_ids.len());
}

/// The three floor squares with the 9 m middle square cut at chart pitch
/// `pitch` (metres per texel) and a 64-texel test pool edge.
fn cut_at_pitch(pitch: f32) -> GeometryResult {
    let mut geometry = floor_faces(&[
        &square(-5.0, -5.0, 1.0),
        &square(0.0, 0.0, 9.0),
        &square(20.0, 20.0, 1.0),
    ]);
    let mut charts = plan_charts(&geometry, pitch, &[]).unwrap();
    let cuts = plan_face_cuts(&charts, 64);
    assert_eq!(cuts.len(), 1, "pitch {pitch}: the middle square cuts");
    apply_face_cuts(&mut geometry, &mut charts, &cuts);
    geometry
}

fn corners_by_id(
    geometry: &GeometryResult,
) -> std::collections::BTreeMap<crate::geometry::StableFaceId, Vec<[f32; 3]>> {
    (0..geometry.face_index_ranges.len())
        .map(|face| {
            (
                geometry.face_id(face),
                crate::geometry::identity_tests::emitted_corners(geometry, face),
            )
        })
        .collect()
}

// A sub-face's id names its corners. The cut lines follow the chart pitch,
// so the same face cut at another pitch (a `_lightmap_scale` or density
// edit) moves its pieces: two at 0.1 m, three at 0.07 m. A piece whose
// corners moved takes a new id, an id both cuts emit names the same
// corners in both, and the moved pieces are the changed set a warm diff
// re-traces against.
#[test]
fn a_recut_that_moves_a_piece_gives_it_a_new_id_and_a_place_in_the_changed_set() {
    let (coarse, fine) = (cut_at_pitch(0.1), cut_at_pitch(0.07));
    let (coarse_ids, fine_ids) = (corners_by_id(&coarse), corners_by_id(&fine));
    assert_eq!(coarse_ids.len(), coarse.face_index_ranges.len());
    assert_eq!(fine_ids.len(), fine.face_index_ranges.len());
    for (id, corners) in &fine_ids {
        if let Some(before) = coarse_ids.get(id) {
            assert_eq!(corners, before, "an id both cuts emit names one polygon");
        }
    }
    let moved: Vec<_> = fine_ids
        .iter()
        .filter(|(_, corners)| !coarse_ids.values().any(|before| before == *corners))
        .map(|(id, _)| *id)
        .collect();
    assert!(!moved.is_empty(), "the finer pitch moves the cut");

    let (before, after) = (
        crate::reach_geometry::triangle_boxes(&coarse),
        crate::reach_geometry::triangle_boxes(&fine),
    );
    let extent = crate::reach_geometry::extent(&before).max(crate::reach_geometry::extent(&after));
    let changed = crate::reach_geometry::ChangedTriangles::between(&before, &after, extent);
    for id in &moved {
        assert!(
            changed.added_faces().contains(id),
            "a moved piece is in the changed set"
        );
    }
    // The two small squares, uncut and unmoved, stay out of it.
    for face in [0, coarse.face_index_ranges.len() - 1] {
        assert!(!changed.added_faces().contains(&coarse.face_id(face)));
    }
}
