// What becomes of one cell pair's openings at the small end: which polygons
// the pair's portals keep, and which the loader could not take.

use super::*;

/// Kilometres out, where `f32` positions step by a quarter millimetre.
const FAR_M: f64 = 4000.0;

/// A box `width` × `height` metres on the plane z = 0, at `corner`.
fn opening(corner: DVec3, width: f64, height: f64) -> Vec<DVec3> {
    vec![
        corner,
        corner + DVec3::X * width,
        corner + DVec3::new(width, height, 0.0),
        corner + DVec3::Y * height,
    ]
}

#[test]
fn a_polygon_the_loader_would_refuse_is_dropped_and_the_pairs_others_stay() {
    let corner = DVec3::new(FAR_M, 0.0, 0.0);
    // Above clipping dust, but under half an f32 step wide: stored, its two
    // long edges fall together.
    let sliver = opening(corner + DVec3::X * 4.0, 1.0e-4, 0.02);
    assert!(polygon_area(&sliver) > PORTAL_DUST_AREA_M2);
    assert!(!loads(&sliver), "precondition: the loader refuses it");
    assert!(pair_polygons(std::slice::from_ref(&sliver), DVec3::Z).is_empty());

    let doorway = opening(corner, 1.0, 2.0);
    let polygons = pair_polygons(&[sliver, doorway.clone()], DVec3::Z);
    assert_eq!(polygons.len(), 1);
    assert_eq!(polygon_area(&polygons[0]), polygon_area(&doorway));
    assert!(loads(&polygons[0]));

    let portals: Vec<Portal> = polygons
        .into_iter()
        .map(|polygon| Portal {
            polygon,
            front_leaf: 0,
            back_leaf: 1,
        })
        .collect();
    let written = crate::pack::encode_portals(&portals).expect("the build succeeds");
    assert_eq!(written.portals.len(), 1);
    assert!(portal_polygon_is_usable(&written.vertices), "it loads");
}

#[test]
fn a_pairs_small_openings_share_one_polygon_covering_each() {
    let small = [0.0, 0.4, 0.8].map(|x| opening(DVec3::X * x, 0.1, 0.05));
    let polygons = pair_polygons(&small, DVec3::Z);
    assert_eq!(polygons.len(), 1);
    let area = polygon_area(&polygons[0]);
    assert!((area - 0.9 * 0.05).abs() < 1.0e-12 && area < OWN_PORTAL_AREA_M2);
}

#[test]
fn clipping_dust_gets_no_portal() {
    let dust = opening(DVec3::ZERO, 1.0e-7, 1.0);
    assert!(pair_polygons(&[dust], DVec3::Z).is_empty());
}
