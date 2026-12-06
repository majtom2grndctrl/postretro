// The SDF stage keys the geometry it bakes: the pre-cut copy after a cut, the prepared state without one.
// See: context/lib/build_pipeline.md §Build Cache (SDF atlas)

use super::*;
use crate::bake_counters::counted;
use crate::digest::DigestSubject;
use crate::light_namespaces::StaticBakedLights;

// AC Y1: after a cut the SDF keys the pre-cut copy's surface, digested once,
// exactly the bytes the legacy key serialised, so a density edit that moves
// a cut still hits; without a cut it keys the prepared state's surface.
#[test]
fn the_sdf_keys_the_surface_it_bakes() {
    let fixture = crate::fixture_pipeline::load_fixture("test_animated_weight_maps_mixed");
    let mut geometry = fixture.geometry.clone();
    let static_lights = StaticBakedLights::from_lights(&fixture.lights);
    assert!(!static_lights.is_empty());
    // A small pool edge cuts the fixture's larger faces.
    let cut = crate::lightmap_bake::plan_cut_charts(
        &mut geometry,
        &static_lights,
        0.05,
        &[],
        16,
        crate::working_set::DEFAULT_MAX_BYTES,
        false,
    )
    .expect("the charts plan");
    let pre_cut = cut.pre_cut.expect("a face is cut");
    let prepared = crate::digest::LazyGeometryDigests::new(&geometry, GeometryState::Prepared);
    assert_ne!(
        pre_cut.geometry.vertices, geometry.geometry.vertices,
        "the cut adds vertices"
    );

    let (surface, counts) = counted(1, || sdf_surface(Some(&pre_cut), Some(&prepared)).unwrap());
    assert_eq!(
        counts
            .digests
            .of(DigestSubject::Geometry(GeometryState::PreCut)),
        1
    );
    let config = sdf_bake::SdfConfig::default();
    let tree = &fixture.full_tree;
    assert_eq!(
        sdf_bake::cache_key(&surface, tree, &config).as_filename(),
        sdf_bake::cache_key_of(&pre_cut, tree, &config).as_filename(),
    );
    assert_ne!(
        sdf_bake::cache_key(&surface, tree, &config).as_filename(),
        sdf_bake::cache_key(&prepared.get().unwrap().surface(), tree, &config).as_filename(),
    );
    // The surface digests are blake3 of the bytes the legacy key serialised
    // for positions and indices (`postcard` of each, in order).
    let positions: Vec<[f32; 3]> = pre_cut
        .geometry
        .vertices
        .iter()
        .map(|v| v.position)
        .collect();
    let legacy = |bytes: Vec<u8>| *blake3::hash(&bytes).as_bytes();
    assert_eq!(
        surface.positions.as_bytes(),
        &legacy(postcard::to_allocvec(&positions).unwrap())
    );
    assert_eq!(
        surface.indices.as_bytes(),
        &legacy(postcard::to_allocvec(&pre_cut.geometry.indices).unwrap())
    );

    let uncut = sdf_surface(None, Some(&prepared)).unwrap();
    assert_eq!(
        sdf_bake::cache_key(&uncut, tree, &config).as_filename(),
        sdf_bake::cache_key_of(&geometry, tree, &config).as_filename(),
    );
    assert!(sdf_surface(None, None).is_err());
}
