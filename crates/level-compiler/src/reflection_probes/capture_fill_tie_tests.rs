// The fill's nearest-face tie: it names one face by stable id whatever the face numbering and visit order.
// See: context/lib/resource_management.md §5.2 (Exclusion: Ties)

use glam::{DVec3, Vec3};

use super::*;
use crate::bvh_build::build_bvh;
use crate::reflection_probes::hit::SceneTracer;
use crate::reflection_probes::reflection_probes_test_fixtures::{seam_triangles, triangle_faces};

// A point on the seam two faces share lies on both, at distance 0: a tie.
// In either face numbering, and either visit order, the winner is the same
// triangle, the one of smaller stable face id.
#[test]
fn a_fill_tie_between_two_faces_names_one_by_stable_id_in_any_numbering() {
    let [near, far] = seam_triangles();
    let on_seam = DVec3::new(0.5, 0.0, 0.5);
    let mut winners = Vec::new();
    for triangles in [[near, far], [far, near]] {
        let geometry = triangle_faces(&triangles);
        let (bvh, primitives, _) = build_bvh(&geometry).unwrap();
        let tracer = SceneTracer::new(&bvh, &primitives, &geometry);
        for order in [[0u32, 1], [1, 0]] {
            let mut best = None;
            for face in order {
                nearest_on_face(&tracer, face, on_seam, (0, 0), &mut best);
            }
            let best = best.expect("a face point");
            assert_eq!(best.squared, 0.0, "the seam point lies on both");
            let expected = if geometry.face_id(0) < geometry.face_id(1) {
                0
            } else {
                1
            };
            assert_eq!(best.hit.face, expected, "{triangles:?}, visit {order:?}");
            winners.push(triangles[best.hit.face as usize]);
        }
    }
    let first: [Vec3; 3] = winners[0];
    assert!(winners.iter().all(|w| *w == first), "{winners:?}");
}
