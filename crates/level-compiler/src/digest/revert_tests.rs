// Digest-once keys across builds: an edit then its revert, and an atlas-preparation-only edit.
// See: context/lib/build_pipeline.md §Build Cache (Key inputs)

use super::test_fixtures::{
    Build, REFLECTION_PROBE_LIGHTS, box_brush, compile_map, mover_light_gate_map, with_world_brush,
};

const DENSITY: &str = "0.25";

/// A pillar in the hall, away from the pool, and the same pillar moved 8
/// units along x.
const PILLAR: ([i32; 3], [i32; 3]) = ([600, -40, 0], [616, -24, 64]);
const MOVED_PILLAR: ([i32; 3], [i32; 3]) = ([608, -40, 0], [624, -24, 64]);

fn prl_bytes(build: &Build) -> Vec<u8> {
    std::fs::read(&build.prl).expect("the build wrote its PRL")
}

// AC Y2 (P12, P18): sections served from memos and the same sections built
// fresh fold the same digests, so after an edit and its revert every stage
// hits as on a no-op, the stages downstream of a served section (the
// reflection probes over ids 25, 27, 34 and 59, and the SH analysis over the
// direct SH section memo's id 35) included, and the revert equals a cold
// build. AC Y1: the edit itself still misses every stage that
// folds the moved geometry or a changed section's digest.
#[test]
fn an_edit_then_its_revert_hits_every_stage_as_a_no_op_does() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let base = with_world_brush(REFLECTION_PROBE_LIGHTS, &box_brush(PILLAR.0, PILLAR.1));
    let recoloured = REFLECTION_PROBE_LIGHTS.replacen(
        "\"_color\" \"255 255 255\"",
        "\"_color\" \"255 200 160\"",
        1,
    );
    assert_ne!(
        recoloured, REFLECTION_PROBE_LIGHTS,
        "the static light is recoloured"
    );
    let edited = with_world_brush(&recoloured, &box_brush(MOVED_PILLAR.0, MOVED_PILLAR.1));

    let cold = compile_map(root, "cold", &base, false, DENSITY);
    let first = compile_map(root, "first", &base, true, DENSITY);
    let no_op = compile_map(root, "no-op", &base, true, DENSITY);
    let edit = compile_map(root, "edit", &edited, true, DENSITY);
    let revert = compile_map(root, "revert", &base, true, DENSITY);

    for build in [&first, &no_op, &revert] {
        assert!(
            prl_bytes(build) == prl_bytes(&cold),
            "{}",
            build.prl.display()
        );
    }
    for stage in [
        "navmesh",
        "chunk_light_list",
        "sdf_atlas",
        "animated_lm_weight_maps",
        "sh_base_volume",
        "sh_analysis",
        "direct_sh_section",
        "reflection_probes",
    ] {
        assert!(
            no_op.logged(stage, "hit"),
            "{stage} hits a no-op: {:#?}",
            no_op.cache_lines
        );
        assert!(
            edit.logged(stage, "miss"),
            "{stage} misses the edit: {:#?}",
            edit.cache_lines
        );
    }
    assert_eq!(
        revert.cache_lines, no_op.cache_lines,
        "the revert's stages hit as a no-op's do"
    );
}

// AC Y1: an atlas-preparation-only edit (the lightmap density) misses the
// prepared-state reader, the animated weight maps, and hits the readers of
// the geometry from before the atlas: the navmesh, the chunk light list and
// the SDF atlas, which reads the uncut surface.
#[test]
fn a_density_edit_misses_the_prepared_readers_and_hits_the_pre_atlas_ones() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    // An sdf static light, so the build bakes the SDF atlas.
    let map = mover_light_gate_map().replacen(
        "\"_light_size\" \"0\"",
        "\"_light_size\" \"0\"\n\"_shadow_type\" \"sdf\"",
        1,
    );
    compile_map(root, "base", &map, true, DENSITY);
    let denser = compile_map(root, "denser", &map, true, "0.2");
    for stage in [
        "navmesh",
        "chunk_light_list",
        "sdf_atlas",
        "sh_analysis",
        "direct_sh_section",
    ] {
        assert!(
            denser.logged(stage, "hit"),
            "{stage} hits: {:#?}",
            denser.cache_lines
        );
    }
    assert!(
        denser.logged("animated_lm_weight_maps", "miss"),
        "the weight maps miss: {:#?}",
        denser.cache_lines
    );
}
