//! Inert-light layer keys against cache history: a cut group's light edit and its revert
//! serve every member from one build, and an inert light whose partition entry was evicted
//! counts as live. Every warm build equals its cold build.
//! See: context/lib/build_pipeline.md §Build Cache (Lightmap — encoded layers)

use std::collections::BTreeSet;

use super::inert_light_tests::{
    X, assert_missed, based, remove, room_layers, room_lights, rooms, run_in, strip_lights,
    strip_run, strips, tinted, verdicts, warm_equals_cold,
};
use super::warm_diff_tests::{Quad, geometry_of};
use super::*;

const MASK: &str = "shadowmask_layer";
const PARTITION: &str = "lightmap_layer";

// The strips fixture's lights, in file order: F reaches only the far layer;
// W sits below the strips, inert on every layer.
const F: usize = 2;
const W: usize = 3;

// Regression: an edit then its revert served a cut group from two builds.
// F, live on the far layer alone, is re-tinted, then reverted with W
// re-tinted so the section memos miss and every layer is probed. The re-tint
// re-bakes the chain and files every member under a new key, overwriting no
// entry the base build filed; the revert serves all three members from the
// base build and none from the re-tint. Each build equals cold.
#[test]
fn a_cut_group_light_edit_then_its_revert_serves_every_member_from_one_build() {
    let quads = strips();
    let lights = strip_lights();
    let dir = super::fresh_cache_dir("inert_cut_group_revert");
    // Each build on a handle of its own, so its writes and uses are its own.
    let build = |edit: &[MapLight], case: &str| {
        let cache = StageCache::new(&dir).expect("create cut-group revert cache");
        let warm = warm_equals_cold(&cache, &quads, edit, strip_run, case);
        let written: BTreeSet<String> = cache.test_written_entries(MASK).into_iter().collect();
        (warm, written, cache.test_live_entry_names())
    };
    let (_, base, _) = build(&lights, "base");
    assert_eq!(base.len(), 3, "the base build files every member: {base:?}");

    let mut retinted = lights.clone();
    retinted[F] = tinted(lights[F].clone());
    let (warm, edited, _) = build(&retinted, "F re-tinted");
    let (near, middle, far) = (
        warm.placements[0].layer,
        warm.placements[1].layer,
        warm.placements[3].layer,
    );
    assert_missed(&warm, "F re-tinted", &[far], &[near, middle, far]);
    assert_eq!(edited.len(), 3, "the group re-bakes whole: {edited:?}");
    assert!(
        edited.is_disjoint(&base),
        "a group re-bake re-keys every member, overwriting no base entry: {edited:?} {base:?}"
    );

    let mut reverted = lights.clone();
    reverted[W] = tinted(lights[W].clone());
    let (warm, written, used) = build(&reverted, "F reverted, W re-tinted");
    assert_missed(&warm, "F reverted, W re-tinted", &[], &[]);
    assert!(written.is_empty(), "every member is served: {written:?}");
    let served: BTreeSet<String> = used
        .into_iter()
        .filter(|name| base.contains(name) || edited.contains(name))
        .collect();
    assert_eq!(served, base, "every member is served from the base build");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The file names of `light`'s partition entries on every layer it reaches,
/// keyed as the rooms bake keys them at the production pool edge.
fn partition_entries(quads: &[Quad], lights: &[MapLight], light: usize) -> Vec<String> {
    let mut geometry = geometry_of(quads);
    let static_lights = StaticBakedLights::from_lights(lights);
    let config = config(false);
    let prepared = lightmap_bake::prepare_atlas_within(
        &mut geometry,
        &static_lights,
        config.lightmap_density,
        &[],
        lightmap_bake::BlockOrdering::by_cell_id(config.direction_texel_scale),
        postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE,
        &BakeControl::unrestricted(),
    )
    .expect("fixture atlas prepares");
    let (_, primitives, _) = build_bvh(&geometry).expect("fixture BVH builds");
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    (0..prepared.layer_count)
        .filter_map(|layer| {
            lightmap_layer::test_partition_key(
                &lights[light],
                &shared,
                &primitives,
                &geometry,
                config.lightmap_density,
                test_args().soft_shadow_samples,
                false,
                layer,
            )
        })
        .map(|key| key.as_filename())
        .collect()
}

// Regression: an evicted partition's surviving verdict kept its light inert.
// X, inert on every room, loses its partition entries and keeps its
// verdicts. Re-tinted, it counts as live: every room misses in the lightmap
// and the ShadowmaskAtlas. Its re-baked partitions re-file their verdicts,
// and the next re-tint hits every room again. Each build equals cold.
#[test]
fn an_inert_light_whose_partition_entry_was_evicted_counts_as_live() {
    let quads = rooms(5.0);
    let lights = room_lights();
    let (dir, cache) = based("evicted_partition", &quads, &lights);
    let filed = verdicts(&cache).writes;
    let entries = partition_entries(&quads, &lights, X);
    assert_eq!(entries.len(), 3, "X reaches every room: {entries:?}");
    for name in &entries {
        std::fs::remove_file(dir.join(name)).expect("X's partition entry is stored");
    }

    let mut edit = lights.clone();
    edit[X] = tinted(lights[X].clone());
    let case = "X re-tinted, its partitions evicted";
    let warm = warm_equals_cold(&cache, &quads, &edit, run_in, case);
    let all = room_layers(&warm).to_vec();
    assert_missed(&warm, case, &all, &all);
    let read = verdicts(&cache);
    assert_eq!(read.read_hits, filed, "every verdict survived: {read:?}");
    assert_eq!(
        (cache.test_access(PARTITION).writes, read.writes),
        (entries.len(), entries.len()),
        "only X's partitions re-bake, and each re-files its verdict: {read:?}"
    );

    let mut again = lights.clone();
    again[X].color = [0.9, 0.2, 0.2];
    let warm = warm_equals_cold(&cache, &quads, &again, run_in, "X re-tinted again");
    assert_missed(&warm, "X re-tinted again", &[], &[]);
    remove(&dir, cache);
}
