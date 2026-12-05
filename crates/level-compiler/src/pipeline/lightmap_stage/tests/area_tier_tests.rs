//! Area-light reach tiers through the fused stage: an area light whose reach its
//! intensity derives keys, traces and identifies its partitions on a reach tier, so
//! an intensity edit within the tier re-partitions nothing and one crossing it
//! re-partitions; every layer key folds the exact reach, so the bytes never move.
//! Every warm build equals its cold build.
//! See: context/lib/build_pipeline.md §Build Cache (Lightmap — per-light, per-atlas-layer partitions)

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::layer_memo_tests::{Baked, Run, bake};
use super::warm_diff_tests::{Quad, floor};
use super::*;
use crate::area_light::derived_reach;
use crate::area_light::test_lights::{area_light, ceiling_panel};
use crate::lightmap_layer::{assemble_layer, decode_partition, test_partition_key};
use crate::pipeline::lightmap_stage::inert_verdicts::INERT_VERDICT_STAGE;
use crate::pipeline::lightmap_stage::light_tier::{REACH_TIER_RATIO, reach_tier_top};

const SECTION: &str = "lightmap_section";
const PARTITION: &str = "lightmap_layer";
const DIRECTORY: &str = "lightmap_light";
const ENCODE: &str = "lightmap_layer_encode";

/// The panel: 0.5 m square, 3 m up over room 0's middle, emitting down.
const PANEL_AREA_M2: f64 = 0.25;

/// Base radiance: derived reach √(256 · 1.2 · 0.25) ≈ 8.76 m, in the √2 tier
/// whose top is 2^3.5 ≈ 11.31 m.
const BASE: f32 = 1.2;
/// Within the tier: reach ≈ 10.12 m, now reaching room 1's near edge.
const IN_TIER: f32 = 1.6;
/// Past the tier: reach ≈ 12.65 m, in the tier topped at 16 m.
const CROSSING: f32 = 2.5;

/// Three rooms, each a bake layer of its own:
/// - room 0 (cell 0), a 12 m floor under the panel, wholly within its reach;
/// - room 1 (cell 1), a 12 m floor whose nearest point lies 9.25 m from the
///   panel: past the base reach, inside its tier;
/// - room 2 (cell 2), a 12 m floor 6 m up, facing away from the panel below
///   it: in range, seeing nothing.
fn rooms() -> Vec<Quad> {
    vec![
        floor(0.0, 0.0, 12.0, 12.0, 0.0, 0),
        floor(15.0, 0.0, 12.0, 12.0, 0.0, 1),
        floor(0.0, 13.0, 12.0, 12.0, 6.0, 2),
    ]
}

/// The panel at radiance `intensity`, its reach `reach` or derived.
fn panel(intensity: f32, reach: Option<f32>) -> MapLight {
    area_light(
        vec![ceiling_panel([5.75, 6.25], [5.75, 6.25], 3.0)],
        intensity,
        reach,
    )
}

/// The derived reach at `intensity` and its √2 tier's top.
fn reach_and_tier(intensity: f32) -> (f32, f32) {
    let reach = derived_reach(f64::from(intensity), PANEL_AREA_M2) as f32;
    (reach, reach_tier_top(reach, REACH_TIER_RATIO))
}

fn run_in(cache: Option<&StageCache>) -> Run<'_> {
    Run {
        cache,
        selection: &[],
        pool_edge: None,
        penumbra_floor: false,
    }
}

fn fresh_dir(label: &str) -> PathBuf {
    super::fresh_cache_dir(&format!("area_tier_{label}"))
}

/// A cache holding one build of the rooms under `light`.
fn based(label: &str, light: &MapLight) -> (PathBuf, StageCache) {
    let dir = fresh_dir(label);
    let cache = StageCache::new(&dir).expect("create area-tier cache");
    bake(&rooms(), std::slice::from_ref(light), run_in(Some(&cache)));
    (dir, cache)
}

fn remove(dir: &Path, cache: StageCache) {
    drop(cache);
    let _ = std::fs::remove_dir_all(dir);
}

/// Bake the rooms under `light` warm through `cache` (its accesses cleared
/// first) and cold, assert they are equal, and return the warm build.
fn warm_equals_cold(cache: &StageCache, light: &MapLight, case: &str) -> Baked {
    cache.clear_test_accesses();
    let lights = std::slice::from_ref(light);
    let warm = bake(&rooms(), lights, run_in(Some(cache)));
    let cold = bake(&rooms(), lights, run_in(None));
    warm.assert_equals(&cold, case);
    warm
}

/// Each room's bake layer, by room; the rooms sit on distinct layers.
fn room_layers(baked: &Baked) -> [u32; 3] {
    let layers = [
        baked.placements[0].layer,
        baked.placements[1].layer,
        baked.placements[2].layer,
    ];
    assert_eq!(baked.layer_count, 3, "one bake layer per room");
    assert_eq!(
        layers.iter().collect::<BTreeSet<_>>().len(),
        3,
        "each room has a bake layer of its own: {layers:?}"
    );
    layers
}

/// The lightmap layers whose encode memo missed; every layer must have been
/// probed.
fn encode_missed(baked: &Baked, case: &str) -> BTreeSet<u32> {
    let probed: BTreeSet<u32> = baked.encode_hits.iter().map(|(layer, _)| *layer).collect();
    assert_eq!(
        probed,
        (0..baked.layer_count).collect(),
        "{case}: every lightmap layer is probed once: {:?}",
        baked.encode_hits
    );
    baked
        .encode_hits
        .iter()
        .filter(|(_, hit)| !hit)
        .map(|(layer, _)| *layer)
        .collect()
}

/// The rooms' layers, by room index in `rooms`, as a set.
fn layers_of(layers: [u32; 3], rooms: &[usize]) -> BTreeSet<u32> {
    rooms.iter().map(|&room| layers[room]).collect()
}

/// The build hit everything: no partition, directory, verdict, layer or
/// section entry written, and the section memo served.
fn assert_all_hit(cache: &StageCache, case: &str) {
    for stage in [PARTITION, DIRECTORY, INERT_VERDICT_STAGE, ENCODE, SECTION] {
        let access = cache.test_access(stage);
        assert_eq!(access.writes, 0, "{case}: {stage} wrote: {access:?}");
    }
    let section = cache.test_access(SECTION);
    assert!(
        section.read_hits > 0,
        "{case}: the section memo serves: {section:?}"
    );
}

/// Partitions and the light's directory hit: none written, every read served.
fn assert_partitions_hit(cache: &StageCache, case: &str) {
    let partitions = cache.test_access(PARTITION);
    assert!(
        partitions.read_attempts > 0,
        "{case}: partitions are read: {partitions:?}"
    );
    assert_eq!(
        partitions.read_hits, partitions.read_attempts,
        "{case}: every partition read hits: {partitions:?}"
    );
    assert_eq!(
        partitions.writes, 0,
        "{case}: no partition is re-traced: {partitions:?}"
    );
    let directory = cache.test_access(DIRECTORY);
    assert_eq!(
        directory.writes, 0,
        "{case}: the light directory hits: {directory:?}"
    );
}

// The fixture's premise: the base reach stops short of room 1, its tier
// passes it, the in-tier intensity keeps the tier and the crossing one does
// not; and the tier lies on a world grid, never relative to the light.
#[test]
fn the_fixture_places_room_one_between_the_base_reach_and_its_tier_top() {
    let (base_reach, base_tier) = reach_and_tier(BASE);
    let (in_tier_reach, in_tier_tier) = reach_and_tier(IN_TIER);
    let (crossing_reach, crossing_tier) = reach_and_tier(CROSSING);
    // Room 1's nearest point lies (8.75, 3) metres off the panel's edge.
    let room_one = (8.75f32 * 8.75 + 3.0 * 3.0).sqrt();
    assert!(base_reach < room_one && room_one < base_tier);
    assert!(room_one < in_tier_reach);
    assert_eq!(in_tier_tier, base_tier, "{in_tier_reach} keeps the tier");
    assert!(crossing_reach > base_tier && crossing_tier > base_tier);
    assert_eq!(reach_tier_top(8.0, 2.0), 8.0, "a grid point is its own top");
    assert_eq!(reach_tier_top(8.001, 2.0), 16.0);
    assert_eq!(reach_tier_top(0.3, 2.0), 0.5, "a short reach tiers down");
    assert_eq!(
        reach_tier_top(0.0, REACH_TIER_RATIO),
        0.0,
        "no reach, no tier"
    );
    for reach in [0.01f32, 0.7, 1.0, 3.3, 8.76, 1000.0] {
        let top = reach_tier_top(reach, REACH_TIER_RATIO);
        assert!(top >= reach, "{reach}: tier top {top} holds it");
        assert!(
            f64::from(top) < f64::from(reach) * REACH_TIER_RATIO * (1.0 + 1e-6),
            "{reach}: tier top {top} is the least grid point above it"
        );
        assert_eq!(
            reach_tier_top(top, REACH_TIER_RATIO),
            top,
            "{reach}: a tier top is its own top"
        );
    }
}

// T1 (pin P21) and K5's in-tier clause: an intensity edit within the tier
// hits every partition and the light directory, misses exactly the layers
// where the light has a visible stored record (room 0, and room 1, whose
// records lie past the base reach), hits room 2, which it reaches and sees
// nothing of, and equals cold.
#[test]
fn an_in_tier_intensity_edit_hits_its_partitions_and_directory_and_equals_cold() {
    let (dir, cache) = based("in_tier", &panel(BASE, None));
    let warm = warm_equals_cold(&cache, &panel(IN_TIER, None), "in-tier intensity edit");
    let layers = room_layers(&warm);
    assert_partitions_hit(&cache, "in-tier intensity edit");
    assert_eq!(
        encode_missed(&warm, "in-tier intensity edit"),
        layers_of(layers, &[0, 1]),
        "the edit misses the layers holding a visible stored record"
    );
    remove(&dir, cache);
}

// T1 (pin P21) and K5's crossing clause: an intensity edit past the tier
// re-partitions, misses every layer the light reaches (room 2 included,
// whose new partition holds no verdict yet), equals cold, and the next
// no-op hits them all. Reverting it then hits every partition, directory
// and layer entry the base build wrote.
#[test]
fn a_tier_crossing_edit_re_partitions_and_its_revert_hits_the_base_entries() {
    let base = panel(BASE, None);
    let (dir, cache) = based("crossing", &base);
    let crossed = warm_equals_cold(&cache, &panel(CROSSING, None), "tier-crossing edit");
    let layers = room_layers(&crossed);
    let partitions = cache.test_access(PARTITION);
    assert!(
        partitions.writes >= 3,
        "the crossing re-partitions every reached layer: {partitions:?}"
    );
    let directory = cache.test_access(DIRECTORY);
    assert!(
        directory.writes > 0,
        "the crossing files a new directory: {directory:?}"
    );
    assert_eq!(
        encode_missed(&crossed, "tier-crossing edit"),
        layers_of(layers, &[0, 1, 2]),
        "the crossing misses every layer it reaches"
    );

    warm_equals_cold(&cache, &panel(CROSSING, None), "no-op after the crossing");
    assert_all_hit(&cache, "no-op after the crossing");

    warm_equals_cold(&cache, &base, "revert of the crossing");
    assert_all_hit(&cache, "revert of the crossing");
    remove(&dir, cache);
}

// T1 (pin P21): an area light with `_falloff_range` keys its partitions on
// that reach, so the same intensity edit, which would cross a derived
// reach's tier, already hits them.
#[test]
fn an_area_light_with_a_reach_override_hits_its_partitions_on_an_intensity_edit() {
    let (dir, cache) = based("override", &panel(BASE, Some(10.0)));
    let warm = warm_equals_cold(
        &cache,
        &panel(CROSSING, Some(10.0)),
        "override intensity edit",
    );
    let layers = room_layers(&warm);
    assert_partitions_hit(&cache, "override intensity edit");
    assert_eq!(
        encode_missed(&warm, "override intensity edit"),
        layers_of(layers, &[0, 1]),
        "the edit misses the layers it lights"
    );
    remove(&dir, cache);
}

// T3 (pin P23): at unchanged intensity, gaining a reach override equal to
// its tier's top keys the partitions and identity on the same value, so
// they hit, but moves the exact reach the remap applies: every layer the
// light lights misses, and the build equals cold. Removing the override
// misses them too and equals cold, from a cache that holds only the
// override's build. In the cache that still holds the build before the
// override, removing it is a revert, which equals cold and hits that
// build's entries (pin P18).
#[test]
fn a_reach_override_at_the_tier_top_added_or_removed_misses_every_lit_layer() {
    let derived = panel(BASE, None);
    let (_, tier) = reach_and_tier(BASE);
    let pinned = panel(BASE, Some(tier));

    let (dir, cache) = based("override_added", &derived);
    let added = warm_equals_cold(&cache, &pinned, "override at the tier top added");
    let layers = room_layers(&added);
    assert_partitions_hit(&cache, "override at the tier top added");
    assert_eq!(
        encode_missed(&added, "override at the tier top added"),
        layers_of(layers, &[0, 1]),
        "every layer the light lights misses"
    );
    assert_ne!(
        added.lightmap.to_bytes(),
        bake(&rooms(), std::slice::from_ref(&derived), run_in(None))
            .lightmap
            .to_bytes(),
        "the override moves the exact reach, so it changes the bytes"
    );
    warm_equals_cold(&cache, &derived, "override removed: a revert");
    assert_all_hit(&cache, "override removed: a revert");
    remove(&dir, cache);

    let (dir, cache) = based("override_removed", &pinned);
    let removed = warm_equals_cold(&cache, &derived, "override at the tier top removed");
    assert_partitions_hit(&cache, "override at the tier top removed");
    assert_eq!(
        encode_missed(&removed, "override at the tier top removed"),
        layers_of(layers, &[0, 1]),
        "every layer the light lights misses again"
    );
    remove(&dir, cache);
}

// T4: room 1's stored records lie only past the light's current reach,
// inside its tier. They are visible, so the light is live there: the cold
// remap keeps none of them, yet raising the intensity within the tier
// misses room 1's layer and equals cold.
#[test]
fn records_only_past_the_current_reach_inside_the_tier_keep_the_light_live() {
    let base = panel(BASE, None);
    let (dir, cache) = based("band_live", &base);
    let cold = bake(&rooms(), std::slice::from_ref(&base), run_in(None));
    let layers = room_layers(&cold);
    let room_one = layers[1];

    // The stored partition on room 1, filed under the tier view's key.
    let mut geometry = super::warm_diff_tests::geometry_of(&rooms());
    let static_lights = StaticBakedLights::from_lights(std::slice::from_ref(&base));
    // As the harness's bake prepares and keys it.
    let config = LightmapConfig {
        penumbra_floor: false,
        ..config(false)
    };
    let prepared = lightmap_bake::prepare_atlas_within(
        &mut geometry,
        &static_lights,
        config.lightmap_density,
        &[],
        lightmap_bake::BlockOrdering::by_cell_id(config.direction_texel_scale),
        postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE,
        &BakeControl::unrestricted(),
    )
    .expect("rooms prepare");
    let (_, primitives, _) = build_bvh(&geometry).expect("rooms BVH");
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let (_, tier) = reach_and_tier(BASE);
    let tier_view = MapLight {
        falloff_range: tier,
        ..base.clone()
    };
    let key = test_partition_key(
        &tier_view,
        &shared,
        &primitives,
        &geometry,
        config.lightmap_density,
        test_args().soft_shadow_samples,
        config.penumbra_floor,
        room_one,
    )
    .expect("the tier reaches room 1");
    let stored = decode_partition(&cache.get(&key).expect("room 1's partition is stored"))
        .expect("room 1's partition decodes");
    let visible = stored
        .iter()
        .flat_map(|chart| &chart.records.texels)
        .filter(|texel| texel.raw_visibility > 0.0)
        .count();
    assert!(visible > 0, "room 1 holds visible stored records");
    let charts: Vec<usize> = (0..prepared.charts.len())
        .filter(|&face| prepared.placements[face].layer == room_one)
        .collect();
    assert_eq!(stored.len(), charts.len(), "room 1's one floor chart");
    let remapped = assemble_layer(
        &base,
        &shared,
        room_one,
        charts
            .iter()
            .zip(&stored)
            .map(|(&face, chart)| (face, chart.records.texels.as_slice())),
    );
    assert!(
        remapped.texels.is_empty(),
        "the exact reach's remap keeps none of them"
    );

    let raised = warm_equals_cold(&cache, &panel(IN_TIER, None), "in-tier raise");
    assert!(
        encode_missed(&raised, "in-tier raise").contains(&room_one),
        "the light is live on room 1, so raising it misses that layer"
    );
    assert_partitions_hit(&cache, "in-tier raise");
    remove(&dir, cache);
}

// A tiered build traces more than an exact one and bakes the same bytes:
// the remap drops every record past the exact reach.
#[test]
fn a_tiered_build_traces_past_the_exact_reach_and_bakes_the_exact_bytes() {
    use crate::pipeline::lightmap_stage::light_tier::{ReachTiers, with_reach_tiers};
    let lights = [panel(BASE, None)];
    let exact = with_reach_tiers(ReachTiers::Exact, || bake(&rooms(), &lights, run_in(None)));
    let tiered = bake(&rooms(), &lights, run_in(None));
    tiered.assert_equals(&exact, "tiered against exact");
    assert!(
        tiered.traced > exact.traced,
        "the tier traces room 1's band: {} texels against {}",
        tiered.traced,
        exact.traced
    );
}

/// One fixture's fused bake with no cache and no reach cull: its sections'
/// bytes and the texels each layer light walked, by source index.
fn fixture_bake(
    fixture: &crate::fixture_pipeline::FixturePipeline,
) -> (Vec<u8>, Vec<u8>, Vec<(usize, u64)>) {
    let mut geometry = fixture.geometry.clone();
    let static_lights = StaticBakedLights::from_lights(&fixture.lights);
    let alpha_lights = AlphaLightsNs::from_lights(&fixture.lights);
    let config = config(false);
    let prepared =
        lightmap_bake::prepare_atlas(&mut geometry, &static_lights, config.lightmap_density, &[])
            .expect("fixture prepares");
    let (bvh, primitives, _) = build_bvh(&geometry).expect("fixture BVH");
    let progress = StageProgress::indeterminate();
    let control = BakeControl::new(Arc::new(Governor::new(usize::MAX, false)), &progress);
    let output = bake_fused_windowed(
        &test_args(),
        None,
        &control,
        &control,
        &mut geometry,
        &static_lights,
        &alpha_lights,
        None,
        &[],
        &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        &bvh,
        &primitives,
        &config,
        prepared,
        None,
        &PartitionWindow::default(),
    )
    .expect("fixture bakes");
    (
        output.lightmap.section.to_bytes(),
        output
            .shadowmask
            .as_ref()
            .map_or_else(Vec::new, ShadowmaskAtlasSection::to_bytes),
        output
            .locality
            .lights
            .iter()
            .map(|light| (light.source_index, light.retraced))
            .collect(),
    )
}

// The traced-texel report behind the tier ratio: per fixture with an area
// light whose reach derives from its intensity, the texels those lights'
// partitions walk at their exact reach and on tiers of ratio √2 and 2, with
// every other light's alongside. Each tiered build must equal the exact one.
// Diagnostic, run on demand:
// `cargo test -p postretro-level-compiler --bin prl-build traced_texel_report -- --ignored --nocapture`
#[test]
#[ignore = "diagnostic report over dev fixtures; run on demand with --nocapture"]
fn traced_texel_report() {
    use crate::fixture_pipeline::load_fixture;
    use crate::pipeline::lightmap_stage::light_tier::{ReachTiers, with_reach_tiers};
    let modes = [
        ("exact", ReachTiers::Exact),
        ("sqrt2", ReachTiers::Ratio(std::f64::consts::SQRT_2)),
        ("2", ReachTiers::Ratio(2.0)),
    ];
    println!("| fixture | derived area lights | exact | √2 | ×exact | 2 | ×exact | other lights |");
    println!("|---|---|---|---|---|---|---|---|");
    for name in [
        "area-light-panel",
        "area-lights-demo",
        "area-lights-ab-panel",
        "glossy-reflections-test",
        "glossy-reflections-showcase",
    ] {
        let fixture = load_fixture(name);
        let derived: BTreeSet<usize> = fixture
            .lights
            .iter()
            .enumerate()
            .filter(|(_, light)| light.area.as_ref().is_some_and(|area| area.reach_derived))
            .map(|(index, _)| index)
            .collect();
        let mut sections = None;
        let mut traced = Vec::new();
        for (mode, tiers) in modes {
            let (lightmap, shadowmask, lights) = with_reach_tiers(tiers, || fixture_bake(&fixture));
            match &sections {
                None => sections = Some((lightmap, shadowmask)),
                Some(exact) => assert!(
                    exact.0 == lightmap && exact.1 == shadowmask,
                    "{name}: the {mode} tier bakes the exact bytes"
                ),
            }
            let (area, other): (Vec<_>, Vec<_>) = lights
                .iter()
                .partition(|(source, _)| derived.contains(source));
            traced.push((
                area.iter().map(|(_, texels)| texels).sum::<u64>(),
                other.iter().map(|(_, texels)| texels).sum::<u64>(),
            ));
        }
        let ratio = |texels: u64| texels as f64 / traced[0].0.max(1) as f64;
        println!(
            "| {name} | {} | {} | {} | {:.2} | {} | {:.2} | {} |",
            derived.len(),
            traced[0].0,
            traced[1].0,
            ratio(traced[1].0),
            traced[2].0,
            ratio(traced[2].0),
            traced[0].1,
        );
    }
}
