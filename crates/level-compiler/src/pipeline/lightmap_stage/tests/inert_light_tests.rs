//! Inert-light verdicts through the fused stage: the lightmap and ShadowmaskAtlas
//! layer keys fold only the lights live on a layer, so an edit to a light that sees
//! nothing of a layer hits it, while an edit to a light with a visible stored record
//! there misses it. Every warm build equals its cold build.
//! See: context/lib/build_pipeline.md §Build Cache (Lightmap — encoded layers)

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::layer_memo_tests::{Baked, Run, bake, bake_windowed, hard};
use super::warm_diff_tests::{Quad, floor};
use super::*;
use crate::cache::CacheTestAccess;
use crate::lightmap_layer::{ChartRecords, ChartTexel, StoredChart};
use crate::pipeline::lightmap_stage::inert_verdicts::{
    INERT_VERDICT_STAGE, holds_no_visible_record, verdict_cache_key_at,
};

const SECTION: &str = "lightmap_section";
const PARTITION: &str = "lightmap_layer";
const ENCODE: &str = "lightmap_layer_encode";

// The rooms fixture's lights, in file order.
pub(super) const X: usize = 0;
const A: usize = 1;
const Y: usize = 2;
const C: usize = 4;
const W: usize = 5;

/// Three rooms, each a bake layer of its own: room 0 (cell 0) a 12 m floor
/// under a 2 m plate resting 5 mm above it at `plate_x`, whose hard shadow
/// steps; room 1 (cell 1) a 12 m floor 60 m east; room 2 (cell 2) a 12 m
/// floor 6 m up, north of both.
pub(super) fn rooms(plate_x: f32) -> Vec<Quad> {
    vec![
        floor(0.0, 0.0, 12.0, 12.0, 0.0, 0),
        floor(plate_x, 5.0, 2.0, 2.0, 0.005, 0),
        floor(60.0, 0.0, 12.0, 12.0, 0.0, 1),
        floor(30.0, 30.0, 12.0, 12.0, 6.0, 2),
    ]
}

/// The rooms' lights, every one owner-eligible:
/// - X, below every floor with a 40 m range: it reaches all three layers
///   and sees nothing of any, so it is inert on each;
/// - A, a hard light over room 0's plate, reaching room 0 alone;
/// - Y, between rooms 0 and 1 with a 40 m range: live on both, and inert on
///   room 2, whose floor faces away from it;
/// - B over room 1 and C over room 2, each reaching its own room alone;
/// - W, below every floor like X but last in file order.
pub(super) fn room_lights() -> Vec<MapLight> {
    vec![
        hard([36.0, -1.0, 6.0], 40.0),
        hard([6.0, 3.0, 6.0], 12.0),
        hard([36.0, 3.0, 6.0], 40.0),
        hard([66.0, 3.0, 6.0], 12.0),
        hard([36.0, 9.0, 36.0], 8.0),
        hard([36.0, -2.0, 6.0], 40.0),
    ]
}

pub(super) fn run_in(cache: Option<&StageCache>) -> Run<'_> {
    Run {
        cache,
        selection: &[],
        pool_edge: None,
        penumbra_floor: false,
    }
}

pub(super) fn tinted(mut light: MapLight) -> MapLight {
    light.color = [0.3, 0.9, 0.5];
    light
}

fn fresh_dir(label: &str) -> PathBuf {
    super::fresh_cache_dir(&format!("inert_{label}"))
}

/// Each room's bake layer, by room; the rooms sit on distinct layers.
pub(super) fn room_layers(baked: &Baked) -> [u32; 3] {
    let layers = [
        baked.placements[0].layer,
        baked.placements[2].layer,
        baked.placements[3].layer,
    ];
    assert_eq!(
        baked.placements[1].layer, layers[0],
        "the plate is room 0's"
    );
    assert_eq!(baked.layer_count, 3, "one bake layer per room");
    assert_eq!(
        layers.iter().collect::<BTreeSet<_>>().len(),
        3,
        "each room has a bake layer of its own: {layers:?}"
    );
    layers
}

/// The layers whose memo missed, out of `outcomes`; every layer must have
/// been probed.
pub(super) fn missed(outcomes: &[(u32, bool)], layer_count: u32, what: &str) -> BTreeSet<u32> {
    let probed: BTreeSet<u32> = outcomes.iter().map(|(layer, _)| *layer).collect();
    assert_eq!(
        probed,
        (0..layer_count).collect(),
        "every {what} layer is probed once: {outcomes:?}"
    );
    outcomes
        .iter()
        .filter(|(_, hit)| !hit)
        .map(|(layer, _)| *layer)
        .collect()
}

/// Assert which layers the warm build missed, in the lightmap encode memo
/// and in the ShadowmaskAtlas layer memo after its cut-group closure.
pub(super) fn assert_missed(baked: &Baked, case: &str, encode: &[u32], mask: &[u32]) {
    assert_eq!(
        missed(&baked.encode_hits, baked.layer_count, "lightmap"),
        encode.iter().copied().collect(),
        "{case}: lightmap layers missed"
    );
    assert_eq!(
        missed(&baked.mask_hits, baked.layer_count, "shadowmask"),
        mask.iter().copied().collect(),
        "{case}: shadowmask layers missed"
    );
}

/// Bake `quads` under `lights` warm through `cache` and cold, assert they
/// are equal, and return the warm build.
pub(super) fn warm_equals_cold(
    cache: &StageCache,
    quads: &[Quad],
    lights: &[MapLight],
    run: fn(Option<&StageCache>) -> Run<'_>,
    case: &str,
) -> Baked {
    cache.clear_test_accesses();
    let warm = bake(quads, lights, run(Some(cache)));
    let cold = bake(quads, lights, run(None));
    warm.assert_equals(&cold, case);
    warm
}

/// A cache holding one base build of `quads` under `lights`, run as
/// `run`.
fn based_as(
    label: &str,
    quads: &[Quad],
    lights: &[MapLight],
    run: fn(Option<&StageCache>) -> Run<'_>,
) -> (PathBuf, StageCache) {
    let dir = fresh_dir(label);
    let cache = StageCache::new(&dir).expect("create inert-light cache");
    bake(quads, lights, run(Some(&cache)));
    (dir, cache)
}

/// [`based_as`] at the production pool edge.
pub(super) fn based(label: &str, quads: &[Quad], lights: &[MapLight]) -> (PathBuf, StageCache) {
    based_as(label, quads, lights, run_in)
}

pub(super) fn remove(dir: &Path, cache: StageCache) {
    drop(cache);
    let _ = std::fs::remove_dir_all(dir);
}

pub(super) fn verdicts(cache: &StageCache) -> CacheTestAccess {
    cache.test_access(INERT_VERDICT_STAGE)
}

// K5, NaN: a stored record of NaN visibility is visible, as the fold reads
// it; records at or below zero, or no record at all, are not.
#[test]
fn a_nan_visibility_record_is_visible_and_zero_or_negative_is_not() {
    let stored = |visibilities: &[f32]| {
        vec![StoredChart {
            id: crate::geometry::StableFaceId {
                geometry: 1,
                variant: 0,
            },
            frame: 0,
            records: ChartRecords {
                texels: visibilities
                    .iter()
                    .enumerate()
                    .map(|(local, &raw_visibility)| ChartTexel {
                        local: local as u32,
                        raw_visibility,
                    })
                    .collect(),
                tiles: Vec::new(),
            },
        }]
    };
    assert!(holds_no_visible_record(&[]));
    assert!(holds_no_visible_record(&stored(&[])));
    assert!(holds_no_visible_record(&stored(&[0.0, -0.0, -1.0])));
    assert!(!holds_no_visible_record(&stored(&[0.0, f32::NAN])));
    assert!(!holds_no_visible_record(&stored(&[0.0, 1.0e-30])));
}

// The verdict files under its own stage id, keyed on the full partition key
// and the tracer epoch.
#[test]
fn the_verdict_key_folds_the_partition_key_and_the_tracer_epoch() {
    let epoch = crate::ray_traversal::TRACER_EPOCH;
    let key = |input: u8, epoch| verdict_cache_key_at(&[input; 32], epoch).as_filename();
    assert_ne!(key(1, epoch), key(1, epoch + 1));
    assert_ne!(key(1, epoch), key(2, epoch));
    assert_ne!(
        key(1, epoch),
        crate::lightmap_layer::partition_cache_key(&[1; 32]).as_filename(),
        "a verdict never shares its partition's entry"
    );
}

// K5 (and K7 after a first build into an empty cache, P4): re-tinting or
// dimming Y misses exactly rooms 0 and 1, where it has visible stored
// records, in the lightmap and the ShadowmaskAtlas, and hits room 2, which
// it reaches but sees nothing of. Re-tinting X, inert everywhere, hits all
// three. Moving Y misses every layer it reaches; the next no-op hits the
// section memo and files nothing, and an inert edit after it hits every
// layer, so the moved build filed its layers under its own verdicts.
#[test]
fn a_light_edit_misses_exactly_the_layers_where_it_has_a_visible_stored_record() {
    let quads = rooms(5.0);
    let lights = room_lights();
    let (dir, cache) = based("colour", &quads, &lights);

    let mut edit = lights.clone();
    edit[Y] = tinted(lights[Y].clone());
    let warm = warm_equals_cold(&cache, &quads, &edit, run_in, "Y re-tinted");
    let [r0, r1, _] = room_layers(&warm);
    assert_missed(&warm, "Y re-tinted", &[r0, r1], &[r0, r1]);
    assert_eq!(cache.test_access(SECTION).read_hits, 0);

    let mut edit = lights.clone();
    edit[Y].intensity = 1.5;
    let warm = warm_equals_cold(&cache, &quads, &edit, run_in, "Y dimmed");
    assert_missed(&warm, "Y dimmed", &[r0, r1], &[r0, r1]);

    let mut edit = lights.clone();
    edit[X] = tinted(lights[X].clone());
    let warm = warm_equals_cold(&cache, &quads, &edit, run_in, "X re-tinted");
    assert_missed(&warm, "X re-tinted", &[], &[]);
    assert_eq!(
        cache.test_access(PARTITION).read_attempts,
        0,
        "every layer hit, so no partition loads"
    );

    let mut moved = lights.clone();
    moved[Y].origin.x += 0.5;
    let warm = warm_equals_cold(&cache, &quads, &moved, run_in, "Y moved");
    let [r0, r1, r2] = room_layers(&warm);
    assert_missed(&warm, "Y moved", &[r0, r1, r2], &[r0, r1, r2]);

    let warm = warm_equals_cold(&cache, &quads, &moved, run_in, "no-op after the move");
    assert_eq!(cache.test_access(SECTION).read_hits, 1, "the no-op hits");
    assert_eq!(cache.test_access(ENCODE).writes, 0);
    assert_eq!(verdicts(&cache).writes, 0, "the no-op files no verdict");
    assert!(warm.encode_hits.is_empty(), "a section hit probes no layer");

    let mut edit = moved.clone();
    edit[X] = tinted(moved[X].clone());
    let warm = warm_equals_cold(&cache, &quads, &edit, run_in, "X re-tinted after the move");
    assert_missed(&warm, "X re-tinted after the move", &[], &[]);
    remove(&dir, cache);
}

// K1 (P1): a light dark in the first cached build files no verdict; brightened,
// it misses every layer it then lights. Dark through a brush edit in its reach,
// its partitions re-key with no verdict under the new keys; brightened again,
// it misses every layer it then lights. Each build equals cold.
#[test]
fn a_dark_light_brightened_misses_the_layers_it_then_lights() {
    let quads = rooms(5.0);
    let lights = room_lights();
    let mut dark = lights.clone();
    dark[Y].intensity = 0.0;

    let (dir, cache) = based("dark_first", &quads, &dark);
    let warm = warm_equals_cold(&cache, &quads, &lights, run_in, "Y brightened");
    let [r0, r1, _] = room_layers(&warm);
    let lightmap = missed(&warm.encode_hits, 3, "lightmap");
    assert!(
        lightmap.contains(&r0) && lightmap.contains(&r1),
        "the layers Y lights miss: {lightmap:?}"
    );
    remove(&dir, cache);

    let (dir, cache) = based("dark_brush", &quads, &lights);
    let moved_plate = rooms(5.5);
    warm_equals_cold(
        &cache,
        &moved_plate,
        &dark,
        run_in,
        "Y dark, plate moved in its reach",
    );
    let warm = warm_equals_cold(&cache, &moved_plate, &lights, run_in, "Y brightened");
    let lightmap = missed(&warm.encode_hits, 3, "lightmap");
    assert!(
        lightmap.contains(&r0) && lightmap.contains(&r1),
        "the layers Y lights miss: {lightmap:?}"
    );
    remove(&dir, cache);
}

/// A downward-facing plate: lit from below only.
fn ceiling(x: f32, z: f32, size: f32, y: f32, leaf: u32) -> Quad {
    let mut quad = floor(x, z, size, size, y, leaf);
    quad.corners.reverse();
    quad.normal = [0.0, -1.0, 0.0];
    quad
}

// Moving or unhiding a light: X moved within its reach from below the floors to above them
// misses every layer it then sees. A light hidden from room 1's floor by a
// plate in a cell of its own is inert there: a re-tint hits room 1. Removing
// the plate re-keys its partition through its reach geometry, so room 1
// misses rather than reading the old verdict. Each build equals cold.
#[test]
fn a_light_moved_into_view_or_unhidden_by_a_removed_brush_misses_the_layer() {
    let quads = rooms(5.0);
    let lights = room_lights();
    let (dir, cache) = based("moved_into_view", &quads, &lights);
    let mut moved = lights.clone();
    moved[X].origin.y = 1.0;
    let warm = warm_equals_cold(&cache, &quads, &moved, run_in, "X moved into view");
    let [r0, r1, _] = room_layers(&warm);
    let lightmap = missed(&warm.encode_hits, 3, "lightmap");
    assert!(
        lightmap.contains(&r0) && lightmap.contains(&r1),
        "{lightmap:?}"
    );
    remove(&dir, cache);

    // Z sits 0.5 m over room 1's floor, a 7 m plate 0.25 m above the floor
    // between them, in a cell of its own; Z reaches 3 m.
    let mut hidden = rooms(5.0);
    hidden.push(ceiling(62.5, 2.5, 7.0, 0.25, 3));
    let mut lights = room_lights();
    lights.push(hard([66.0, 0.5, 6.0], 3.0));
    let z = lights.len() - 1;
    let (dir, cache) = based("unhidden", &hidden, &lights);
    let mut retint = lights.clone();
    retint[z] = tinted(lights[z].clone());
    let warm = warm_equals_cold(&cache, &hidden, &retint, run_in, "hidden Z re-tinted");
    let r1 = warm.placements[2].layer;
    assert!(
        !missed(&warm.encode_hits, warm.layer_count, "lightmap").contains(&r1),
        "Z is inert on room 1 while the plate hides it"
    );
    let unhidden = rooms(5.0);
    let warm = warm_equals_cold(&cache, &unhidden, &lights, run_in, "plate removed");
    assert_eq!(warm.placements[2].layer, r1, "room 1 keeps its layer");
    assert!(
        missed(&warm.encode_hits, warm.layer_count, "lightmap").contains(&r1),
        "room 1 misses once Z sees it"
    );
    remove(&dir, cache);
}

// K3 (P6): A and Y, both live on room 0, swap file order: room 0's key folds
// live lights in light order, so it misses. Room 1, whose live lights Y and B
// keep their relative order, hits its lightmap layer. Warm equals cold.
#[test]
fn two_live_lights_swapping_file_order_miss_their_layer() {
    let quads = rooms(5.0);
    let lights = room_lights();
    let (dir, cache) = based("swap", &quads, &lights);
    let mut swapped = lights.clone();
    swapped.swap(A, Y);
    let warm = warm_equals_cold(&cache, &quads, &swapped, run_in, "A and Y swapped");
    let [r0, r1, _] = room_layers(&warm);
    let lightmap = missed(&warm.encode_hits, 3, "lightmap");
    assert!(lightmap.contains(&r0), "{lightmap:?}");
    assert!(!lightmap.contains(&r1), "{lightmap:?}");
    remove(&dir, cache);
}

// K4 (P17), first half: X and Y trade places, so on rooms 0 and 1 one light
// turns live and the other inert. Those layers miss; the next no-op hits the
// section memo and files nothing, and re-tinting Y, now inert everywhere,
// hits every layer: the flip build filed each layer under its own verdicts.
#[test]
fn an_inert_and_live_flip_misses_the_layer_and_the_next_no_op_hits_it() {
    let quads = rooms(5.0);
    let mut lights = room_lights();
    // X and Y differ in colour too, so the flip is no mere relabelling.
    lights[X].color = [0.5, 0.6, 1.0];
    let (dir, cache) = based("flip", &quads, &lights);
    let mut flipped = lights.clone();
    let (x, y) = (lights[X].origin, lights[Y].origin);
    flipped[X].origin = y;
    flipped[Y].origin = x;
    let warm = warm_equals_cold(&cache, &quads, &flipped, run_in, "X and Y flipped");
    let [r0, r1, _] = room_layers(&warm);
    let lightmap = missed(&warm.encode_hits, 3, "lightmap");
    assert!(
        lightmap.contains(&r0) && lightmap.contains(&r1),
        "{lightmap:?}"
    );

    warm_equals_cold(&cache, &quads, &flipped, run_in, "no-op after the flip");
    assert_eq!(cache.test_access(SECTION).read_hits, 1);
    assert_eq!(cache.test_access(ENCODE).writes, 0);
    assert_eq!(verdicts(&cache).writes, 0);

    let mut edit = flipped.clone();
    edit[Y] = tinted(flipped[Y].clone());
    let warm = warm_equals_cold(&cache, &quads, &edit, run_in, "inert Y re-tinted");
    assert_missed(&warm, "inert Y re-tinted", &[], &[]);
    remove(&dir, cache);
}

// K4 (P17), second half: in two rooms each lit by its own light, a light
// edit in room A and a brush edit in room B miss, together, the union of
// the layers each misses alone. Warm equals cold.
#[test]
fn a_light_edit_and_a_brush_edit_together_miss_the_union_of_their_misses() {
    let room = |plate_b: f32| {
        vec![
            floor(0.0, 0.0, 12.0, 12.0, 0.0, 0),
            floor(5.0, 5.0, 2.0, 2.0, 0.005, 0),
            floor(60.0, 0.0, 12.0, 12.0, 0.0, 1),
            floor(60.0 + plate_b, 5.0, 2.0, 2.0, 0.005, 1),
        ]
    };
    let lights = vec![hard([6.0, 3.0, 6.0], 12.0), hard([66.0, 3.0, 6.0], 12.0)];
    let mut retinted = lights.clone();
    retinted[0] = tinted(lights[0].clone());
    let misses = |label: &str, quads: &[Quad], edit: &[MapLight]| {
        let (dir, cache) = based(label, &room(5.0), &lights);
        let warm = warm_equals_cold(&cache, quads, edit, run_in, label);
        let out = (
            missed(&warm.encode_hits, warm.layer_count, "lightmap"),
            missed(&warm.mask_hits, warm.layer_count, "shadowmask"),
        );
        remove(&dir, cache);
        out
    };
    let light = misses("union_light", &room(5.0), &retinted);
    let brush = misses("union_brush", &room(5.5), &lights);
    let both = misses("union_both", &room(5.5), &retinted);
    assert!(!light.0.is_empty() && !brush.0.is_empty());
    assert!(light.0.is_disjoint(&brush.0), "{light:?} {brush:?}");
    assert_eq!(both.0, &light.0 | &brush.0, "lightmap union");
    assert_eq!(both.1, &light.1 | &brush.1, "shadowmask union");
}

/// Two 30 × 5 m strips in one cell at a 64-texel pool edge: each cuts into
/// three sub-faces, and their sub-faces chain three bake layers. Strip 1's
/// ends sit on the near layer, both strips' middles on the middle layer,
/// strip 2's ends on the far layer: the near and far layers share no cut
/// face, only a cut group.
pub(super) fn strips() -> Vec<Quad> {
    vec![
        floor(0.0, 0.0, 30.0, 5.0, 0.0, 0),
        floor(0.0, 7.0, 30.0, 5.0, 0.0, 0),
    ]
}

/// M lights both strips; V sits below them, inert on every layer; F reaches
/// only strip 2's first sub-face, on the far layer; W sits below them,
/// inert everywhere, last in file order.
pub(super) fn strip_lights() -> Vec<MapLight> {
    let mut m = hard([15.0, 6.0, 6.0], 40.0);
    m.intensity = 5.0;
    vec![
        m,
        hard([15.0, -1.0, 6.0], 40.0),
        hard([3.0, 2.0, 10.0], 2.5),
        hard([15.0, -2.0, 6.0], 40.0),
    ]
}

pub(super) fn strip_run(cache: Option<&StageCache>) -> Run<'_> {
    Run {
        cache,
        selection: &[],
        pool_edge: Some(CUT_POOL_EDGE),
        penumbra_floor: false,
    }
}

// K6: three shadowmask layers chained by cut faces. Re-tinting F, live only
// on the far layer, misses the far lightmap layer alone, and re-bakes the
// whole chain in the ShadowmaskAtlas: every layer's key folds its cut
// group's live lights' photometrics, so even the near probe misses.
// Re-tinting or deleting W, inert on all three and last in file order, hits
// all three in both. Deleting V, inert everywhere but ahead of F, hits every
// lightmap layer and shifts F's owner index: every shadowmask layer misses
// its probe, the near one included. Each equals cold.
#[test]
fn a_cut_group_chain_rebakes_whole_and_folds_its_live_lights_indices() {
    let quads = strips();
    let lights = strip_lights();
    let (dir, cache) = based_as("chain", &quads, &lights, strip_run);
    let base = bake(&quads, &lights, strip_run(None));
    let spans: Vec<BTreeSet<u32>> = base
        .cut_parents
        .iter()
        .map(|cut| {
            cut.faces
                .clone()
                .map(|f| base.placements[f].layer)
                .collect()
        })
        .collect();
    let (near, middle, far) = (
        base.placements[0].layer,
        base.placements[1].layer,
        base.placements[3].layer,
    );
    assert_eq!(base.layer_count, 3);
    assert_eq!(
        spans,
        vec![
            BTreeSet::from([near, middle]),
            BTreeSet::from([middle, far])
        ],
        "the strips chain three layers"
    );
    assert_eq!(base.placements[4].layer, middle);

    let mut edit = lights.clone();
    edit[2] = tinted(lights[2].clone());
    let warm = warm_equals_cold(&cache, &quads, &edit, strip_run, "F re-tinted");
    assert_missed(&warm, "F re-tinted", &[far], &[near, middle, far]);
    // The near layer shares no cut face with F's layer, only a cut group.
    assert_eq!(
        missed(&warm.mask_probe_hits, 3, "shadowmask probe"),
        BTreeSet::from([near, middle, far]),
        "a group re-bake re-keys every member, so none is served stale"
    );

    let mut edit = lights.clone();
    edit[3] = tinted(lights[3].clone());
    let warm = warm_equals_cold(&cache, &quads, &edit, strip_run, "W re-tinted");
    assert_missed(&warm, "W re-tinted", &[], &[]);
    let warm = warm_equals_cold(&cache, &quads, &lights[..3], strip_run, "W deleted");
    assert_missed(&warm, "W deleted", &[], &[]);

    let without_v: Vec<MapLight> = lights
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 1)
        .map(|(_, light)| light.clone())
        .collect();
    let warm = warm_equals_cold(&cache, &quads, &without_v, strip_run, "V deleted");
    assert_missed(&warm, "V deleted", &[], &[near, middle, far]);
    assert_eq!(
        missed(&warm.mask_probe_hits, 3, "shadowmask probe"),
        BTreeSet::from([near, middle, far]),
        "each layer's own key reads its cut group's live indices"
    );
    remove(&dir, cache);
}

// K7 (P4, P9): re-tinting, deleting or reordering a light inert on a layer
// hits that lightmap layer, from a cache holding one build and from one a
// warm build has used since. A shadowmask layer hits too where no live
// owner-eligible light's index shifts: W, inert everywhere and last, can be
// deleted, and swapped with another trailing inert light, hitting every
// shadowmask layer. Deleting or moving X, inert everywhere but first, shifts
// every live light's index: every shadowmask layer misses. Each equals cold.
#[test]
fn an_inert_light_edit_hits_its_lightmap_layers_and_its_shadowmask_layers_where_indices_hold() {
    let quads = rooms(5.0);
    let mut lights = room_lights();
    // W2, a second trailing inert light.
    lights.push(hard([36.0, -3.0, 6.0], 40.0));
    let w2 = lights.len() - 1;
    let without = |gone: usize| -> Vec<MapLight> {
        lights
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != gone)
            .map(|(_, light)| light.clone())
            .collect()
    };
    let mut x_last = without(X);
    x_last.push(lights[X].clone());
    let mut ws_swapped = lights.clone();
    ws_swapped.swap(W, w2);
    let mut y_retinted = lights.clone();
    y_retinted[Y] = tinted(lights[Y].clone());
    let cases: Vec<(&str, Vec<MapLight>, bool)> = vec![
        ("W deleted", without(W), true),
        ("W and W2 swapped", ws_swapped, true),
        ("X deleted", without(X), false),
        ("X moved last", x_last, false),
    ];
    for warm_cache in [false, true] {
        for (case, edit, mask_hits) in &cases {
            let label = format!("{case}, warm cache {warm_cache}");
            let (dir, cache) = based(&label.replace([' ', ','], "_"), &quads, &lights);
            if warm_cache {
                // A warm build loads room 2's partitions and settles their
                // verdicts from the cache.
                let mut c = lights.clone();
                c[C] = tinted(lights[C].clone());
                warm_equals_cold(&cache, &quads, &c, run_in, "C re-tinted");
            }
            let warm = warm_equals_cold(&cache, &quads, edit, run_in, &label);
            let all = room_layers(&warm).to_vec();
            assert_missed(&warm, &label, &[], if *mask_hits { &[] } else { &all });
            remove(&dir, cache);
        }
    }
    // Y, inert on room 2 alone, re-tinted after a first build into an
    // empty cache: room 2 hits in both.
    let (dir, cache) = based("y_first", &quads, &lights);
    let warm = warm_equals_cold(&cache, &quads, &y_retinted, run_in, "Y re-tinted");
    let [r0, r1, _] = room_layers(&warm);
    assert_missed(&warm, "Y re-tinted", &[r0, r1], &[r0, r1]);
    remove(&dir, cache);
}

/// A spot over room 1, aimed down at its floor or turned up away from it,
/// still in range.
fn spot(aim: [f32; 3]) -> MapLight {
    let mut light = hard([63.0, 3.0, 3.0], 6.0);
    light.light_type = crate::map_data::LightType::Spot;
    light.cone_direction = Some(aim);
    light.cone_angle_inner = Some(0.2);
    light.cone_angle_outer = Some(0.5);
    light
}

// K8 (P20): a spot turned away from room 1, still in range, re-keys its
// partition, which stores no reached texel: the turning build misses room 1,
// and the next re-tint hits it. A light whose visible records on room 1 all
// fall below the contribution floor at its intensity is live there: a
// re-tint misses room 1, and brightening it misses room 1. Each equals cold.
#[test]
fn a_spot_turned_away_is_inert_and_a_below_floor_light_is_live() {
    let quads = rooms(5.0);
    let mut lights = room_lights();
    lights.push(spot([0.0, -1.0, 0.0]));
    let s = lights.len() - 1;
    let (dir, cache) = based("spot", &quads, &lights);
    let mut turned = lights.clone();
    turned[s] = spot([0.0, 1.0, 0.0]);
    let warm = warm_equals_cold(&cache, &quads, &turned, run_in, "spot turned away");
    let [_, r1, _] = room_layers(&warm);
    assert!(missed(&warm.encode_hits, 3, "lightmap").contains(&r1));
    let mut retinted = turned.clone();
    retinted[s] = tinted(turned[s].clone());
    let warm = warm_equals_cold(&cache, &quads, &retinted, run_in, "turned spot re-tinted");
    assert_missed(&warm, "turned spot re-tinted", &[], &[]);
    remove(&dir, cache);

    let mut lights = room_lights();
    let mut dim = hard([69.0, 3.0, 9.0], 6.0);
    dim.intensity = 1.0e-7;
    lights.push(dim);
    let d = lights.len() - 1;
    let (dir, cache) = based("below_floor", &quads, &lights);
    let mut retinted = lights.clone();
    retinted[d] = tinted(lights[d].clone());
    let warm = warm_equals_cold(&cache, &quads, &retinted, run_in, "dim light re-tinted");
    let [_, r1, _] = room_layers(&warm);
    assert!(
        missed(&warm.encode_hits, 3, "lightmap").contains(&r1),
        "a below-floor visible record is live"
    );
    let mut bright = lights.clone();
    bright[d].intensity = 1.0;
    let warm = warm_equals_cold(&cache, &quads, &bright, run_in, "dim light brightened");
    assert!(missed(&warm.encode_hits, 3, "lightmap").contains(&r1));
    remove(&dir, cache);
}

// K9 (P5): deleting or reordering X, inert on room 0 and ahead of A, shifts
// A's position; room 0's lightmap layer hits and replays A's texel-step
// warnings naming the same lights as a cold build.
#[test]
fn an_inert_light_deleted_or_reordered_replays_the_cold_builds_texel_step_warnings() {
    let quads = rooms(5.0);
    let lights = room_lights();
    let mut deleted = lights.clone();
    deleted.remove(X);
    let mut reordered = deleted.clone();
    reordered.push(lights[X].clone());
    for (case, edit) in [("X deleted", deleted), ("X moved last", reordered)] {
        let (dir, cache) = based(&case.replace(' ', "_"), &quads, &lights);
        let warm = warm_equals_cold(&cache, &quads, &edit, run_in, case);
        let [r0, _, _] = room_layers(&warm);
        assert!(
            !missed(&warm.encode_hits, 3, "lightmap").contains(&r0),
            "{case}: room 0 hits"
        );
        assert!(
            warm.warnings
                .iter()
                .any(|warning| warning.contains("entity 10 'light'")),
            "{case}: A, now first, has its steps replayed under its new name: {:?}",
            warm.warnings
        );
        remove(&dir, cache);
    }
}

// K10 (P7): a no-op hits the section memo, which stands in for every layer
// memo, verdict and partition; after a sweep, re-tinting X, inert
// everywhere, still hits every layer. That build's layer hits stand in for
// every partition on each layer, X's included: after another sweep, a
// re-tint of A misses room 0, whose partitions all load from the cache and
// none re-bakes.
#[test]
fn a_layer_hit_keeps_every_partition_and_verdict_through_the_next_sweep() {
    let quads = rooms(5.0);
    let lights = room_lights();
    let root = tempfile::tempdir().expect("temp dir");
    let input = root.path().join("rooms.map");
    std::fs::write(&input, "").expect("write input");
    let dir = root.path().join("cache");
    let build = |lights: &[MapLight], budget: u64, case: &str| {
        let cache = StageCache::open_for_build(&dir, &input, budget).expect("open build");
        let warm = bake(&quads, lights, run_in(Some(&cache)));
        warm.assert_equals(&bake(&quads, lights, run_in(None)), case);
        let accesses = (
            cache.test_access(SECTION),
            cache.test_access(PARTITION),
            verdicts(&cache),
        );
        cache.finish_successful_build(u64::MAX);
        (warm, accesses)
    };
    build(&lights, u64::MAX, "base");
    let (_, (section, _, _)) = build(&lights, u64::MAX, "no-op");
    assert_eq!(section.read_hits, 1, "the no-op hits the section memo");

    // A zero budget sweeps every entry the no-op's record does not spare.
    let mut x_tinted = lights.clone();
    x_tinted[X] = tinted(lights[X].clone());
    let (warm, (section, partitions, verdict)) = build(&x_tinted, 0, "X re-tinted after a sweep");
    assert_eq!(section.read_hits, 0);
    assert_missed(&warm, "X re-tinted after a sweep", &[], &[]);
    assert_eq!(partitions.read_attempts, 0);
    assert_eq!(verdict.writes, 0, "every verdict survived the sweep");

    let mut a_tinted = x_tinted.clone();
    a_tinted[A] = tinted(lights[A].clone());
    a_tinted[A].color = [0.9, 0.2, 0.2];
    let (warm, (_, partitions, _)) = build(&a_tinted, 0, "A re-tinted after a sweep");
    let [r0, _, _] = room_layers(&warm);
    assert_missed(&warm, "A re-tinted after a sweep", &[r0], &[r0]);
    assert!(partitions.read_attempts > 0);
    assert_eq!(
        (partitions.read_hits, partitions.writes),
        (partitions.read_attempts, 0),
        "every partition on room 0, X's included, survived the sweep"
    );
}

// X2 (P16): a cold build stopped as soon as its partitions' verdicts are
// filed, before any layer folds, leaves partition and verdict entries and no
// layer or section entry. The re-run reads those verdicts, files only the
// rest, and equals cold; an inert light's re-tint after it still hits every
// layer.
#[test]
fn a_build_stopped_after_a_verdict_entry_reruns_equal_to_cold() {
    let quads = rooms(5.0);
    let lights = room_lights();
    let (full_dir, full) = based("verdict_count", &quads, &lights);
    let all_verdicts = verdicts(&full).writes;
    assert!(all_verdicts > 1, "the fixture files several verdicts");
    remove(&full_dir, full);

    let dir = fresh_dir("verdict_stopped");
    let cache = StageCache::new(&dir).expect("create inert-light cache");
    let filed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut stopping = PartitionWindow::default();
    stopping.hooks.after_verdict_write = Some(Arc::new({
        let filed = Arc::clone(&filed);
        move |_light, _layer| {
            filed.fetch_add(1, Ordering::SeqCst);
            // Every light is lit, so the first item to fold files a verdict
            // and never reaches the fold.
            panic!("the build stops after a verdict entry is filed");
        }
    }));
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        bake_windowed(&quads, &lights, run_in(Some(&cache)), &stopping)
    }));
    assert!(stopped.is_err(), "the hook stops the build");
    let stopped_verdicts = verdicts(&cache).writes;
    assert_eq!(filed.load(Ordering::SeqCst), stopped_verdicts);
    assert!(stopped_verdicts >= 1, "a verdict entry is filed");
    assert!(
        cache.test_access(PARTITION).writes >= stopped_verdicts,
        "each verdict files after its partition"
    );
    assert_eq!(cache.test_access(ENCODE).writes, 0, "no layer entry");
    assert_eq!(cache.test_access(SECTION).writes, 0, "no section entry");

    let rerun = warm_equals_cold(&cache, &quads, &lights, run_in, "re-run after a stop");
    let read = verdicts(&cache);
    assert_eq!(
        read.read_hits, stopped_verdicts,
        "the re-run reads the stopped build's verdicts: {read:?}"
    );
    assert_eq!(
        read.writes + stopped_verdicts,
        all_verdicts,
        "the re-run files only the verdicts the stop left unfiled"
    );
    assert_eq!(rerun.layer_count, 3);

    let mut edit = lights.clone();
    edit[X] = tinted(lights[X].clone());
    let warm = warm_equals_cold(
        &cache,
        &quads,
        &edit,
        run_in,
        "X re-tinted after the re-run",
    );
    assert_missed(&warm, "X re-tinted after the re-run", &[], &[]);
    remove(&dir, cache);
}
