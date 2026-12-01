// Sub-face identity after the oversize cut: the id table follows the cut.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use super::*;

// The face → id table follows the cut: an uncut face keeps its id and each
// sub-face takes its parent's id with its rank among the emitted pieces.
#[test]
fn cut_sub_faces_take_their_parents_id_and_rank() {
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
            for (rank, id) in ids.iter().enumerate() {
                assert_eq!(*id, parent_ids[parent].sub_face(rank as u32));
            }
        }
    }
    let distinct: std::collections::HashSet<_> = geometry.face_ids.iter().collect();
    assert_eq!(distinct.len(), geometry.face_ids.len());
}
