// Digest-once keys across builds: an edit then its revert, with and without the entries that
// stand in for the newer memos, and an atlas-preparation-only edit.
// See: context/lib/build_pipeline.md §Build Cache (Key inputs)

use std::collections::BTreeSet;
use std::path::Path;

use super::test_fixtures::{
    Build, REFLECTION_PROBE_LIGHTS, box_brush, compile_map, mover_light_gate_map, remove_written,
    with_world_brush,
};
use crate::surface_radiance::{SH_BASE_VOLUME_STAGE_ID, SH_RAY_CHUNK_STAGE_ID};

const DENSITY: &str = "0.25";

/// A pillar in the hall, away from the pool, and the same pillar moved 8
/// units along x.
const PILLAR: ([i32; 3], [i32; 3]) = ([600, -40, 0], [616, -24, 64]);
const MOVED_PILLAR: ([i32; 3], [i32; 3]) = ([608, -40, 0], [624, -24, 64]);

/// The lightmap stage's memo ids, private to its module.
const LIGHTMAP_SECTION: &str = "lightmap_section";
const LIGHTMAP_LAYER_ENCODE: &str = "lightmap_layer_encode";
const LIGHTMAP_BLOCK: &str = "lightmap_block";
const LIGHTMAP_INERT_VERDICT: &str = "lightmap_inert_verdict";

fn prl_bytes(build: &Build) -> Vec<u8> {
    std::fs::read(&build.prl).expect("the build wrote its PRL")
}

/// The fixture with its static light recoloured.
fn recoloured() -> String {
    let recoloured = REFLECTION_PROBE_LIGHTS.replacen(
        "\"_color\" \"255 255 255\"",
        "\"_color\" \"255 200 160\"",
        1,
    );
    assert_ne!(
        recoloured, REFLECTION_PROBE_LIGHTS,
        "the static light is recoloured"
    );
    recoloured
}

/// A recolour and its revert, with the first build's `stand_ins` entries
/// removed before the revert.
struct Revert {
    first: Build,
    revert: Build,
}

/// Build cold, then a first cached build, then the static light recoloured;
/// remove every `stand_ins` entry the first build wrote, then revert. The
/// first build and the revert each equal cold, and the edit does not.
fn recolour_then_revert_without(root: &Path, stand_ins: &[&str]) -> Revert {
    let cold = compile_map(root, "cold", REFLECTION_PROBE_LIGHTS, false, DENSITY);
    let first = compile_map(root, "first", REFLECTION_PROBE_LIGHTS, true, DENSITY);
    let edit = compile_map(root, "edit", &recoloured(), true, DENSITY);
    for &stage in stand_ins {
        assert!(
            remove_written(root, &first, stage) > 0,
            "the first build filed {stage} entries"
        );
    }
    let revert = compile_map(root, "revert", REFLECTION_PROBE_LIGHTS, true, DENSITY);
    assert!(
        prl_bytes(&first) == prl_bytes(&cold),
        "the first build equals cold"
    );
    assert!(
        prl_bytes(&edit) != prl_bytes(&cold),
        "the recolour changes the level"
    );
    assert!(
        prl_bytes(&revert) == prl_bytes(&cold),
        "the revert equals cold"
    );
    Revert { first, revert }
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
    let edited = with_world_brush(&recoloured(), &box_brush(MOVED_PILLAR.0, MOVED_PILLAR.1));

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

// AC Y2 (P12, P18) for the SH ray-chunk memo. On a revert the gathered
// volume's hit stands in for every chunk entry, so the revert above reads
// none. With the first build's volume entry gone, the revert gathers the SH
// base again over its records: every chunk entry it consults is one the
// first build filed for the same records and source, so each hits and none
// is filed again. The revert equals cold.
#[test]
fn a_revert_with_its_volume_entry_gone_hits_every_ray_chunk() {
    let root = tempfile::tempdir().unwrap();
    let Revert { first, revert } =
        recolour_then_revert_without(root.path(), &[SH_BASE_VOLUME_STAGE_ID]);
    assert!(
        first.access(SH_RAY_CHUNK_STAGE_ID).writes > 0,
        "the first build filed ray chunks"
    );
    let volume = revert.access(SH_BASE_VOLUME_STAGE_ID);
    assert!(
        volume.read_attempts > 0 && volume.read_hits == 0,
        "the revert's volume misses: {volume:?}"
    );
    let chunks = revert.access(SH_RAY_CHUNK_STAGE_ID);
    assert!(
        chunks.read_attempts > 0 && chunks.read_hits == chunks.read_attempts && chunks.writes == 0,
        "every ray chunk the revert consults hits: {chunks:?}"
    );
}

// AC Y2 (P12, P18) for the lightmap block memo and the inert verdicts. On a
// revert the lightmap section memo's hit stands in for every layer and block
// entry. With the first build's section and layer entries gone, the revert
// folds every layer again: every block it closes hits an entry the first
// build filed, and every partition's verdict reads back, none filed again.
// The verdicts read rebuild each layer's key, so the revert files every
// layer under the name the first build filed it under. The revert equals
// cold.
#[test]
fn a_revert_with_its_layer_entries_gone_hits_every_block_and_verdict() {
    let root = tempfile::tempdir().unwrap();
    let Revert { first, revert } =
        recolour_then_revert_without(root.path(), &[LIGHTMAP_SECTION, LIGHTMAP_LAYER_ENCODE]);
    let section = revert.access(LIGHTMAP_SECTION);
    assert!(
        section.read_attempts > 0 && section.read_hits == 0,
        "the revert's lightmap section misses: {section:?}"
    );
    for stage in [LIGHTMAP_BLOCK, LIGHTMAP_INERT_VERDICT] {
        assert!(
            first.access(stage).writes > 0,
            "the first build filed {stage} entries"
        );
        let access = revert.access(stage);
        assert!(
            access.read_attempts > 0
                && access.read_hits == access.read_attempts
                && access.writes == 0,
            "every {stage} entry the revert consults hits: {access:?}"
        );
    }
    let layers = |build: &Build| -> BTreeSet<String> {
        build.written(LIGHTMAP_LAYER_ENCODE).into_iter().collect()
    };
    assert_eq!(
        layers(&revert),
        layers(&first),
        "the revert files every layer under the first build's key"
    );
}
